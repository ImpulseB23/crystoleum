use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_READ};

use crate::pipeline::{Formats, Packet, Track};

const SEGMENT_BYTES: u64 = 32 << 20;

/// Encoded packets covering the configured length, or as much of it as fits in the size limit.
/// The bytes live in segment files on disk; only this index of them is in memory. Video always
/// starts on a keyframe so a clip can be cut from the front without re-encoding; audio is kept
/// for the same time span.
pub struct Ring {
    dir: PathBuf,
    /// The segment being appended to, and how much of it is written.
    head: Option<(Arc<File>, u64)>,
    video: VecDeque<Stored>,
    audio: Vec<VecDeque<Stored>>,
    length: i64,
    /// Most the ring may hold. Past it, the oldest video goes even if that leaves less than
    /// `length`.
    max_bytes: u64,
    pub bytes: u64,
    /// The last trim was forced by `max_bytes` rather than `length`.
    pub limited: bool,
    pub formats: Option<Formats>,
}

/// A buffered packet whose bytes are in a segment file. Holding one keeps that file alive, so a
/// clip can still be read after the ring has moved past it; Windows deletes the file when the
/// last holder lets go.
#[derive(Clone)]
pub struct Stored {
    pub track: Track,
    pub time: i64,
    pub duration: i64,
    pub keyframe: bool,
    pub muted: bool,
    segment: Arc<File>,
    offset: u64,
    len: u32,
}

#[derive(Clone)]
pub struct Clip {
    pub formats: Formats,
    /// Time of the first video frame; everything is written relative to it.
    pub base: i64,
    pub end: i64,
    /// All tracks, in time order.
    pub packets: Vec<Stored>,
}

impl Stored {
    pub fn load(&self) -> io::Result<Packet> {
        let mut data = vec![0; self.len as usize];
        let mut filled = 0;
        while filled < data.len() {
            let at = self.offset + filled as u64;
            match self.segment.seek_read(&mut data[filled..], at)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => filled += n,
            }
        }
        Ok(Packet {
            track: self.track,
            data: data.into(),
            time: self.time,
            duration: self.duration,
            keyframe: self.keyframe,
            muted: self.muted,
        })
    }
}

impl Clip {
    /// This clip and `later`, cut from the same buffer further on, as the one stretch they
    /// cover between them. `later` has to start before this one ends.
    pub fn followed_by(mut self, later: Clip) -> Clip {
        self.packets.retain(|p| p.time < later.base);
        self.packets.extend(later.packets);
        Clip {
            formats: later.formats,
            base: self.base,
            end: later.end,
            packets: self.packets,
        }
    }

    /// The program tracks something can be heard in, or with `unmuted` could have been if
    /// desktop audio hadn't been muted.
    pub fn programs(&self, unmuted: bool) -> Vec<usize> {
        let heard = |slot: &usize| {
            self.packets
                .iter()
                .any(|p| p.track == Track::Audio(*slot) && (unmuted || !p.muted))
        };
        self.formats.slots.clone().filter(heard).collect()
    }
}

