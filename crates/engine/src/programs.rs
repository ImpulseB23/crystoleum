//! Every program's sound on a track of its own.
//!
//! Programs come and go while a session runs, but a file has to name its tracks before it's
//! written. So there's a fixed number of slots, and a program takes one the first time it's
//! heard. Only what can be heard is sent on: the file writer fills the rest with silence, and
//! leaves out slots nothing was heard in.

use crate::priority::{OnTime, Work};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::Result;

use crate::Runtime;
use crate::audio::{
    AAC_FRAMES, AacEncoder, AudioInput, AudioLevels, AudioSource, BLOCK, Input, Playing, Sessions,
    aligned_frame, time_at,
};
use crate::pipeline::{Epoch, Packet, Track};
use crate::source;

/// Most programs that get a track of their own at the same time. Past it, a program is only in
/// the mix.
pub const SLOTS: usize = 8;
/// A slot can be given to another program once nothing in the longest replay is from the old one.
const FORGOTTEN: i64 = 21 * 60 * 10_000_000;
/// How often to look for programs that have started playing sound. A program's own track
/// misses what it plays until it's found, so this is short.
const LOOK: Duration = Duration::from_millis(100);
/// How long a recorder waits on a program that plays nothing before it looks up again.
const QUIET: Duration = Duration::from_millis(100);
/// Samples quieter than this (about -60 dB) count as silence.
const AUDIBLE: u16 = 32;
/// Blocks still sent after the last audible one, so a fading sound isn't cut off.
const TAIL: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// File name, e.g. `Spotify.exe`.
    pub exe: String,
    pub pid: u32,
}

impl Program {
    /// What it calls itself, e.g. `Google Chrome`, or its file name if it doesn't say.
    pub fn name(&self) -> String {
        source::program_title(self.pid).unwrap_or_else(|| {
            let exe = self.exe.as_str();
            exe.strip_suffix(".exe").unwrap_or(exe).to_string()
        })
    }
}

/// Which program each slot belongs to.
#[derive(Default)]
pub struct Slots(Mutex<State>);

#[derive(Default)]
struct State {
    used: [Option<Slot>; SLOTS],
    /// A recording is being written: a slot can't change hands in the middle of it.
    recording: bool,
}

struct Slot {
    program: Program,
    /// When it was last heard, on the session clock.
    heard: i64,
}

impl Slots {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The slot of `program`, which is being heard at `time`, giving it one if it has none.
    fn claim(&self, program: &Program, time: i64) -> Option<usize> {
        let mut state = self.state();
        let State { used, recording } = &mut *state;
        let own = used.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|s| s.program.exe.eq_ignore_ascii_case(&program.exe))
        });
        let index = own
            .or_else(|| used.iter().position(Option::is_none))
            .or_else(|| {
                used.iter()
                    .enumerate()
                    .filter_map(|(i, slot)| Some((i, slot.as_ref()?.heard)))
                    .filter(|(_, heard)| !*recording && time - heard > FORGOTTEN)
                    .min_by_key(|(_, heard)| *heard)
                    .map(|(i, _)| i)
            })?;
        used[index] = Some(Slot {
            program: program.clone(),
            heard: time,
        });
        Some(index)
    }

    pub fn set_recording(&self, recording: bool) {
        self.state().recording = recording;
    }

    pub fn program(&self, slot: usize) -> Option<Program> {
        self.state().used[slot].as_ref().map(|s| s.program.clone())
    }
}

/// Which programs get tracks, taken from a session's audio sources.
struct Wanted {
    /// Everything that plays sound but these, at this volume.
    all_but: Option<(Vec<String>, f32)>,
    chosen: Vec<AudioInput>,
}

impl Wanted {
    fn from(inputs: &[AudioInput]) -> Self {
        let mut wanted = Self {
            all_but: None,
            chosen: Vec::new(),
        };
        for input in inputs {
            match &input.source {
                AudioSource::System => wanted.all_but = Some((Vec::new(), input.volume)),
                AudioSource::AllExcept(except) => {
                    wanted.all_but = Some((except.clone(), input.volume));
                }
                AudioSource::App(_) | AudioSource::Program(_) => wanted.chosen.push(input.clone()),
                AudioSource::Microphone(_) => {}
            }
        }
        wanted
    }
}

