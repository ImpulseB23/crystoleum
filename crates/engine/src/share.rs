//! Makes a copy of a clip: cut to a part of it, re-encoded at one of a few compression levels,
//! or both.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode, IMFAttributes,
    IMFMediaType, IMFSample, IMFSinkWriter, IMFSourceReader, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_MPEG4_SAMPLE_DESCRIPTION, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_TRANSCODE_CONTAINERTYPE, MFAudioFormat_AAC,
    MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFTranscodeContainerType_MPEG4, MFVideoFormat_NV12, MFVideoFormat_P010,
    MFVideoInterlace_Progressive, eAVEncCommonRateControlMode_CBR,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{Error, GUID, HSTRING, Result};

use crate::faststart;
use crate::mixdown::{TrackMix, mix_audio};
use crate::voice::Processing;

use crate::Runtime;
use crate::d3d::Gpu;
use crate::encoder::{Codec, pack};

const ANY_STREAM: u32 = 0xFFFF_FFFE;
const ALL_STREAMS: u32 = 0xFFFF_FFFE;
pub(crate) const AUDIO_BPS: u32 = 128_000;
const HEIGHTS: [u32; 4] = [1080, 720, 480, 360];

/// How hard to compress the shared copy, from untouched to as small as still watchable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    /// The clip as recorded. Nothing is re-encoded unless it's being cut.
    Original,
    High,
    Balanced,
    Small,
    Smallest,
}