impl Ring {
    pub fn new(dir: &Path, length: Duration, max_bytes: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        // Segments normally vanish with their last handle. Ones a power cut left behind are
        // removed here; those of a session that's still running are locked and stay.
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "buf") {
                let _ = fs::remove_file(path);
            }
        }
        Ok(Self {
            dir: dir.to_owned(),
            head: None,
            video: VecDeque::new(),
            audio: Vec::new(),
            length: (length.as_nanos() / 100) as i64,
            max_bytes,
            bytes: 0,
            limited: false,
            formats: None,
        })
    }

    pub fn set_length(&mut self, length: Duration) {
        self.length = (length.as_nanos() / 100) as i64;
        self.trim();
    }

    pub fn push(&mut self, packet: &Packet) -> io::Result<()> {
        let stored = self.store(packet)?;
        self.bytes += stored.len as u64;
        let Track::Audio(track) = stored.track else {
            self.video.push_back(stored);
            self.trim();
            return Ok(());
        };
        if self.audio.len() <= track {
            self.audio.resize_with(track + 1, VecDeque::new);
        }
        self.audio[track].push_back(stored);
        Ok(())
    }

    fn store(&mut self, packet: &Packet) -> io::Result<Stored> {
        let len = packet.data.len() as u64;
        let (segment, used) = match &mut self.head {
            Some(head) if head.1 + len <= SEGMENT_BYTES => head,
            head => head.insert((Arc::new(segment(&self.dir)?), 0)),
        };
        let offset = *used;
        let mut written = 0;
        while written < packet.data.len() {
            written += segment.seek_write(&packet.data[written..], offset + written as u64)?;
        }
        *used += len;
        Ok(Stored {
            track: packet.track,
            time: packet.time,
            duration: packet.duration,
            keyframe: packet.keyframe,
            muted: packet.muted,
            segment: segment.clone(),
            offset,
            len: len as u32,
        })
    }

    /// Drops the oldest video, one keyframe interval at a time, while what's left still covers
    /// the configured length or the ring is over its size limit.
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
            let dropped: u64 = self.video.drain(..next).map(|p| p.len as u64).sum();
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
                self.bytes -= packet.len as u64;
                track.pop_front();
            }
        }
    }

    /// Start and end time of the buffered video.
    pub fn span(&self) -> Option<(i64, i64)> {
        let last = self.video.back()?;
        Some((self.video.front()?.time, last.time + last.duration))
    }

    pub fn snapshot(&self) -> Option<Clip> {
        let formats = self.formats.clone()?;
        let (base, end) = self.span()?;

        let audio = self.audio.iter().flatten().filter(|p| p.time >= base);
        let mut packets: Vec<Stored> = self.video.iter().chain(audio).cloned().collect();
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
    pub fn tail(&self) -> Option<Clip> {
        let mut clip = self.snapshot()?;
        let base = self.video.iter().rev().find(|p| p.keyframe)?.time;
        clip.packets.retain(|p| p.time >= base);
        clip.base = base;
        Some(clip)
    }
}

