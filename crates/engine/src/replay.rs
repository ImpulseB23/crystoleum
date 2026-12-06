use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;

use crate::mux::Mp4Writer;
use crate::pipeline::{Formats, Packet, Pipeline, Track};
use crate::{CaptureOptions, RecordStats, Runtime};

/// Instant replay: keeps the last N seconds of encoded video in memory and writes them out on
/// demand. Capture runs on its own thread until `stop` or drop.
pub struct Replay {
    ring: Arc<Mutex<Ring>>,
    stop: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<RecordStats>>>,
}

impl Replay {
    /// Starts capturing. Returns once the pipeline is up, or with the error that prevented it.
    pub fn start(opts: CaptureOptions, seconds: u32) -> Result<Self> {
        let ring = Arc::new(Mutex::new(Ring::new(Duration::from_secs(seconds as u64))));
        let stop = Arc::new(AtomicBool::new(false));
        let mic_muted = opts.mic_muted.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);

        let worker = thread::Builder::new()
            .name("iterum-capture".into())
            .spawn({
                let ring = ring.clone();
                let stop = stop.clone();
                move || {
                    let started = Runtime::start().and_then(|rt| Ok((rt, Pipeline::new(&opts)?)));
                    let (_runtime, pipeline) = match started {
                        Ok(s) => {
                            let _ = ready_tx.send(Ok(()));
                            s
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e.clone()));
                            return Err(e);
                        }
                    };
                    pipeline.run(&stop, |formats, packet| {
                        let mut ring = ring.lock().unwrap_or_else(PoisonError::into_inner);
                        if ring.formats.is_none() {
                            ring.formats = Some(formats.clone());
                        }
                        ring.push(packet);
                        Ok(())
                    })
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

        let mut replay = Self {
            ring,
            stop,
            mic_muted,
            worker: Some(worker),
        };
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(replay),
            Ok(Err(e)) => {
                let _ = replay.shutdown();
                Err(e)
            }
            // The worker only exits without reporting by panicking; joining re-raises that here.
            Err(_) => {
                let _ = replay.shutdown();
                Err(Error::new(E_FAIL, "capture thread exited during startup"))
            }
        }
    }

    /// Writes what's currently buffered to `path` and returns the clip length. Capture keeps
    /// running while the file is written.
    pub fn save(&self, path: &Path) -> Result<Duration> {
        let clip = self
            .ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .snapshot()
            .ok_or_else(|| Error::new(E_FAIL, "replay buffer is empty"))?;

        let _runtime = Runtime::start()?;
        let writer = Mp4Writer::create(path, &clip.formats)?;
        for packet in &clip.packets {
            writer.write(packet, clip.base)?;
        }
        writer.finish()?;
        Ok(Duration::from_nanos((clip.end - clip.base) as u64 * 100))
    }

    /// Takes effect within a few milliseconds; audio already buffered is unchanged.
    pub fn set_mic_muted(&self, muted: bool) {
        self.mic_muted.store(muted, Ordering::Relaxed);
    }

    pub fn stop(mut self) -> Result<RecordStats> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<RecordStats> {
        self.stop.store(true, Ordering::Relaxed);
        let worker = self.worker.take().expect("shutdown called twice");
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.shutdown();
        }
    }
}

/// Encoded packets covering at least the configured length. Video always starts on a keyframe so
/// a clip can be cut from the front without re-encoding; audio is kept for the same time span.
struct Ring {
    video: VecDeque<Packet>,
    audio: Vec<VecDeque<Packet>>,
    length: i64,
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
    fn new(length: Duration) -> Self {
        Self {
            video: VecDeque::new(),
            audio: Vec::new(),
            length: (length.as_nanos() / 100) as i64,
            formats: None,
        }
    }

    fn push(&mut self, packet: Packet) {
        let Track::Audio(track) = packet.track else {
            return self.push_video(packet);
        };
        if self.audio.len() <= track {
            self.audio.resize_with(track + 1, VecDeque::new);
        }
        self.audio[track].push_back(packet);
    }

    fn push_video(&mut self, packet: Packet) {
        let end = packet.time + packet.duration;
        self.video.push_back(packet);
        // Drop the oldest GOP whenever the next one alone still covers the full length.
        while let Some(next) = self
            .video
            .iter()
            .skip(1)
            .position(|p| p.keyframe)
            .map(|i| i + 1)
        {
            if end - self.video[next].time < self.length {
                break;
            }
            self.video.drain(..next);
        }
        let start = self.video[0].time;
        for track in &mut self.audio {
            while track.front().is_some_and(|p| p.time < start) {
                track.pop_front();
            }
        }
    }

    fn snapshot(&self) -> Option<Clip> {
        let formats = self.formats.clone()?;
        let first = self.video.front()?;
        let last = self.video.back()?;
        let (base, end) = (first.time, last.time + last.duration);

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
        let mut ring = Ring::new(Duration::from_secs(3));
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
        let mut ring = Ring::new(Duration::from_secs(3));
        for i in 0..60 {
            ring.push(video(i));
        }
        assert_eq!(span(&ring), (3 * SEC, 6 * SEC));
    }

    #[test]
    fn snapshot_needs_formats() {
        let mut ring = Ring::new(Duration::from_secs(3));
        ring.push(video(0));
        assert!(ring.snapshot().is_none());
    }

    #[test]
    fn audio_is_trimmed_with_video() {
        let mut ring = Ring::new(Duration::from_secs(3));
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
        let mut ring = Ring::new(Duration::from_secs(3));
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
}