impl Compression {
    /// Tallest picture, highest frame rate and bits per pixel per frame this level allows.
    fn limits(self) -> (u32, u32, f64) {
        match self {
            Self::Original => (u32::MAX, u32::MAX, f64::MAX),
            Self::High => (u32::MAX, 60, 0.090),
            Self::Balanced => (1080, 60, 0.065),
            Self::Small => (720, 30, 0.060),
            Self::Smallest => (480, 30, 0.055),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShareOptions {
    pub compression: Compression,
    /// The parts of the clip to keep, one after another, each between two times. All of it
    /// when empty.
    pub keep: Vec<(Duration, Duration)>,
    /// The codec to encode the copy with, or `None` for the one the clip was recorded in.
    pub codec: Option<Codec>,
    pub tracks: Tracks,
}

/// Which of a clip's sound tracks a copy gets.
#[derive(Clone, Debug, PartialEq)]
pub enum Tracks {
    All,
    /// One, with all of them mixed together, for players that only play the first.
    Mixed,
    /// Only the first: it already is the mix of the others.
    First,
    /// One, mixed from the tracks in order, each at its level, 1 as recorded and 0 left out,
    /// with what's done to it as a microphone.
    Levels(Vec<(f32, Processing)>),
}

/// What the shared copy will be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharePlan {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Where in the clip the copy starts, in seconds.
    pub start: f64,
    pub seconds: f64,
    pub video_bps: u32,
    pub audio_bps: u32,
    /// Size the copy is expected to come out at. Calm footage ends up smaller.
    pub bytes: u64,
    /// Nothing needs re-encoding, so the file is copied as it is.
    pub copy: bool,
    /// The copy keeps the clip's ten bits per colour channel.
    pub ten_bit: bool,
}

struct Source {
    codec: Option<Codec>,
    width: u32,
    height: u32,
    fps: u32,
    seconds: f64,
    bytes: u64,
    tracks: usize,
    ten_bit: bool,
}

/// Works out what `share` would produce, without encoding anything.
pub fn plan_share(src: &Path, opts: &ShareOptions) -> Result<SharePlan> {
    let _runtime = Runtime::start()?;
    let source = probe(&open(src, None)?.0, src)?;
    plan(&source, opts)
}

/// Writes a copy of `src` to `dst`, compressed and cut as `opts` says. `progress` is called with
/// a fraction from 0 to 1. Returns the plan used and the size of the file written.
pub fn share(
    src: &Path,
    dst: &Path,
    opts: &ShareOptions,
    mut progress: impl FnMut(f64),
) -> Result<(SharePlan, u64)> {
    let _runtime = Runtime::start()?;
    let source = probe(&open(src, None)?.0, src)?;
    let plan = plan(&source, opts)?;
    let parts = kept(&source, opts);
    let stretches = |tracks| -> Vec<Stretch> {
        parts
            .iter()
            .map(|&(start, seconds)| Stretch {
                src,
                start,
                seconds,
                tracks,
            })
            .collect()
    };
    if opts.tracks != Tracks::All && source.tracks > 1 {
        let scratch = Scratch(vec![
            dst.with_extension("picture.tmp"),
            dst.with_extension("sound.tmp"),
        ]);
        let (picture, sound) = (&scratch.0[0], &scratch.0[1]);
        let video = if plan.copy {
            src
        } else {
            transcode(&stretches(0), picture, &plan, &mut progress)?;
            picture.as_path()
        };
        let part = |gain, voice| TrackMix {
            gain,
            heard: Vec::new(),
            voice,
        };
        let whole = |gain| part(gain, Processing::default());
        let all: Vec<TrackMix> = match &opts.tracks {
            Tracks::Levels(levels) => levels
                .iter()
                .map(|&(gain, voice)| part(gain, voice))
                .collect(),
            Tracks::First => vec![whole(1.0)],
            Tracks::All | Tracks::Mixed => vec![whole(1.0); source.tracks],
        };
        let windows: Vec<_> = parts
            .iter()
            .map(|&(start, seconds)| {
                (
                    Duration::from_secs_f64(start),
                    Duration::from_secs_f64(start + seconds),
                )
            })
            .collect();
        mix_audio(src, &all, &windows, sound)?;
        crate::remux::replace_audio(video, sound, dst)?;
        index_first(dst)?;
    } else if plan.copy {
        let copied = faststart::copy(src, dst).and_then(|moved| match moved {
            true => Ok(()),
            false => std::fs::copy(src, dst).map(drop),
        });
        copied.map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    } else {
        transcode(&stretches(source.tracks), dst, &plan, &mut progress)?;
        index_first(dst)?;
    }
    progress(1.0);
    let bytes = std::fs::metadata(dst)
        .map_err(|e| Error::new(E_FAIL, e.to_string()))?
        .len();
    Ok((plan, bytes))
}

/// The parts of the source a copy keeps: where each starts and how long it is, in seconds.
fn kept(source: &Source, opts: &ShareOptions) -> Vec<(f64, f64)> {
    let parts: Vec<(f64, f64)> = if opts.keep.is_empty() {
        vec![(0.0, source.seconds)]
    } else {
        opts.keep
            .iter()
            .map(|(start, end)| {
                let start = start.as_secs_f64();
                (start, end.as_secs_f64().min(source.seconds) - start)
            })
            .collect()
    };
    parts
        .into_iter()
        .filter(|(_, seconds)| *seconds > 0.0)
        .collect()
}

fn plan(source: &Source, opts: &ShareOptions) -> Result<SharePlan> {
    let parts = kept(source, opts);
    let Some(&(start, _)) = parts.first() else {
        return Err(Error::new(E_FAIL, "the clip is empty"));
    };
    let seconds: f64 = parts.iter().map(|(_, seconds)| seconds).sum();
    let trimmed = seconds < source.seconds - 0.05;
    let (max_height, max_fps, bits_per_pixel) = opts.compression.limits();

    // Step down to the level's picture size and frame rate; never up.
    let height = std::iter::once(source.height)
        .chain(HEIGHTS)
        .find(|h| *h <= max_height.min(source.height))
        .unwrap_or(source.height);
    let fps = if source.fps > max_fps {
        max_fps
    } else {
        source.fps
    };
    let width = ((source.width as u64 * height as u64 / source.height as u64) as u32 + 1) & !1;
    let height = height & !1;

    let codec = opts.codec.or(source.codec).unwrap_or(Codec::H264);
    let same_codec = source.codec == Some(codec);
    let audio_bps = if source.tracks > 0 { AUDIO_BPS } else { 0 };
    let kept = if opts.tracks == Tracks::All {
        source.tracks
    } else {
        source.tracks.min(1)
    };
    let original_bps = (source.bytes as f64 * 8.0 / source.seconds
        - audio_bps as f64 * source.tracks as f64)
        .max(100_000.0);
    // A more efficient codec is given less to spend for the same picture, and a less efficient
    // one more. Never beyond what the original spent, scaled the same way: that would only make
    // the file bigger without showing anything the original doesn't have.
    let recorded = source.codec.unwrap_or(Codec::H264).bitrate_factor();
    let efficiency = codec.bitrate_factor();
    let ceiling = original_bps * efficiency / recorded;
    let wanted = bits_per_pixel * width as f64 * height as f64 * fps as f64 * efficiency;
    let video_bps = wanted.min(ceiling);
    let unchanged = (width, height, fps) == (source.width & !1, source.height & !1, source.fps);
    let copy = !trimmed && unchanged && same_codec && wanted >= original_bps;

    Ok(SharePlan {
        codec,
        width,
        height,
        fps,
        start,
        seconds,
        video_bps: video_bps as u32,
        audio_bps,
        bytes: if copy {
            source.bytes
        } else {
            ((video_bps + audio_bps as f64 * kept as f64) * seconds / 8.0) as u64
        },
        copy,
        ten_bit: source.ten_bit && codec.has_ten_bit(),
    })
}

/// Opens `path` for reading. With a GPU, decoding and scaling happen there.
pub(crate) fn open(path: &Path, gpu: Option<&Gpu>) -> Result<(IMFSourceReader, IMFAttributes)> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 3)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        if let Some(gpu) = gpu {
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &gpu.manager)?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            // Lets the reader resize and convert to the format asked for.
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        }
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)?;
        Ok((reader, attrs))
    }
}