fn segment(dir: &Path) -> io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "{}-{}.buf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::{Codec, EncoderConfig, RateControl};
    use crate::pipeline::VideoFormat;

    const SEC: i64 = 10_000_000;

    fn ring(seconds: u64, max_bytes: u64) -> Ring {
        let dir = std::env::temp_dir().join("crystoleum-ring-tests");
        Ring::new(&dir, Duration::from_secs(seconds), max_bytes).unwrap()
    }

    /// 10 fps with a keyframe every second.
    fn video(i: i64) -> Packet {
        Packet {
            track: Track::Video,
            data: Arc::from([i as u8].as_slice()),
            time: i * SEC / 10,
            duration: SEC / 10,
            keyframe: i % 10 == 0,
            muted: false,
        }
    }

    /// 50 packets per second.
    fn audio(i: i64) -> Packet {
        Packet {
            track: Track::Audio(0),
            data: Arc::from([i as u8].as_slice()),
            time: i * SEC / 50,
            duration: SEC / 50,
            keyframe: true,
            muted: false,
        }
    }

    fn formats() -> Formats {
        Formats {
            video: VideoFormat {
                config: EncoderConfig {
                    codec: Codec::H264,
                    width: 2,
                    height: 2,
                    fps: 10,
                    rate: RateControl::Cbr { bitrate: 1 },
                    ten_bit: false,
                    full_chroma: false,
                },
                sequence_header: Vec::new(),
            },
            audio: Vec::new(),
            kept: Vec::new(),
            sounds: Vec::new(),
            slots: 0..0,
            silence: Arc::from([].as_slice()),
        }
    }

    #[test]
    fn keeps_at_least_the_length_and_starts_on_keyframe() {
        let mut ring = ring(3, u64::MAX);
        for i in 0..100 {
            ring.push(&video(i)).unwrap();
            assert!(ring.video.front().unwrap().keyframe);
            let (start, end) = ring.span().unwrap();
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
        let mut ring = ring(3, u64::MAX);
        for i in 0..60 {
            ring.push(&video(i)).unwrap();
        }
        assert_eq!(ring.span(), Some((3 * SEC, 6 * SEC)));
    }

    #[test]
    fn snapshot_needs_formats() {
        let mut ring = ring(3, u64::MAX);
        ring.push(&video(0)).unwrap();
        assert!(ring.snapshot().is_none());
    }

    #[test]
    fn audio_is_trimmed_with_video() {
        let mut ring = ring(3, u64::MAX);
        for i in 0..300 {
            ring.push(&audio(i)).unwrap();
        }
        for i in 0..60 {
            ring.push(&video(i)).unwrap();
        }
        assert_eq!(ring.audio[0].front().unwrap().time, 3 * SEC);
    }

    #[test]
    fn snapshot_is_time_ordered_and_starts_with_the_keyframe() {
        let mut ring = ring(3, u64::MAX);
        ring.formats = Some(formats());
        // Audio starts half a second before video.
        for i in 0..100 {
            ring.push(&audio(i)).unwrap();
        }
        for i in 5..20 {
            ring.push(&video(i)).unwrap();
        }
        let clip = ring.snapshot().unwrap();
        assert_eq!((clip.base, clip.end), (SEC / 2, 2 * SEC));
        assert_eq!(clip.packets[0].track, Track::Video);
        assert!(clip.packets.windows(2).all(|w| w[0].time <= w[1].time));
        assert!(clip.packets.iter().all(|p| p.time >= clip.base));
    }

    #[test]
    fn packets_come_back_from_disk_unchanged() {
        let mut ring = ring(3, u64::MAX);
        ring.formats = Some(formats());
        for i in 0..100 {
            ring.push(&audio(i)).unwrap();
        }
        for i in 0..20 {
            ring.push(&video(i)).unwrap();
        }
        for stored in ring.snapshot().unwrap().packets {
            let packet = stored.load().unwrap();
            let per_second = if packet.track == Track::Video { 10 } else { 50 };
            let i = packet.time * per_second / SEC;
            assert_eq!(*packet.data, [i as u8]);
        }
    }

    #[test]
    fn length_can_change_while_running() {
        let mut ring = ring(5, u64::MAX);
        for i in 0..80 {
            ring.push(&video(i)).unwrap();
        }
        assert_eq!(ring.span(), Some((3 * SEC, 8 * SEC)));
        // Shorter: trimmed at once, still on a keyframe.
        ring.set_length(Duration::from_secs(2));
        assert_eq!(ring.span(), Some((6 * SEC, 8 * SEC)));
        // Longer: nothing is lost, it just keeps more from here on.
        ring.set_length(Duration::from_secs(10));
        for i in 80..200 {
            ring.push(&video(i)).unwrap();
        }
        assert_eq!(ring.span(), Some((10 * SEC, 20 * SEC)));
    }

    #[test]
    fn size_limit_wins_over_length() {
        // Each packet is one byte: 10 a second of video. Room for about four seconds.
        let mut ring = ring(60, 45);
        for i in 0..300 {
            ring.push(&video(i)).unwrap();
            assert!(ring.bytes <= 45 + 10, "{} bytes held", ring.bytes);
            assert!(ring.video.front().unwrap().keyframe);
        }
        assert!(ring.limited);
        let (start, end) = ring.span().unwrap();
        assert!(end - start <= 5 * SEC);
        assert_eq!(ring.bytes, ring.video.len() as u64);

        // With a length the limit can hold, it stops being the constraint.
        ring.set_length(Duration::from_secs(2));
        for i in 300..340 {
            ring.push(&video(i)).unwrap();
        }
        assert!(!ring.limited);
    }

    #[test]
    fn byte_count_follows_audio_too() {
        let mut ring = ring(2, u64::MAX);
        for i in 0..500 {
            ring.push(&audio(i)).unwrap();
        }
        for i in 0..100 {
            ring.push(&video(i)).unwrap();
        }
        let held: usize = ring.audio[0].len() + ring.video.len();
        assert_eq!(ring.bytes, held as u64);
    }

    #[test]
    fn two_clips_that_overlap_join_into_one_stretch() {
        let mut r = ring(2, u64::MAX);
        r.formats = Some(formats());
        // Two seconds are kept, and the second clip is cut one second after the first.
        for i in 0..40 {
            r.push(&video(i)).unwrap();
            r.push(&audio(i * 5)).unwrap();
        }
        let first = r.snapshot().unwrap();
        for i in 40..50 {
            r.push(&video(i)).unwrap();
            r.push(&audio(i * 5)).unwrap();
        }
        let second = r.snapshot().unwrap();
        assert!(second.base > first.base && second.base < first.end);

        let (base, end, count) = (first.base, second.end, first.packets.len());
        let joined = first.followed_by(second);
        assert_eq!((joined.base, joined.end), (base, end));
        assert!(joined.packets.len() > count);
        // Every frame once, in order, with nothing missing in between.
        let frames: Vec<i64> = joined
            .packets
            .iter()
            .filter(|p| p.track == Track::Video)
            .map(|p| p.time)
            .collect();
        assert!(
            frames
                .windows(2)
                .all(|pair| pair[1] - pair[0] == frames[1] - frames[0])
        );
        assert!(
            joined
                .packets
                .windows(2)
                .all(|pair| pair[0].time <= pair[1].time)
        );
    }

    #[test]
    fn tail_starts_at_the_latest_keyframe() {
        let mut ring = ring(3, u64::MAX);
        ring.formats = Some(formats());
        for i in 0..100 {
            ring.push(&audio(i)).unwrap();
        }
        for i in 0..17 {
            ring.push(&video(i)).unwrap();
        }
        let clip = ring.tail().unwrap();
        assert_eq!(clip.base, SEC);
        assert_eq!(clip.packets[0].track, Track::Video);
        assert!(clip.packets[0].keyframe);
        assert!(clip.packets.iter().all(|p| p.time >= SEC));
    }

    #[test]
    fn zero_length_ring_keeps_the_current_gop() {
        let mut ring = ring(0, u64::MAX);
        for i in 0..35 {
            ring.push(&video(i)).unwrap();
        }
        assert_eq!(ring.video.front().unwrap().time, 3 * SEC);
        assert_eq!(ring.video.len(), 5);
    }

    #[test]
    fn segments_leave_the_disk_once_nothing_holds_them() {
        let dir = std::env::temp_dir().join("crystoleum-ring-segment-test");
        let files = || fs::read_dir(&dir).unwrap().count();
        let mut ring = Ring::new(&dir, Duration::from_secs(1), u64::MAX).unwrap();
        ring.formats = Some(formats());

        // 12 MB a second for 20 seconds, of which the ring keeps one to two.
        let frame: Arc<[u8]> = vec![7; 1_200_000].into();
        for i in 0..200 {
            let packet = Packet {
                data: frame.clone(),
                ..video(i)
            };
            ring.push(&packet).unwrap();
        }
        assert!(ring.bytes <= 24_000_000);
        assert!(files() <= 2, "{} segments on disk", files());

        // A clip being saved keeps its segments after the ring has moved on.
        let clip = ring.snapshot().unwrap();
        drop(ring);
        assert!(files() >= 1);
        assert_eq!(clip.packets[0].load().unwrap().data.len(), 1_200_000);
        drop(clip);
        assert_eq!(files(), 0);
    }
}
