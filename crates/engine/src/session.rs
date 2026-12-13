use crate::priority::{OnTime, Work};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::E_FAIL;
use windows::core::{Error, Result};

use crate::mux::Mp4Writer;
use crate::pipeline::{Formats, Packet, Pipeline, Sound, Track};
use crate::programs::Slots;
use crate::ring::{Clip, Ring};
use crate::{CaptureOptions, RecordStats, Runtime, SessionInfo};

/// One running capture. It always keeps the last `replay` of encoded video and audio on disk
/// (instant replay) and can write a recording to disk at the same time, from the same encoder.
/// Capture runs on its own thread until `stop` or drop.
pub struct Session {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    encoded: Arc<AtomicU64>,
    slots: Arc<Slots>,
    info: SessionInfo,
    worker: Option<JoinHandle<Result<RecordStats>>>,
    // Keeps Media Foundation up for recordings finalized after the capture thread has exited.
    _runtime: Runtime,
}

/// A finished file.
pub struct Finished {
    pub length: Duration,
    /// What each of its sound tracks holds.
    pub tracks: Vec<Sound>,
    /// The same for the file with its muted sound, if that was kept.
    pub kept: Option<Vec<Sound>>,
    /// A replay that starts with the whole of the replay saved before it, because that one
    /// hadn't left the buffer yet. It takes the earlier one's place.
    pub joined: bool,
}

struct State {
    ring: Ring,
    recording: Option<Recording>,
    /// A write error ends the recording; it's reported when the recording is stopped.
    recording_error: Option<Error>,
    /// Time of the latest packet that arrived while desktop audio was muted.
    last_muted: Option<i64>,
    /// The replay saved last, for as long as the buffer still reaches back to its end. One
    /// saved in that time carries on from it. Holding it keeps its part of the buffer on disk.
    last_replay: Option<Clip>,
}

struct Recording {
    writer: Mp4Writer,
    formats: Formats,
    /// Session time that the start of the file corresponds to. A pause moves it forward by as
    /// long as the pause lasted, so the file carries on where it stopped.
    base: i64,
    end: i64,
    hold: Option<Hold>,
    /// Packets from before this moment belong to a pause and are left out.
    from: i64,
    /// The sound as it would be with nothing muted, written beside the recording, and where.
    kept: Option<(Mp4Writer, PathBuf)>,
    /// Desktop audio has been muted at some point in the recording.
    muted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    Paused,
    /// Resumed, and waiting for the next keyframe: video can only pick up at one.
    Resuming,
}

// Media Foundation objects are free-threaded, and the writer is only touched under the state
// lock.
unsafe impl Send for Recording {}