/// Index of the video stream.
fn video_stream(reader: &IMFSourceReader) -> Result<u32> {
    (0..)
        .map_while(|index| unsafe { reader.GetNativeMediaType(index, 0).ok().map(|t| (index, t)) })
        .find(|(_, native)| unsafe { native.GetGUID(&MF_MT_MAJOR_TYPE) } == Ok(MFMediaType_Video))
        .map(|(index, _)| index)
        .ok_or_else(|| Error::new(E_FAIL, "the file has no video"))
}

/// Files written on the way to the one asked for, removed however that goes.
struct Scratch(Vec<std::path::PathBuf>);

impl Drop for Scratch {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn probe(reader: &IMFSourceReader, path: &Path) -> Result<Source> {
    let video = video_stream(reader)?;
    unsafe {
        let native = reader.GetNativeMediaType(video, 0)?;
        let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let rate = native.GetUINT64(&MF_MT_FRAME_RATE)?;
        let (numerator, denominator) = ((rate >> 32) as f64, (rate & 0xFFFF_FFFF).max(1) as f64);
        let duration = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        let ticks = u64::try_from(&duration)?;
        Ok(Source {
            codec: native
                .GetGUID(&MF_MT_SUBTYPE)
                .ok()
                .and_then(Codec::from_subtype),
            width: (size >> 32) as u32,
            height: size as u32,
            fps: (numerator / denominator).round().max(1.0) as u32,
            seconds: ticks as f64 / 1e7,
            bytes: std::fs::metadata(path)
                .map_err(|e| Error::new(E_FAIL, e.to_string()))?
                .len(),
            tracks: audio_streams(reader).len(),
            ten_bit: ten_bit(&native),
        })
    }
}

/// Whether the stream has ten bits per colour channel. HEVC says so in its profile; AV1 files
/// carry no profile attribute, only the `av1C` box of their sample description.
fn ten_bit(native: &IMFMediaType) -> bool {
    unsafe {
        match native
            .GetGUID(&MF_MT_SUBTYPE)
            .ok()
            .and_then(Codec::from_subtype)
        {
            Some(Codec::Hevc) => {
                native.GetUINT32(&MF_MT_MPEG2_PROFILE) == Ok(Codec::Hevc.profile(true, false))
            }
            Some(Codec::Av1) => {
                let Ok(len) = native.GetBlobSize(&MF_MT_MPEG4_SAMPLE_DESCRIPTION) else {
                    return false;
                };
                let mut description = vec![0; len as usize];
                native
                    .GetBlob(&MF_MT_MPEG4_SAMPLE_DESCRIPTION, &mut description, None)
                    .is_ok()
                    && av1_high_bitdepth(&description)
            }
            _ => false,
        }
    }
}

/// The `high_bitdepth` flag of the `av1C` box inside an MP4 sample description: the box's third
/// byte, second bit from the top.
fn av1_high_bitdepth(description: &[u8]) -> bool {
    description
        .windows(4)
        .position(|name| name == b"av1C")
        .and_then(|at| description.get(at + 6))
        .is_some_and(|flags| flags & 0x40 != 0)
}

/// A stretch of a file to transcode: where it starts and how long it is, in seconds, and how
/// many of its sound tracks to take.
struct Stretch<'a> {
    src: &'a Path,
    start: f64,
    seconds: f64,
    tracks: usize,
}

