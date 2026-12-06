use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;

use crate::mux::Mp4Writer;
use crate::pipeline::{Formats, Packet, Pipeline, Track};
use crate::{CaptureOptions, RecordStats, Runtime, SessionInfo};

/// One running capture. It always keeps the last `replay` of encoded video and audio in memory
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
    base: i64,
    end: i64,
}

// Media Foundation objects are free-threaded, and the writer is only touched under the state
// lock.
unsafe impl Send for Recording {}

impl Session {
    /// Starts capturing. Returns once the pipeline is up, or with the error that prevented it.
    /// `replay_max_bytes` bounds the memory instant replay may use, whatever `replay` asks for.
    pub fn start(opts: CaptureOptions, replay: Duration, replay_max_bytes: u64) -> Result<Self> {
        let runtime = Runtime::start()?;
        let state = Arc::new(Mutex::new(State {
            ring: Ring::new(replay, replay_max_bytes),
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
                        state.ring.push(packet);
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
            writer.write(packet, clip.base)?;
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
        };
        for packet in &clip.packets {
            recording.write(packet)?;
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

    /// True while the memory limit, not the requested length, decides how much is kept.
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

/// Encoded packets covering the configured length, or as much of it as fits in the memory limit.
/// Video always starts on a keyframe so a clip can be cut from the front without re-encoding;
/// audio is kept for the same time span.
struct Ring {
    video: VecDeque<Packet>,
    audio: Vec<VecDeque<Packet>>,
    length: i64,
    /// Most the ring may hold. Past it, the oldest video goes even if that leaves less than
    /// `length`.
    max_bytes: u64,
    bytes: u64,
    /// The last trim was forced by `max_bytes` rather than `length`.
    limited: bool,
    formats: Option<Formats>,
}

struct Clip {
    formats: Formats,
    /// Time of the first video frame; everything is written relative to it.
    base: i64,
    end: i64,
    /// All tracks, in time order.
    packets: Vec<Packet>,
}

impl Ring {
    fn new(length: Duration, max_bytes: u64) -> Self {
        Self {
            video: VecDeque::new(),
            audio: Vec::new(),
            length: (length.as_nanos() / 100) as i64,
            max_bytes,
            bytes: 0,
            limited: false,
            formats: None,
        }
    }

    fn set_length(&mut self, length: Duration) {
        self.length = (length.as_nanos() / 100) as i64;
        self.trim();
    }

    fn push(&mut self, packet: Packet) {
        self.bytes += packet.data.len() as u64;
        let Track::Audio(track) = packet.track else {
            self.video.push_back(packet);
            return self.trim();
        };
        if self.audio.len() <= track {
            self.audio.resize_with(track + 1, VecDeque::new);
        }
        self.audio[track].push_back(packet);
    }

    /// Drops the oldest video, one keyframe interval at a time, while what's left still covers
    /// the configured length or the ring is over its memory limit.
    fn trim(&mut self) {
        let Some(last) = self.video.back() else {
            return;
        };
        let end = last.time + last.duration;
        let mut limited = false;
        while let Some(next) = self
            .video
            .iter()
            .skip(1)
            .position(|p| p.keyframe)
            .map(|i| i + 1)
        {
            let covered = end - self.video[next].time >= self.length;
            let over = self.bytes > self.max_bytes;
            if !covered && !over {
                break;
            }
            limited = !covered;
            let dropped: u64 = self.video.drain(..next).map(|p| p.data.len() as u64).sum();
            self.bytes -= dropped;
        }
        // Only a trim that actually ran says anything about why the ring is the size it is.
        if end - self.video[0].time >= self.length {
            self.limited = false;
        } else if limited {
            self.limited = true;
        }

        let start = self.video[0].time;
        for track in &mut self.audio {
            while let Some(packet) = track.front().filter(|p| p.time < start) {
                self.bytes -= packet.data.len() as u64;
                track.pop_front();
            }
        }
    }

    /// Start and end time of the buffered video.
    fn span(&self) -> Option<(i64, i64)> {
        let last = self.video.back()?;
        Some((self.video.front()?.time, last.time + last.duration))
    }

    fn snapshot(&self) -> Option<Clip> {
        let formats = self.formats.clone()?;
        let (base, end) = self.span()?;

        let audio = self.audio.iter().flatten().filter(|p| p.time >= base);
        let mut packets: Vec<Packet> = self.video.iter().chain(audio).cloned().collect();
        // Stable, so the opening keyframe stays ahead of audio with the same timestamp.
        packets.sort_by_key(|p| p.time);
        Some(Clip {
            formats,
            base,
            end,
            packets,
        })
    }

    /// Like `snapshot`, but only from the most recent keyframe on.
    fn tail(&self) -> Option<Clip> {
        let mut clip = self.snapshot()?;
        let base = self.video.iter().rev().find(|p| p.keyframe)?.time;
        clip.packets.retain(|p| p.time >= base);
        clip.base = base;
        Some(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::{EncoderConfig, RateControl};
    use crate::pipeline::VideoFormat;

    const SEC: i64 = 10_000_000;

    /// 10 fps with a keyframe every second.
    fn video(i: i64) -> Packet {
        Packet {
            track: Track::Video,
            data: Arc::from([0u8; 1].as_slice()),
            time: i * SEC / 10,
            duration: SEC / 10,
            keyframe: i % 10 == 0,
        }
    }

    /// 50 packets per second.
    fn audio(i: i64) -> Packet {
        Packet {
            track: Track::Audio(0),
            data: Arc::from([0u8; 1].as_slice()),
            time: i * SEC / 50,
            duration: SEC / 50,
            keyframe: true,
        }
    }

    fn formats() -> Formats {
        Formats {
            video: VideoFormat {
                config: EncoderConfig {
                    width: 2,
                    height: 2,
                    fps: 10,
                    rate: RateControl::Cbr { bitrate: 1 },
                },
                sequence_header: Vec::new(),
            },
            audio: Vec::new(),
        }
    }

    fn span(ring: &Ring) -> (i64, i64) {
        let first = ring.video.front().unwrap();
        let last = ring.video.back().unwrap();
        (first.time, last.time + last.duration)
    }

    #[test]
    fn keeps_at_least_the_length_and_starts_on_keyframe() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        for i in 0..100 {
            ring.push(video(i));
            assert!(ring.video.front().unwrap().keyframe);
            let (start, end) = span(&ring);
            assert!(
                end - start >= (3 * SEC).min(end),
                "buffer shorter than requested"
            );
            assert!(
                end - start < 4 * SEC,
                "buffer holds more than one extra GOP"
            );
        }
    }

    #[test]
    fn exact_multiple_trims_to_length() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        for i in 0..60 {
            ring.push(video(i));
        }
        assert_eq!(span(&ring), (3 * SEC, 6 * SEC));
    }

    #[test]
    fn snapshot_needs_formats() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        ring.push(video(0));
        assert!(ring.snapshot().is_none());
    }

    #[test]
    fn audio_is_trimmed_with_video() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        for i in 0..300 {
            ring.push(audio(i));
        }
        for i in 0..60 {
            ring.push(video(i));
        }
        assert_eq!(ring.audio[0].front().unwrap().time, 3 * SEC);
    }

    #[test]
    fn snapshot_is_time_ordered_and_starts_with_the_keyframe() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        ring.formats = Some(formats());
        // Audio starts half a second before video.
        for i in 0..100 {
            ring.push(audio(i));
        }
        for i in 5..20 {
            ring.push(video(i));
        }
        let clip = ring.snapshot().unwrap();
        assert_eq!((clip.base, clip.end), (SEC / 2, 2 * SEC));
        assert_eq!(clip.packets[0].track, Track::Video);
        assert!(clip.packets.windows(2).all(|w| w[0].time <= w[1].time));
        assert!(clip.packets.iter().all(|p| p.time >= clip.base));
    }

    #[test]
    fn length_can_change_while_running() {
        let mut ring = Ring::new(Duration::from_secs(5), u64::MAX);
        for i in 0..80 {
            ring.push(video(i));
        }
        assert_eq!(span(&ring), (3 * SEC, 8 * SEC));
        // Shorter: trimmed at once, still on a keyframe.
        ring.set_length(Duration::from_secs(2));
        assert_eq!(span(&ring), (6 * SEC, 8 * SEC));
        // Longer: nothing is lost, it just keeps more from here on.
        ring.set_length(Duration::from_secs(10));
        for i in 80..200 {
            ring.push(video(i));
        }
        assert_eq!(span(&ring), (10 * SEC, 20 * SEC));
    }

    #[test]
    fn memory_limit_wins_over_length() {
        // Each packet is one byte: 10 a second of video. Room for about four seconds.
        let mut ring = Ring::new(Duration::from_secs(60), 45);
        for i in 0..300 {
            ring.push(video(i));
            assert!(ring.bytes <= 45 + 10, "{} bytes held", ring.bytes);
            assert!(ring.video.front().unwrap().keyframe);
        }
        assert!(ring.limited);
        let (start, end) = span(&ring);
        assert!(end - start <= 5 * SEC);
        assert_eq!(ring.bytes, ring.video.len() as u64);

        // With a length the limit can hold, it stops being the constraint.
        ring.set_length(Duration::from_secs(2));
        for i in 300..340 {
            ring.push(video(i));
        }
        assert!(!ring.limited);
    }

    #[test]
    fn byte_count_follows_audio_too() {
        let mut ring = Ring::new(Duration::from_secs(2), u64::MAX);
        for i in 0..500 {
            ring.push(audio(i));
        }
        for i in 0..100 {
            ring.push(video(i));
        }
        let held: usize = ring.audio[0].len() + ring.video.len();
        assert_eq!(ring.bytes, held as u64);
    }

    #[test]
    fn tail_starts_at_the_latest_keyframe() {
        let mut ring = Ring::new(Duration::from_secs(3), u64::MAX);
        ring.formats = Some(formats());
        for i in 0..100 {
            ring.push(audio(i));
        }
        for i in 0..17 {
            ring.push(video(i));
        }
        let clip = ring.tail().unwrap();
        assert_eq!(clip.base, SEC);
        assert_eq!(clip.packets[0].track, Track::Video);
        assert!(clip.packets[0].keyframe);
        assert!(clip.packets.iter().all(|p| p.time >= SEC));
    }

    #[test]
    fn zero_length_ring_keeps_the_current_gop() {
        let mut ring = Ring::new(Duration::ZERO, u64::MAX);
        for i in 0..35 {
            ring.push(video(i));
        }
        assert_eq!(ring.video.front().unwrap().time, 3 * SEC);
        assert_eq!(ring.video.len(), 5);
    }
}