/// What every program's thread needs.
#[derive(Clone)]
struct Session {
    /// Index of the first slot's track.
    first: usize,
    epoch: Epoch,
    slots: Arc<Slots>,
    desktop_muted: Arc<AtomicBool>,
    /// Record on while desktop audio is muted, marking what was.
    keep_muted: bool,
    tx: Sender<Packet>,
}

/// Records the programs of a session. Their packets arrive through `packets`.
pub struct Programs {
    pub packets: Receiver<Packet>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Programs {
    pub fn start(
        inputs: &[AudioInput],
        first: usize,
        epoch: Epoch,
        slots: Arc<Slots>,
        desktop_muted: Arc<AtomicBool>,
        keep_muted: bool,
    ) -> Self {
        let wanted = Wanted::from(inputs);
        let (tx, packets) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let session = Session {
            first,
            epoch,
            slots,
            desktop_muted,
            keep_muted,
            tx,
        };
        let worker = thread::Builder::new()
            .name("crystoleum-programs".into())
            .spawn({
                let stop = stop.clone();
                move || watch(&wanted, &session, &stop)
            })
            .expect("spawn programs thread");
        Self {
            packets,
            stop,
            worker: Some(worker),
        }
    }

    /// Stops recording and waits for it. Packets already sent stay readable.
    pub fn finish(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take()
            && let Err(panic) = worker.join()
        {
            std::panic::resume_unwind(panic);
        }
    }
}

impl Drop for Programs {
    fn drop(&mut self) {
        self.finish();
    }
}

/// One program being recorded.
struct Recorder {
    exe: String,
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl Recorder {
    /// `found` marks a program picked up because it played sound, not one that was asked for.
    fn start(program: Program, input: AudioInput, found: bool, session: &Session) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let exe = program.exe.clone();
        let worker = thread::Builder::new()
            .name("crystoleum-program".into())
            .spawn({
                let (stop, session) = (stop.clone(), session.clone());
                move || {
                    let _on_time = OnTime::enter(Work::Sound);
                    let exe = program.exe.clone();
                    if let Err(e) = record(program, input, found, &session, &stop) {
                        log::warn!("{exe} has no track: {}", e.message());
                    }
                }
            })
            .expect("spawn program thread");
        Self { exe, stop, worker }
    }

    fn finish(self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Err(panic) = self.worker.join() {
            std::panic::resume_unwind(panic);
        }
    }
}

/// Starts recording programs as they begin to play sound, until `stop`.
fn watch(wanted: &Wanted, session: &Session, stop: &AtomicBool) {
    let Ok(_runtime) = Runtime::start() else {
        return;
    };
    let mut recorders: Vec<Recorder> = Vec::new();
    for input in &wanted.chosen {
        let program = match &input.source {
            AudioSource::App(pid) => {
                source::program_name(*pid).map(|exe| Program { exe, pid: *pid })
            }
            AudioSource::Program(exe) => Some(Program {
                exe: exe.clone(),
                pid: source::program_root(exe).unwrap_or(0),
            }),
            _ => None,
        };
        // A program both chosen and being captured is one track.
        if let Some(program) = program
            && !recorders
                .iter()
                .any(|r| r.exe.eq_ignore_ascii_case(&program.exe))
        {
            recorders.push(Recorder::start(program, input.clone(), false, session));
        }
    }

    let mut sessions = Sessions::new().ok();
    let mut known = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(LOOK);
        // A program that quit has ended its recorder. It's found again once it's back.
        let (ended, running): (Vec<_>, Vec<_>) = recorders
            .into_iter()
            .partition(|recorder| recorder.worker.is_finished());
        recorders = running;
        let changed = !ended.is_empty();
        ended.into_iter().for_each(Recorder::finish);

        // Only a change in what plays is worth a look at every process. With programs that
        // mustn't be recorded it's always worth it: another one may have started them.
        if let Some((except, volume)) = &wanted.all_but
            && let Some(Ok(programs)) = sessions.as_mut().map(Sessions::programs)
            && (changed || programs != known || !except.is_empty())
        {
            known.clone_from(&programs);
            let playing = Playing::now(programs, except);
            let (gone, kept) = recorders.into_iter().partition(|r| {
                playing
                    .root(&r.exe)
                    .is_some_and(|pid| playing.carries_excepted(pid))
            });
            recorders = kept;
            gone.into_iter().for_each(Recorder::finish);

            let recorded = recorders
                .iter()
                .map(|r| (r.exe.clone(), playing.root(&r.exe)))
                .collect();
            for (exe, pid) in playing.newcomers(recorded) {
                // What this app plays, such as a clip being watched, isn't part of the session.
                if playing.within(pid, std::process::id()) {
                    continue;
                }
                let input = AudioInput {
                    source: AudioSource::Program(exe.clone()),
                    volume: *volume,
                    voice: Default::default(),
                };
                recorders.push(Recorder::start(Program { exe, pid }, input, true, session));
            }
        }
    }
    for recorder in &recorders {
        recorder.stop.store(true, Ordering::Relaxed);
    }
    recorders.into_iter().for_each(Recorder::finish);
}