/// The file being written: its video stream, and its sound streams with the format sound is
/// decoded to for each.
struct Output {
    writer: IMFSinkWriter,
    video: u32,
    audio: Vec<(u32, IMFMediaType)>,
}

/// Writes the stretches one after another into `dst`, all in the format `plan` gives.
fn transcode(
    stretches: &[Stretch],
    dst: &Path,
    plan: &SharePlan,
    mut progress: impl FnMut(f64),
) -> Result<()> {
    let gpu = Gpu::new()?;
    let total: f64 = stretches.iter().map(|s| s.seconds).sum();
    let frame = 10_000_000 / plan.fps as i64;
    // The output has one frame per tick; this is the first tick not written yet.
    let mut next_tick = 0;
    // Where in the output the stretch being read begins, in 100 ns units.
    let mut offset = 0i64;
    // The writer and its streams, and the sound format every stretch is decoded to: all taken
    // from the first stretch.
    let mut output: Option<Output> = None;

    unsafe {
        for stretch in stretches {
            let (reader, _) = open(stretch.src, Some(&gpu))?;
            let video = video_stream(&reader)?;
            let mut tracks = audio_streams(&reader);
            tracks.truncate(stretch.tracks);
            reader.SetStreamSelection(ALL_STREAMS, false)?;
            reader.SetStreamSelection(video, true)?;

            // Decoded, scaled video straight from the reader.
            let decoded = MFCreateMediaType()?;
            decoded.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            let pixels = if plan.ten_bit {
                MFVideoFormat_P010
            } else {
                MFVideoFormat_NV12
            };
            decoded.SetGUID(&MF_MT_SUBTYPE, &pixels)?;
            decoded.SetUINT64(&MF_MT_FRAME_SIZE, pack(plan.width, plan.height))?;
            reader.SetCurrentMediaType(video, None, &decoded)?;

            if output.is_none() {
                let video_in = reader.GetCurrentMediaType(video)?;
                video_in.SetUINT64(&MF_MT_FRAME_RATE, pack(plan.fps, 1))?;
                let mut audio_in = Vec::new();
                for &index in &tracks {
                    let pcm = MFCreateMediaType()?;
                    pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                    reader.SetCurrentMediaType(index, None, &pcm)?;
                    audio_in.push(reader.GetCurrentMediaType(index)?);
                }

                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 4)?;
                let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &gpu.manager)?;
                let writer =
                    MFCreateSinkWriterFromURL(&HSTRING::from(dst.as_os_str()), None, &attrs)?;
                let video_out = add_video(&writer, plan, &video_in)?;
                let mut audio_out = Vec::new();
                for input in audio_in {
                    audio_out.push((add_audio(&writer, plan.audio_bps, &input)?, input));
                }
                writer.BeginWriting()?;
                output = Some(Output {
                    writer,
                    video: video_out,
                    audio: audio_out,
                });
            }
            let Output {
                writer,
                video: video_out,
                audio: audio_out,
            } = output.as_ref().expect("the output was just created");
            // Tracks the first stretch didn't have are left out of the ones after it.
            tracks.truncate(audio_out.len());
            for (&index, (_, format)) in tracks.iter().zip(audio_out) {
                reader.SetStreamSelection(index, true)?;
                reader.SetCurrentMediaType(index, None, format)?;
            }

            let start = (stretch.start * 1e7) as i64;
            if start > 0 {
                // Lands on the keyframe before `start`; frames up to it are decoded and dropped.
                reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start))?;
            }
            let length = (stretch.seconds * 1e7) as i64;
            loop {
                let (mut stream, mut flags, mut time, mut sample) = (0, 0, 0, None);
                reader.ReadSample(
                    ANY_STREAM,
                    0,
                    Some(&mut stream),
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    // One stream ending isn't the end of the file while the other is selected.
                    reader.SetStreamSelection(stream, false)?;
                    let video_done = !reader.GetStreamSelection(video)?.as_bool();
                    let audio_done = tracks
                        .iter()
                        .all(|&a| !reader.GetStreamSelection(a).is_ok_and(|s| s.as_bool()));
                    if video_done && audio_done {
                        break;
                    }
                    continue;
                }
                let Some(sample): Option<IMFSample> = sample else {
                    continue;
                };
                let time = time - start;
                if time < 0 {
                    continue;
                }
                if time >= length {
                    // Video past the end of the cut means everything wanted has been read.
                    if stream == video {
                        break;
                    }
                    continue;
                }
                let time = offset + time;
                if stream == video {
                    // Each frame goes to the tick nearest to it, and a tick only takes one: that
                    // halves the frame rate where asked and keeps the timestamps evenly spaced
                    // either way, across the joins too.
                    let tick = (time + frame / 2) / frame;
                    if tick < next_tick {
                        continue;
                    }
                    next_tick = tick + 1;
                    sample.SetSampleTime(tick * frame)?;
                    sample.SetSampleDuration(frame)?;
                    writer.WriteSample(*video_out, &sample)?;
                    progress((time as f64 / (total * 1e7)).min(1.0));
                } else if let Some(nth) = tracks.iter().position(|&a| a == stream) {
                    let (out, _) = &audio_out[nth];
                    // Written as a sample of its own, with nothing but the sound and where it
                    // goes: the reader's sample also carries the place it had in its file, which
                    // the encoder would follow across a join.
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let mut data = std::ptr::null_mut();
                    let mut len = 0;
                    buffer.Lock(&mut data, None, Some(&mut len))?;
                    let copy = crate::mux::memory_sample(
                        std::slice::from_raw_parts(data, len as usize),
                        time,
                        sample.GetSampleDuration()?,
                    );
                    buffer.Unlock()?;
                    writer.WriteSample(*out, &copy?)?;
                }
            }
            offset += length;
        }
        let output = output.ok_or_else(|| Error::new(E_FAIL, "nothing to write"))?;
        output.writer.Finalize()
    }
}

