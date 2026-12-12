//! A file's sound tracks mixed down to one, each at its own level.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFSourceReader, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_PD_DURATION, MF_SINK_WRITER_DISABLE_THROTTLING, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_TRANSCODE_CONTAINERTYPE, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateSinkWriterFromURL, MFMediaType_Audio,
    MFTranscodeContainerType_MPEG4,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{Error, GUID, HSTRING, Result};

use crate::Runtime;
use crate::share::{AUDIO_BPS, add_audio, audio_streams, open};
use crate::voice::{Chain, Processing};

const ALL_STREAMS: u32 = 0xFFFF_FFFE;
/// Frames mixed and handed to the encoder at a time.
const BLOCK: usize = 4096;
/// How long a track takes to come in or go out at the ends of its part, so a cut doesn't click.
const RAMP: Duration = Duration::from_millis(5);

/// How one track goes into the mix.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackMix {
    /// 1.0 leaves the track as recorded, 0.0 leaves it out.
    pub gain: f32,
    /// The parts of the track that are heard, from the start of the file. None means all of it.
    pub heard: Vec<(Duration, Duration)>,
    /// For a track that's a microphone as it came in: what's done to it, the way the recorder
    /// does it for the mix.
    pub voice: Processing,
}

/// How many sound tracks `src` has.
pub fn audio_tracks(src: &Path) -> Result<usize> {
    let _runtime = Runtime::start()?;
    let (reader, _) = open(src, None)?;
    Ok(audio_streams(&reader).len())
}

/// One track being decoded, with what's read but not yet mixed.
struct Input {
    reader: IMFSourceReader,
    index: u32,
    gain: f32,
    /// The stretches of frames in which the track is heard.
    heard: Vec<(i64, i64)>,
    queue: VecDeque<i16>,
    done: bool,
    voice: Option<Chain>,
}

impl Input {
    /// Decodes until the queue reaches `until`, counted in frames from the start of the file.
    /// `front` is the frame the queue starts at. Gaps in the track are filled with silence, so
    /// every track keeps its place in time.
    unsafe fn fill(&mut self, front: i64, until: i64, rate: i64, channels: usize) -> Result<()> {
        unsafe {
            while !self.done && front + ((self.queue.len() / channels) as i64) < until {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                self.reader.ReadSample(
                    self.index,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    self.done = true;
                }
                let Some(sample): Option<IMFSample> = sample else {
                    continue;
                };
                let at = (time as i128 * rate as i128 / 10_000_000) as i64;
                let have = front + (self.queue.len() / channels) as i64;
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut data = std::ptr::null_mut();
                let mut len = 0;
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(data, len as usize);
                let skip = (have - at).max(0) as usize * channels;
                self.queue.extend(std::iter::repeat_n(
                    0,
                    (at - have).max(0) as usize * channels,
                ));
                self.queue.extend(
                    bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .skip(skip)
                        .map(|pair| i16::from_le_bytes(*pair)),
                );
                buffer.Unlock()?;
            }
            Ok(())
        }
    }
}

/// Opens track `nth` of `src` decoded to 16-bit PCM and returns it with that format.
unsafe fn decode(src: &Path, nth: usize) -> Result<(IMFSourceReader, u32, IMFMediaType)> {
    unsafe {
        let (reader, _) = open(src, None)?;
        let index = audio_streams(&reader)
            .get(nth)
            .copied()
            .ok_or_else(|| Error::new(E_FAIL, "the file has no such track"))?;
        reader.SetStreamSelection(ALL_STREAMS, false)?;
        reader.SetStreamSelection(index, true)?;
        let pcm = MFCreateMediaType()?;
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        reader.SetCurrentMediaType(index, None, &pcm)?;
        let format = reader.GetCurrentMediaType(index)?;
        Ok((reader, index, format))
    }
}