fn audible(pcm: &[u8]) -> bool {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .any(|sample| i16::from_le_bytes(*sample).unsigned_abs() > AUDIBLE)
}

/// Records one program, sending only the stretches in which it can be heard.
fn record(
    mut program: Program,
    input: AudioInput,
    found: bool,
    session: &Session,
    stop: &AtomicBool,
) -> Result<()> {
    let _runtime = Runtime::start()?;
    let (encoder, _) = AacEncoder::new()?;
    // The level meters already hear it through the mix.
    let levels = AudioLevels::default();
    let mut frame = aligned_frame(session.epoch);
    let mut input = Input::new(input, frame);
    let block = AAC_FRAMES * BLOCK;
    let mut quiet = u32::MAX;
    // The encoder holds blocks back, and what it returns after a pause in feeding it is still
    // from before the pause. Each packet gets the time of the block it was made from.
    let mut fed: VecDeque<(i64, bool)> = VecDeque::new();
    let mut gone = false;

    while !stop.load(Ordering::Relaxed) && !gone {
        input.wait(QUIET);
        let muted = session.desktop_muted.load(Ordering::Relaxed);
        input.poll(session.epoch, muted && !session.keep_muted, &levels);
        gone = found && input.pid.is_none();
        program.pid = input.pid.unwrap_or(program.pid);

        let ready = input.pcm.len() / block;
        for pcm in input.pcm[..ready * block].chunks_exact(block) {
            quiet = if audible(pcm) {
                0
            } else {
                quiet.saturating_add(1)
            };
            let time = time_at(frame);
            let next = frame + AAC_FRAMES as i64;
            if quiet <= TAIL
                && let Some(slot) = session.slots.claim(&program, time)
            {
                fed.push_back((time, muted));
                let track = Track::Audio(session.first + slot);
                encoder.encode(track, pcm, time, time_at(next) - time, |packet| {
                    let (time, muted) = fed.pop_front().unwrap_or((packet.time, muted));
                    gone |= session
                        .tx
                        .send(Packet {
                            time,
                            muted,
                            ..packet
                        })
                        .is_err();
                })?;
            }
            frame = next;
        }
        input.pcm.drain(..ready * block);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str) -> Program {
        Program {
            exe: name.into(),
            pid: 1,
        }
    }

    #[test]
    fn a_program_keeps_its_slot() {
        let slots = Slots::default();
        assert_eq!(slots.claim(&program("game.exe"), 0), Some(0));
        assert_eq!(slots.claim(&program("Spotify.exe"), 5), Some(1));
        assert_eq!(slots.claim(&program("GAME.exe"), FORGOTTEN * 3), Some(0));
        assert_eq!(slots.program(1), Some(program("Spotify.exe")));
        assert_eq!(slots.program(2), None);
    }

    #[test]
    fn a_full_house_only_gives_up_forgotten_slots() {
        let slots = Slots::default();
        for i in 0..SLOTS {
            slots.claim(&program(&format!("{i}.exe")), i as i64);
        }
        let late = program("late.exe");
        assert_eq!(slots.claim(&late, 100), None);
        slots.set_recording(true);
        assert_eq!(slots.claim(&late, FORGOTTEN * 2), None);
        slots.set_recording(false);
        assert_eq!(slots.claim(&late, FORGOTTEN * 2), Some(0));
    }

    #[test]
    fn faint_noise_is_silence() {
        let pcm = |sample: i16| sample.to_le_bytes().repeat(8);
        assert!(!audible(&pcm(0)));
        assert!(!audible(&pcm(-30)));
        assert!(audible(&pcm(400)));
        assert!(audible(&pcm(i16::MIN)));
    }
}