fn index_first(path: &Path) -> Result<()> {
    faststart::apply(path).map_err(|e| Error::new(E_FAIL, e.to_string()))
}

/// A stretch of a video file: all of it, or the part between two times.
#[derive(Clone, Debug)]
pub struct Part {
    pub src: std::path::PathBuf,
    pub range: Option<(Duration, Duration)>,
}

/// Writes the parts one after another into `dst` as one video, in the first part's format
/// (size, frame rate, codec). Joining two parts of one file is how a piece is cut out of its
/// middle. With `first_track`, only the first sound track of each part goes in, for parts whose
/// other tracks don't hold the same things. Returns the size of the file written.
pub fn join(
    parts: &[Part],
    first_track: bool,
    dst: &Path,
    mut progress: impl FnMut(f64),
) -> Result<u64> {
    let _runtime = Runtime::start()?;
    let mut format = None;
    let mut sources = Vec::new();
    for part in parts {
        let source = probe(&open(&part.src, None)?.0, &part.src)?;
        let options = ShareOptions {
            compression: Compression::Original,
            keep: part.range.into_iter().collect(),
            codec: None,
            tracks: Tracks::All,
        };
        let planned = plan(&source, &options)?;
        let tracks = if first_track {
            source.tracks.min(1)
        } else {
            source.tracks
        };
        sources.push((planned.start, planned.seconds, tracks));
        format.get_or_insert(planned);
    }
    let format = format.ok_or_else(|| Error::new(E_FAIL, "nothing to join"))?;
    let stretches: Vec<Stretch> = parts
        .iter()
        .zip(&sources)
        .map(|(part, &(start, seconds, tracks))| Stretch {
            src: &part.src,
            start,
            seconds,
            tracks,
        })
        .collect();
    transcode(&stretches, dst, &format, &mut progress)?;
    index_first(dst)?;
    progress(1.0);
    std::fs::metadata(dst)
        .map(|file| file.len())
        .map_err(|e| Error::new(E_FAIL, e.to_string()))
}

