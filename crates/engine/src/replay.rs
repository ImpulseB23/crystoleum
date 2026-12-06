use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;

use crate::mux::Mp4Writer;
use crate::pipeline::{Packet, Pipeline, VideoFormat};
use crate::{CaptureOptions, RecordStats, Runtime};

/// Instant replay: keeps the last N seconds of encoded video in memory and writes them out on
/// demand. Capture runs on its own thread until `stop` or drop.
pub struct Replay {
    ring: Arc<Mutex<Ring>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<RecordStats>>>,
}

impl Replay {
    /// Starts capturing. Returns once the pipeline is up, or with the error that prevented it.
    pub fn start(opts: CaptureOptions, seconds: u32) -> Result<Self> {
        let ring = Arc::new(Mutex::new(Ring::new(Duration::from_secs(seconds as u64))));
        let stop = Arc::new(AtomicBool::new(false));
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
                    pipeline.run(&stop, |format, packet| {
                        let mut ring = ring.lock().unwrap_or_else(PoisonError::into_inner);
                        if ring.format.is_none() {
                            ring.format = Some(format.clone());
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
        let (format, packets) = self
            .ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .snapshot()
            .ok_or_else(|| Error::new(E_FAIL, "replay buffer is empty"))?;

        let _runtime = Runtime::start()?;
        let base = packets[0].time;
        let writer = Mp4Writer::create(path, &format)?;
        for packet in &packets {
            writer.write(packet, base)?;
        }
        writer.finish()?;

        let last = packets.last().expect("snapshot is never empty");
        Ok(Duration::from_nanos(
            (last.time + last.duration - base) as u64 * 100,
        ))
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

/// Encoded packets covering at least the configured length, always starting on a keyframe so a
/// clip can be cut from the front without re-encoding.
struct Ring {
    packets: VecDeque<Packet>,
    length: i64,
    format: Option<VideoFormat>,
}

impl Ring {
    fn new(length: Duration) -> Self {
        Self {
            packets: VecDeque::new(),
            length: (length.as_nanos() / 100) as i64,
            format: None,
        }
    }

    fn push(&mut self, packet: Packet) {
        let end = packet.time + packet.duration;
        self.packets.push_back(packet);
        // Drop the oldest GOP whenever the next one alone still covers the full length.
        while let Some(next) = self
            .packets
            .iter()
            .skip(1)
            .position(|p| p.keyframe)
            .map(|i| i + 1)
        {
            if end - self.packets[next].time < self.length {
                break;
            }
            self.packets.drain(..next);
        }
    }

    fn snapshot(&self) -> Option<(VideoFormat, Vec<Packet>)> {
        let format = self.format.clone()?;
        let start = self.packets.iter().position(|p| p.keyframe)?;
        Some((format, self.packets.range(start..).cloned().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: i64 = 10_000_000;

    /// 10 fps with a keyframe every second.
    fn packet(i: i64) -> Packet {
        Packet {
            data: Arc::from([0u8; 1].as_slice()),
            time: i * SEC / 10,
            duration: SEC / 10,
            keyframe: i % 10 == 0,
        }
    }

    fn span(ring: &Ring) -> (i64, i64) {
        let first = ring.packets.front().unwrap();
        let last = ring.packets.back().unwrap();
        (first.time, last.time + last.duration)
    }

    #[test]
    fn keeps_at_least_the_length_and_starts_on_keyframe() {
        let mut ring = Ring::new(Duration::from_secs(3));
        for i in 0..100 {
            ring.push(packet(i));
            assert!(ring.packets.front().unwrap().keyframe);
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
            ring.push(packet(i));
        }
        assert_eq!(span(&ring), (3 * SEC, 6 * SEC));
    }

    #[test]
    fn snapshot_needs_format() {
        let mut ring = Ring::new(Duration::from_secs(3));
        ring.push(packet(0));
        assert!(ring.snapshot().is_none());
    }
}