impl Session {
    /// Starts capturing. Returns once the pipeline is up, or with the error that prevented it.
    /// Instant replay is buffered in files under `buffer_dir`, which may grow to `replay_max_bytes`
    /// whatever `replay` asks for.
    pub fn start(
        opts: CaptureOptions,
        replay: Duration,
        buffer_dir: &Path,
        replay_max_bytes: u64,
    ) -> Result<Self> {
        let runtime = Runtime::start()?;
        let state = Arc::new(Mutex::new(State {
            ring: Ring::new(buffer_dir, replay, replay_max_bytes)?,
            recording: None,
            recording_error: None,
            last_muted: None,
            last_replay: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let encoded = Arc::new(AtomicU64::new(0));
        let mic_muted = opts.mic_muted.clone();
        let desktop_muted = opts.desktop_muted.clone();
        let slots = Arc::new(Slots::default());
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);

        let worker = thread::Builder::new()
            .name("crystoleum-capture".into())
            .spawn({
                let state = state.clone();
                let stop = stop.clone();
                let encoded = encoded.clone();
                let slots = slots.clone();
                move || {
                    let _on_time = OnTime::enter(Work::Video);
                    let pipeline = match Pipeline::new(&opts, slots) {
                        Ok(p) => {
                            let _ = ready_tx.send(Ok(p.info()));
                            p
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e.clone()));
                            return Err(e);
                        }
                    };
                    pipeline.run(&stop, |formats, packet| {
                        encoded.fetch_add(packet.data.len() as u64, Ordering::Relaxed);
                        let mut state = lock(&state);
                        if state.ring.formats.is_none() {
                            state.ring.formats = Some(formats.clone());
                        }
                        let muted = desktop_muted.load(Ordering::Relaxed);
                        if muted {
                            state.last_muted = Some(packet.time);
                        }
                        if let Some(recording) = &mut state.recording
                            && let Err(e) = recording.write(&packet, muted)
                        {
                            state.recording = None;
                            state.recording_error = Some(e);
                        }
                        state.ring.push(&packet)?;
                        let reached = state.ring.span().map(|(base, _)| base);
                        if let (Some(base), Some(last)) = (reached, &state.last_replay)
                            && base > last.end
                        {
                            state.last_replay = None;
                        }
                        Ok(())
                    })
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

        let mut session = Self {
            state,
            stop,
            mic_muted,
            encoded,
            slots,
            info: SessionInfo {
                encoder: String::new(),
                width: 0,
                height: 0,
                fps: 0,
            },
            worker: Some(worker),
            _runtime: runtime,
        };
        match ready_rx.recv() {
            Ok(Ok(info)) => {
                session.info = info;
                Ok(session)
            }
            Ok(Err(e)) => {
                let _ = session.shutdown();
                Err(e)
            }
            // The worker only exits without reporting by panicking; joining re-raises that here.
            Err(_) => {
                let _ = session.shutdown();
                Err(Error::new(E_FAIL, "capture thread exited during startup"))
            }
        }
    }

    /// Writes what's currently buffered to `path`. Capture keeps running while the file is
    /// written.
    ///
    /// If desktop audio was muted during any of it and the session keeps muted sound, the sound
    /// as it would have been is written to `kept` as well.
    pub fn save_replay(&self, path: &Path, kept: Option<&Path>) -> Result<Finished> {
        let (clip, muted, joined) = {
            let state = lock(&self.state);
            let clip = state
                .ring
                .snapshot()
                .ok_or_else(|| Error::new(E_FAIL, "replay buffer is empty"))?;
            let (clip, joined) = match &state.last_replay {
                Some(earlier) if earlier.end >= clip.base => {
                    (earlier.clone().followed_by(clip), true)
                }
                _ => (clip, false),
            };
            let muted = state.last_muted.is_some_and(|at| at >= clip.base);
            (clip, muted, joined)
        };

        let mut writer = Mp4Writer::create(path, &clip.formats, &clip.programs(false))?;
        let mut kept = match kept.filter(|_| muted) {
            Some(path) => Mp4Writer::kept(path, &clip.formats, &clip.programs(true))?,
            None => None,
        };
        for packet in &clip.packets {
            let packet = packet.load()?;
            writer.write(&packet, clip.base)?;
            if let Some(kept) = &mut kept {
                kept.write(&packet, clip.base)?;
            }
        }
        let heard = writer.finish(clip.end, clip.base)?;
        let kept = kept
            .map(|kept| kept.finish(clip.end, clip.base))
            .transpose()?;
        let finished = Finished {
            length: ticks(clip.end - clip.base),
            tracks: self.sounds(&clip.formats, &heard),
            kept: kept.map(|heard| self.sounds(&clip.formats, &heard)),
            joined,
        };
        lock(&self.state).last_replay = Some(clip);
        Ok(finished)
    }

    /// What the tracks of a file hold, given the program tracks in it.
    fn sounds(&self, formats: &Formats, programs: &[usize]) -> Vec<Sound> {
        let programs = programs
            .iter()
            .filter_map(|track| self.slots.program(track - formats.slots.start))
            .map(Sound::Program);
        formats.sounds.iter().cloned().chain(programs).collect()
    }

    /// Starts writing to `path`. The file begins at the most recent keyframe, so up to a second
    /// from before the call is included rather than anything after it being lost.
    ///
    /// With `kept` given and a session that keeps muted sound, the sound as it would be with
    /// nothing muted is written there alongside, and thrown away at the end if desktop audio
    /// was never muted.
    pub fn start_recording(&self, path: &Path, kept: Option<&Path>) -> Result<()> {
        let mut state = lock(&self.state);
        if state.recording.is_some() {
            return Err(Error::new(E_FAIL, "already recording"));
        }
        let clip = state
            .ring
            .tail()
            .ok_or_else(|| Error::new(E_FAIL, "capture hasn't produced a frame yet"))?;
        // Any program may be heard before it's over, so each gets its track now. The ones that
        // weren't needed are removed at the end.
        let slots: Vec<usize> = clip.formats.slots.clone().collect();
        let mut recording = Recording {
            writer: Mp4Writer::create(path, &clip.formats, &slots)?,
            formats: clip.formats.clone(),
            base: clip.base,
            end: clip.base,
            hold: None,
            from: clip.base,
            kept: match kept {
                Some(path) => {
                    Mp4Writer::kept(path, &clip.formats, &slots)?.map(|w| (w, path.to_path_buf()))
                }
                None => None,
            },
            muted: false,
        };
        let muted = state.last_muted.is_some_and(|at| at >= clip.base);
        for packet in &clip.packets {
            recording.write(&packet.load()?, muted)?;
        }
        state.recording_error = None;
        state.recording = Some(recording);
        self.slots.set_recording(true);
        Ok(())
    }

    /// Finishes the file, or returns `None` if nothing was being recorded.
    pub fn stop_recording(&self) -> Result<Option<Finished>> {
        let (recording, error) = {
            let mut state = lock(&self.state);
            (state.recording.take(), state.recording_error.take())
        };
        let finished = match (recording, error) {
            (_, Some(e)) => Err(e),
            (Some(recording), None) => self.finish(recording).map(Some),
            (None, None) => Ok(None),
        };
        // Only now, so the programs' tracks can still be told apart above.
        self.slots.set_recording(false);
        finished
    }

    fn finish(&self, recording: Recording) -> Result<Finished> {
        let Recording {
            writer,
            formats,
            base,
            end,
            kept,
            muted,
            ..
        } = recording;
        let heard = writer.finish(end, base)?;
        let kept = match kept {
            Some((writer, path)) => {
                let heard = writer.finish(end, base)?;
                if !muted {
                    let _ = std::fs::remove_file(path);
                }
                muted.then_some(heard)
            }
            None => None,
        };
        Ok(Finished {
            length: ticks(end - base),
            tracks: self.sounds(&formats, &heard),
            kept: kept.map(|heard| self.sounds(&formats, &heard)),
            joined: false,
        })
    }

    /// Stops writing to the recording without ending it. Returns false if nothing is being
    /// recorded.
    pub fn pause_recording(&self) -> bool {
        match &mut lock(&self.state).recording {
            Some(recording) => {
                recording.hold = Some(Hold::Paused);
                true
            }
            None => false,
        }
    }

    /// Carries on a paused recording. It picks up at the next keyframe, within a second.
    pub fn resume_recording(&self) {
        if let Some(recording) = &mut lock(&self.state).recording
            && recording.hold == Some(Hold::Paused)
        {
            recording.hold = Some(Hold::Resuming);
        }
    }

    /// How long the recording in progress is so far, pauses left out, and whether it's paused.
    pub fn recorded(&self) -> Option<(Duration, bool)> {
        let state = lock(&self.state);
        let recording = state.recording.as_ref()?;
        Some((
            ticks(recording.end - recording.base),
            recording.hold.is_some(),
        ))
    }

    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Bytes of video and audio produced since the session started.
    pub fn encoded_bytes(&self) -> u64 {
        self.encoded.load(Ordering::Relaxed)
    }

    /// Length and size in bytes of what's currently held for instant replay, which is what
    /// saving right now would write.
    pub fn buffered(&self) -> (Duration, u64) {
        let state = lock(&self.state);
        let length = state
            .ring
            .span()
            .map_or(Duration::ZERO, |(start, end)| ticks(end - start));
        (length, state.ring.bytes)
    }

    /// True while the size limit, not the requested length, decides how much is kept.
    pub fn replay_limited(&self) -> bool {
        lock(&self.state).ring.limited
    }

    /// Changes how much is kept for instant replay without interrupting capture. A longer
    /// length fills up from what's already held; a shorter one drops the oldest part.
    pub fn set_replay_length(&self, replay: Duration) {
        lock(&self.state).ring.set_length(replay);
    }

    pub fn is_recording(&self) -> bool {
        lock(&self.state).recording.is_some()
    }

    /// False once capture has ended on its own; `stop` then returns why.
    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    /// Takes effect within a few milliseconds; audio already buffered is unchanged.
    pub fn set_mic_muted(&self, muted: bool) {
        self.mic_muted.store(muted, Ordering::Relaxed);
    }

    /// Stops capture, finishing any recording in progress.
    pub fn stop(mut self) -> Result<RecordStats> {
        let stats = self.shutdown();
        self.stop_recording()?;
        stats
    }

    fn shutdown(&mut self) -> Result<RecordStats> {
        self.stop.store(true, Ordering::Relaxed);
        let worker = self.worker.take().expect("shutdown called twice");
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.shutdown();
        }
        let _ = self.stop_recording();
    }
}

impl Recording {
    fn write(&mut self, packet: &Packet, muted: bool) -> Result<()> {
        // Sound from before the pause can arrive after it; that still belongs in the file.
        let before_pause = packet.track != Track::Video && packet.time < self.end;
        match self.hold {
            Some(Hold::Paused) if before_pause => {}
            Some(Hold::Paused) => return Ok(()),
            Some(Hold::Resuming) if packet.track == Track::Video && packet.keyframe => {
                let before = self.base;
                self.base += packet.time - self.end;
                let kept = self.kept.as_mut().map(|(writer, _)| writer);
                for writer in std::iter::once(&mut self.writer).chain(kept) {
                    writer.fill(self.end, before)?;
                    writer.skip_to(packet.time);
                }
                self.from = packet.time;
                self.hold = None;
            }
            Some(Hold::Resuming) if before_pause => {}
            Some(Hold::Resuming) => return Ok(()),
            None => {}
        }
        if packet.time < self.from {
            return Ok(());
        }
        if packet.track == Track::Video {
            self.end = packet.time + packet.duration;
        }
        self.muted |= muted;
        if let Some((kept, _)) = &mut self.kept {
            kept.write(packet, self.base)?;
        }
        self.writer.write(packet, self.base)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ticks(hundred_ns: i64) -> Duration {
    Duration::from_nanos(hundred_ns.max(0) as u64 * 100)
}