/// Indexes of a file's sound tracks, in the order they have in the file.
pub(crate) fn audio_streams(reader: &IMFSourceReader) -> Vec<u32> {
    let mut found: Vec<u32> = (0..)
        .map_while(|index| unsafe { reader.GetNativeMediaType(index, 0).ok().map(|t| (index, t)) })
        .filter(|(_, native)| unsafe { native.GetGUID(&MF_MT_MAJOR_TYPE) } == Ok(MFMediaType_Audio))
        .map(|(index, _)| index)
        .collect();
    if reader_lists_tracks_backwards() {
        found.reverse();
    }
    found
}

/// Whether the source reader numbers a file's sound tracks last to first. Windows doesn't say
/// which way round it lists them, or give a track's id, so it's found out once by writing a
/// file with two tracks that can be told apart and reading it back.
fn reader_lists_tracks_backwards() -> bool {
    static BACKWARDS: OnceLock<bool> = OnceLock::new();
    // Measured on Windows 11: backwards. That's the guess if the trial can't be run.
    *BACKWARDS.get_or_init(|| first_track_reads_last().unwrap_or(true))
}

fn first_track_reads_last() -> Result<bool> {
    const RATES: [u32; 2] = [44_100, 48_000];
    let path = std::env::temp_dir().join(format!("crystoleum-tracks-{}.mp4", std::process::id()));
    let result = (|| unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)?;
        let mut streams = Vec::new();
        for rate in RATES {
            let pcm = MFCreateMediaType()?;
            pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            pcm.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4)?;
            streams.push((add_audio(&writer, AUDIO_BPS, &pcm)?, rate));
        }
        writer.BeginWriting()?;
        for (stream, rate) in streams {
            // Half a second of silence.
            let silence = vec![0u8; rate as usize * 2];
            writer.WriteSample(stream, &crate::mux::memory_sample(&silence, 0, 5_000_000)?)?;
        }
        writer.Finalize()?;

        let (reader, _) = open(&path, None)?;
        let first = (0..)
            .map_while(|index| reader.GetNativeMediaType(index, 0).ok())
            .find(|native| native.GetGUID(&MF_MT_MAJOR_TYPE) == Ok(MFMediaType_Audio))
            .ok_or_else(|| Error::new(E_FAIL, "the trial file has no sound"))?;
        Ok(first.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? != RATES[0])
    })();
    let _ = std::fs::remove_file(&path);
    result
}

/// Writes the sound of the parts one after another into `dst` as a sound-only file, track by
/// track, in the format and with as many tracks as the first part that has sound. A part takes
/// up its whole length whether or not it has sound for all of it, so the result lines up with
/// a video joined from the same parts. `first_track` is as for `join`.
pub fn join_audio(parts: &[Part], first_track: bool, dst: &Path) -> Result<()> {
    let _runtime = Runtime::start()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        // Tracks are written one after the other, not side by side.
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(dst.as_os_str()), None, &attrs)?;

        // The stream each track is written to and the format it's decoded to.
        let mut outputs: Vec<(u32, IMFMediaType)> = Vec::new();
        for part in parts {
            let (reader, _) = open(&part.src, None)?;
            let most = if first_track { 1 } else { usize::MAX };
            for index in audio_streams(&reader).into_iter().take(most) {
                let pcm = MFCreateMediaType()?;
                pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                reader.SetCurrentMediaType(index, None, &pcm)?;
                let format = reader.GetCurrentMediaType(index)?;
                outputs.push((add_audio(&writer, AUDIO_BPS, &format)?, format));
            }
            if !outputs.is_empty() {
                break;
            }
        }
        if outputs.is_empty() {
            return Err(Error::new(E_FAIL, "none of the parts has sound"));
        }
        writer.BeginWriting()?;

        for (track, (out, format)) in outputs.iter().enumerate() {
            let mut offset = 0i64;
            for part in parts {
                let (reader, _) = open(&part.src, None)?;
                let whole = reader.GetPresentationAttribute(
                    MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                    &MF_PD_DURATION,
                )?;
                let whole = u64::try_from(&whole)? as i64;
                let (start, end) = part.range.map_or((0, whole), |(start, end)| {
                    let ticks = |time: Duration| (time.as_nanos() / 100) as i64;
                    (ticks(start), ticks(end).min(whole))
                });
                let length = (end - start).max(0);

                if let Some(index) = audio_streams(&reader).get(track).copied() {
                    reader.SetStreamSelection(ALL_STREAMS, false)?;
                    reader.SetStreamSelection(index, true)?;
                    reader.SetCurrentMediaType(index, None, format)?;
                    if start > 0 {
                        reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start))?;
                    }
                    loop {
                        let (mut flags, mut time, mut sample) = (0, 0, None);
                        reader.ReadSample(
                            index,
                            0,
                            None,
                            Some(&mut flags),
                            Some(&mut time),
                            Some(&mut sample),
                        )?;
                        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                            break;
                        }
                        let Some(sample): Option<IMFSample> = sample else {
                            continue;
                        };
                        let time = time - start;
                        if time < 0 {
                            continue;
                        }
                        if time >= length {
                            break;
                        }
                        let buffer = sample.ConvertToContiguousBuffer()?;
                        let mut data = std::ptr::null_mut();
                        let mut len = 0;
                        buffer.Lock(&mut data, None, Some(&mut len))?;
                        let copy = crate::mux::memory_sample(
                            std::slice::from_raw_parts(data, len as usize),
                            offset + time,
                            sample.GetSampleDuration()?,
                        );
                        buffer.Unlock()?;
                        writer.WriteSample(*out, &copy?)?;
                    }
                }
                offset += length;
            }
        }
        writer.Finalize()
    }
}

