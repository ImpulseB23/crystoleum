use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;

use crate::mux::Mp4Writer;
use crate::pipeline::{Packet, Pipeline, Track};
use crate::ring::Ring;
use crate::{CaptureOptions, RecordStats, Runtime, SessionInfo};

/// One running capture. It always keeps the last `replay` of encoded video and audio on disk
/// (instant replay) and can write a recording to disk at the same time, from the same encoder.
/// Capture runs on its own thread until `stop` or drop.
pub struct Session {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    info: SessionInfo,
    worker: Option<JoinHandle<Result<RecordStats>>>,
    // Keeps Media Foundation up for recordings finalized after the capture thread has exited.
    _runtime: Runtime,
}

struct State {
    ring: Ring,
    recording: Option<Recording>,
    /// A write error ends the recording; it's reported when the recording is stopped.
    recording_error: Option<Error>,
}

struct Recording {
    writer: Mp4Writer,
    /// Session time that the start of the file corresponds to. A pause moves it forward by as
    /// long as the pause lasted, so the file carries on where it stopped.
    base: i64,
    end: i64,
    hold: Option<Hold>,
    /// Packets from before this moment belong to a pause and are left out.
    from: i64,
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
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let mic_muted = opts.mic_muted.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);

        let worker = thread::Builder::new()
            .name("iterum-capture".into())
            .spawn({
                let state = state.clone();
                let stop = stop.clone();
                move || {
                    let pipeline = match Pipeline::new(&opts) {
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
                        let mut state = lock(&state);
                        if state.ring.formats.is_none() {
                            state.ring.formats = Some(formats.clone());
                        }
                        if let Some(recording) = &mut state.recording
                            && let Err(e) = recording.write(&packet)
                        {
                            state.recording = None;
                            state.recording_error = Some(e);
                        }
                        state.ring.push(&packet)?;
                        Ok(())
                    })
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

        let mut session = Self {
            state,
            stop,
            mic_muted,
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

    /// Writes what's currently buffered to `path` and returns the clip length. Capture keeps
    /// running while the file is written.
    pub fn save_replay(&self, path: &Path) -> Result<Duration> {
        let clip = lock(&self.state)
            .ring
            .snapshot()
            .ok_or_else(|| Error::new(E_FAIL, "replay buffer is empty"))?;

        let writer = Mp4Writer::create(path, &clip.formats)?;
        for packet in &clip.packets {
            writer.write(&packet.load()?, clip.base)?;
        }
        writer.finish()?;
        Ok(ticks(clip.end - clip.base))
    }

    /// Starts writing to `path`. The file begins at the most recent keyframe, so up to a second
    /// from before the call is included rather than anything after it being lost.
    pub fn start_recording(&self, path: &Path) -> Result<()> {
        let mut state = lock(&self.state);
        if state.recording.is_some() {
            return Err(Error::new(E_FAIL, "already recording"));
        }
        let clip = state
            .ring
            .tail()
            .ok_or_else(|| Error::new(E_FAIL, "capture hasn't produced a frame yet"))?;
        let mut recording = Recording {
            writer: Mp4Writer::create(path, &clip.formats)?,
            base: clip.base,
            end: clip.base,
            hold: None,
            from: clip.base,
        };
        for packet in &clip.packets {
            recording.write(&packet.load()?)?;
        }
        state.recording_error = None;
        state.recording = Some(recording);
        Ok(())
    }

    /// Finishes the file and returns its length, or `None` if nothing was being recorded.
    pub fn stop_recording(&self) -> Result<Option<Duration>> {
        let (recording, error) = {
            let mut state = lock(&self.state);
            (state.recording.take(), state.recording_error.take())
        };
        if let Some(e) = error {
            return Err(e);
        }
        let Some(recording) = recording else {
            return Ok(None);
        };
        let length = ticks(recording.end - recording.base);
        recording.writer.finish()?;
        Ok(Some(length))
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
        Some((ticks(recording.end - recording.base), recording.hold.is_some()))
    }

    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Length and size in bytes of what's currently held for instant replay, which is what
    /// saving right now would write.
    pub fn buffered(&self) -> (Duration, u64) {
        let state = lock(&self.state);
        let length = state.ring.span().map_or(Duration::ZERO, |(start, end)| ticks(end - start));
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
    fn write(&mut self, packet: &Packet) -> Result<()> {
        // Sound from before the pause can arrive after it; that still belongs in the file.
        let before_pause = packet.track != Track::Video && packet.time < self.end;
        match self.hold {
            Some(Hold::Paused) if before_pause => {}
            Some(Hold::Paused) => return Ok(()),
            Some(Hold::Resuming) if packet.track == Track::Video && packet.keyframe => {
                self.base += packet.time - self.end;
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
        self.writer.write(packet, self.base)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ticks(hundred_ns: i64) -> Duration {
    Duration::from_nanos(hundred_ns.max(0) as u64 * 100)
}