/// Mixes the sound tracks of `src` into one and writes it to `dst` as a sound-only file.
/// `tracks` says how each track goes in, in order; tracks past its end are left out. With
/// `windows`, only those parts of the file are mixed, one after another, and the result starts
/// where the first starts. The sum is clipped, not scaled down, so one track on its own comes
/// out exactly as loud as it went in.
pub fn mix_audio(
    src: &Path,
    tracks: &[TrackMix],
    windows: &[(Duration, Duration)],
    dst: &Path,
) -> Result<()> {
    let _runtime = Runtime::start()?;
    unsafe {
        let mut inputs = Vec::new();
        let mut shape: Option<(IMFMediaType, u32, u32)> = None;
        for (nth, track) in tracks.iter().enumerate() {
            let gain = track.gain;
            if gain <= 0.0 {
                continue;
            }
            let (reader, index, format) = decode(src, nth)?;
            let rate = format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
            match &shape {
                None => shape = Some((format, rate, channels)),
                Some((_, r, c)) if (*r, *c) != (rate, channels) => {
                    return Err(Error::new(E_FAIL, "the tracks differ in format"));
                }
                Some(_) => {}
            }
            let frames = |time: Duration| (time.as_secs_f64() * rate as f64).round() as i64;
            inputs.push(Input {
                reader,
                index,
                gain,
                heard: match track.heard.as_slice() {
                    [] => vec![(0, i64::MAX)],
                    parts => parts
                        .iter()
                        .map(|&(from, to)| (frames(from), frames(to)))
                        .collect(),
                },
                queue: VecDeque::new(),
                done: false,
                // It's made for what the recorder writes, which is 48 kHz.
                // What the speakers played isn't known any more, so no echo is taken out here:
                // the recorder does that on the track itself.
                voice: Chain::new(Processing {
                    echo: false,
                    ..track.voice
                })
                .filter(|_| rate == 48_000),
            });
        }
        let Some((format, rate, channels)) = shape else {
            return Err(Error::new(E_FAIL, "every track is turned off"));
        };
        let (rate, channels) = (rate as i64, channels as usize);
        let frames = |time: Duration| (time.as_secs_f64() * rate as f64).round() as i64;
        let spans: Vec<(i64, i64)> = match windows {
            [] => vec![(0, i64::MAX)],
            windows => windows
                .iter()
                .map(|&(from, to)| (frames(from), frames(to)))
                .collect(),
        };

        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(dst.as_os_str()), None, &attrs)?;
        let out = add_audio(&writer, AUDIO_BPS, &format)?;
        writer.BeginWriting()?;

        let ticks = |frames: i64| (frames as i128 * 10_000_000 / rate as i128) as i64;
        let ramp = (RAMP.as_secs_f64() * rate as f64) as f32;
        // Frames written so far: where in the result the next ones go.
        let mut written = 0i64;
        for (first, last) in spans {
            if (first, written) != (0, 0) {
                let at = PROPVARIANT::from(ticks(first));
                for input in &mut inputs {
                    // Lands at or before the frame asked for; anything earlier is skipped by
                    // `fill`.
                    input.reader.SetCurrentPosition(&GUID::zeroed(), &at)?;
                    input.queue.clear();
                    input.done = false;
                }
            }
            let mut cursor = first;
            loop {
                for input in &mut inputs {
                    input.fill(cursor, cursor + BLOCK as i64, rate, channels)?;
                }
                let frames = inputs
                    .iter()
                    .map(|input| input.queue.len() / channels)
                    .max()
                    .unwrap_or(0)
                    .min(BLOCK)
                    .min((last - cursor).max(0) as usize);
                if frames == 0 {
                    break;
                }
                let mut sum = vec![0f32; frames * channels];
                for input in &mut inputs {
                    let take = sum.len().min(input.queue.len());
                    let mut samples: Vec<i16> = input.queue.drain(..take).collect();
                    if let Some(voice) = &mut input.voice {
                        // A microphone is recorded in the middle: the same on every channel.
                        for frame in samples.chunks_exact_mut(channels) {
                            frame.fill(voice.sample(frame[0], 0));
                        }
                    }
                    for (i, (total, sample)) in sum.iter_mut().zip(samples).enumerate() {
                        let frame = cursor + (i / channels) as i64;
                        // Up from nothing at the start of a part and down to nothing at its end.
                        let edge = input
                            .heard
                            .iter()
                            .map(|&(from, to)| {
                                ((frame - from) as f32 / ramp).min((to - frame) as f32 / ramp)
                            })
                            .fold(0f32, f32::max);
                        *total += sample as f32 * input.gain * edge.min(1.0);
                    }
                }
                let bytes: Vec<u8> = sum
                    .iter()
                    .flat_map(|total| (total.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes())
                    .collect();
                let sample = crate::mux::memory_sample(
                    &bytes,
                    ticks(written),
                    ticks(written + frames as i64) - ticks(written),
                )?;
                writer.WriteSample(out, &sample)?;
                cursor += frames as i64;
                written += frames as i64;
            }
        }
        writer.Finalize()
    }
}

/// The loudest moment of each of `buckets` equal stretches of track `nth`, from 0 to 1, for
/// drawing its waveform.
pub fn waveform(src: &Path, nth: usize, buckets: usize) -> Result<Vec<f32>> {
    let _runtime = Runtime::start()?;
    unsafe {
        let (reader, index, format) = decode(src, nth)?;
        let rate = format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? as f64;
        let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize;
        let whole = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        let seconds = u64::try_from(&whole)? as f64 / 10_000_000.0;
        let mut peaks = vec![0f32; buckets];
        if buckets == 0 || seconds <= 0.0 {
            return Ok(peaks);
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
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut data = std::ptr::null_mut();
            let mut len = 0;
            buffer.Lock(&mut data, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(data, len as usize);
            let start = time as f64 / 10_000_000.0;
            for (frame, values) in bytes.as_chunks::<2>().0.chunks(channels).enumerate() {
                let at = (start + frame as f64 / rate) / seconds * buckets as f64;
                let peak = values
                    .iter()
                    .map(|pair| i16::from_le_bytes(*pair).unsigned_abs())
                    .max()
                    .unwrap_or(0) as f32
                    / 32768.0;
                let bucket = &mut peaks[(at as usize).min(buckets - 1)];
                *bucket = bucket.max(peak);
            }
            buffer.Unlock()?;
        }
        Ok(peaks)
    }
}