unsafe fn add_video(writer: &IMFSinkWriter, plan: &SharePlan, input: &IMFMediaType) -> Result<u32> {
    unsafe {
        let output = MFCreateMediaType()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &plan.codec.subtype())?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, plan.video_bps)?;
        output.SetUINT32(
            &MF_MT_MPEG2_PROFILE,
            plan.codec.profile(plan.ten_bit, false),
        )?;
        output.SetUINT64(&MF_MT_FRAME_SIZE, pack(plan.width, plan.height))?;
        output.SetUINT64(&MF_MT_FRAME_RATE, pack(plan.fps, 1))?;
        output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        let stream = writer.AddStream(&output)?;

        // A fixed bitrate is what makes the file size predictable.
        let mut encoding = None;
        MFCreateAttributes(&mut encoding, 2)?;
        let encoding = encoding.expect("MFCreateAttributes succeeded without attributes");
        encoding.SetUINT32(
            &CODECAPI_AVEncCommonRateControlMode,
            eAVEncCommonRateControlMode_CBR.0 as u32,
        )?;
        encoding.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, plan.video_bps)?;
        writer.SetInputMediaType(stream, input, &encoding)?;
        Ok(stream)
    }
}

pub(crate) unsafe fn add_audio(
    writer: &IMFSinkWriter,
    bps: u32,
    input: &IMFMediaType,
) -> Result<u32> {
    unsafe {
        let output = MFCreateMediaType()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        output.SetUINT32(
            &MF_MT_AUDIO_SAMPLES_PER_SECOND,
            input.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
        )?;
        output.SetUINT32(
            &MF_MT_AUDIO_NUM_CHANNELS,
            input.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
        )?;
        output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bps / 8)?;
        output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        let stream = writer.AddStream(&output)?;
        writer.SetInputMediaType(stream, input, None)?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    /// A minute of 1440p60 at about 30 Mbps.
    fn source() -> Source {
        Source {
            codec: Some(Codec::H264),
            width: 2560,
            height: 1440,
            fps: 60,
            seconds: 60.0,
            bytes: 225 * MB,
            tracks: 1,
            ten_bit: false,
        }
    }

    fn at(compression: Compression, last: Option<u64>) -> SharePlan {
        let keep = last
            .map(|n| (Duration::from_secs(60 - n), Duration::from_secs(60)))
            .into_iter()
            .collect();
        let opts = ShareOptions {
            compression,
            keep,
            codec: Some(Codec::H264),
            tracks: Tracks::Mixed,
        };
        plan(&source(), &opts).unwrap()
    }

    #[test]
    fn original_is_a_plain_copy() {
        let p = at(Compression::Original, None);
        assert!(p.copy);
        assert_eq!(p.bytes, 225 * MB);
    }

    #[test]
    fn cutting_the_original_re_encodes_at_its_own_bitrate() {
        let p = at(Compression::Original, Some(15));
        assert!(!p.copy);
        assert_eq!(
            (p.height, p.fps, p.start, p.seconds),
            (1440, 60, 45.0, 15.0)
        );
        assert!((p.bytes as f64 - 225.0 * MB as f64 / 4.0).abs() < MB as f64);
    }

    #[test]
    fn each_level_is_smaller_than_the_one_before() {
        let levels = [
            Compression::Original,
            Compression::High,
            Compression::Balanced,
            Compression::Small,
            Compression::Smallest,
        ];
        let sizes: Vec<u64> = levels.iter().map(|l| at(*l, None).bytes).collect();
        assert!(sizes.windows(2).all(|w| w[1] < w[0]), "{sizes:?}");
    }

    #[test]
    fn levels_step_the_picture_down() {
        let spec = |c| {
            let p = at(c, None);
            (p.height, p.fps)
        };
        assert_eq!(spec(Compression::High), (1440, 60));
        assert_eq!(spec(Compression::Balanced), (1080, 60));
        assert_eq!(spec(Compression::Small), (720, 30));
        assert_eq!(spec(Compression::Smallest), (480, 30));
    }

    #[test]
    fn never_scales_up_or_spends_more_than_the_original() {
        let small = Source {
            codec: Some(Codec::H264),
            width: 1280,
            height: 720,
            fps: 30,
            seconds: 10.0,
            bytes: MB,
            tracks: 0,
            ten_bit: false,
        };
        let opts = ShareOptions {
            compression: Compression::High,
            keep: Vec::new(),
            codec: None,
            tracks: Tracks::Mixed,
        };
        let p = plan(&small, &opts).unwrap();
        assert_eq!((p.width, p.height, p.fps), (1280, 720, 30));
        // Already below what High would spend, so it's left alone.
        assert!(p.copy);
    }

    #[test]
    fn sharing_a_newer_codec_converts_it_and_a_trim_keeps_it() {
        let av1 = Source {
            codec: Some(Codec::Av1),
            ..source()
        };
        let options = |codec| ShareOptions {
            compression: Compression::Original,
            keep: Vec::new(),
            codec,
            tracks: Tracks::Mixed,
        };

        let shared = plan(&av1, &options(Some(Codec::H264))).unwrap();
        assert_eq!(shared.codec, Codec::H264);
        assert!(!shared.copy);
        assert!(shared.bytes > av1.bytes);

        // The other way round, the same level comes out smaller in AV1.
        let level = |codec| ShareOptions {
            compression: Compression::Balanced,
            keep: Vec::new(),
            codec: Some(codec),
            tracks: Tracks::Mixed,
        };
        let as_h264 = plan(&source(), &level(Codec::H264)).unwrap();
        let as_av1 = plan(&source(), &level(Codec::Av1)).unwrap();
        assert_eq!(as_av1.codec, Codec::Av1);
        assert!(as_av1.bytes < as_h264.bytes);

        // As Windows reports an AV1 clip: the flag is in the third byte after the box's name.
        assert!(av1_high_bitdepth(&[
            0, 0, 0, 0x14, b'a', b'v', b'1', b'C', 0x81, 0x0d, 0x4c, 0
        ]));
        assert!(!av1_high_bitdepth(&[
            0, 0, 0, 0x14, b'a', b'v', b'1', b'C', 0x81, 0x0d, 0x0c, 0
        ]));
        assert!(!av1_high_bitdepth(b"avc1"));

        // Ten bits survive a copy in a codec that has them, and not one in H.264.
        let deep = Source {
            codec: Some(Codec::Av1),
            ten_bit: true,
            ..source()
        };
        assert!(plan(&deep, &level(Codec::Av1)).unwrap().ten_bit);
        assert!(!plan(&deep, &level(Codec::H264)).unwrap().ten_bit);

        let kept = plan(&av1, &options(None)).unwrap();
        assert_eq!(kept.codec, Codec::Av1);
        assert!(kept.copy);
    }
}
