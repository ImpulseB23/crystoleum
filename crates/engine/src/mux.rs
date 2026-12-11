use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSinkWriter,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE, MF_MT_USER_DATA,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE, MFAudioFormat_AAC,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFSampleExtension_CleanPoint,
    MFTranscodeContainerType_MPEG4,
};
use windows::core::{HSTRING, Result};

use crate::audio::{AAC_FRAMES, AudioFormat, frame_at, time_at};
use crate::encoder::{self, Codec};
use crate::faststart;
use crate::pipeline::{Formats, Packet, Track, VideoFormat};

/// How far behind the picture a program's track may be before silence is written to it. Longer
/// than sound takes to arrive, so that none comes too late.
const LAG: i64 = 2 * 10_000_000;

/// Writes already-encoded video and AAC packets into an MP4 without re-encoding (sink writer
/// passthrough). Each audio source becomes its own track.
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    path: PathBuf,
    /// The stream each track goes to, or `None` for a track this file leaves out.
    video: Option<u32>,
    audio: Vec<Option<Output>>,
    silence: Arc<[u8]>,
    /// Include what was recorded while desktop audio was muted.
    unmuted: bool,
}

struct Output {
    stream: u32,
    /// For a program's track, which only gets packets while the program can be heard.
    program: Option<Filled>,
}

#[derive(Default)]
struct Filled {
    /// The first frame nothing has been written for yet, once writing has started.
    next: Option<i64>,
    heard: bool,
}

impl Mp4Writer {
    /// A clip: the video, every audio track that isn't an unmuted twin, and the given program
    /// tracks.
    pub fn create(path: &Path, formats: &Formats, programs: &[usize]) -> Result<Self> {
        let tracks = formats.clip_tracks();
        Self::with_tracks(path, formats, true, tracks, programs)
    }

    /// The sound of a clip as it would be with nothing muted, as a sound-only file, if the
    /// session keeps muted sound.
    pub fn kept(path: &Path, formats: &Formats, programs: &[usize]) -> Result<Option<Self>> {
        if formats.kept.is_empty() {
            return Ok(None);
        }
        let tracks = formats.unmuted_tracks();
        Self::with_tracks(path, formats, false, tracks, programs).map(Some)
    }

    /// `tracks` and then `programs` are the audio tracks to write, in the order their streams
    /// should have.
    fn with_tracks(
        path: &Path,
        formats: &Formats,
        video: bool,
        tracks: impl Iterator<Item = usize>,
        programs: &[usize],
    ) -> Result<Self> {
        let mut attrs: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut attrs, 2)? };
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        unsafe {
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            // Packets come either in real time or from memory; never hold the caller back.
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        }
        let writer =
            unsafe { MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)? };

        // Using the stream's own type as its input type means passthrough, no transcoding.
        let add = |media_type: IMFMediaType| unsafe {
            let stream = writer.AddStream(&media_type)?;
            writer.SetInputMediaType(stream, &media_type, None)?;
            Ok::<_, windows::core::Error>(stream)
        };
        let unmuted = !video;
        let video = video
            .then(|| add(video_type(&formats.video)?))
            .transpose()?;
        let mut audio: Vec<Option<Output>> = Vec::new();
        audio.resize_with(formats.audio.len(), || None);
        for index in tracks.chain(programs.iter().copied()) {
            audio[index] = Some(Output {
                stream: add(audio_type(&formats.audio[index])?)?,
                program: formats.slots.contains(&index).then(Filled::default),
            });
        }
        unsafe { writer.BeginWriting()? };
        Ok(Self {
            writer,
            path: path.to_owned(),
            video,
            audio,
            silence: formats.silence.clone(),
            unmuted,
        })
    }

    /// Writes `packet` with its timestamp shifted back by `base`, so a file starts at zero no
    /// matter when in the session it was cut. Packets from before `base`, and those of tracks
    /// this file leaves out, are skipped.
    pub fn write(&mut self, packet: &Packet, base: i64) -> Result<()> {
        if packet.time < base {
            return Ok(());
        }
        let stream = match packet.track {
            Track::Video => {
                self.fill(packet.time - LAG, base)?;
                self.video
            }
            Track::Audio(index) => {
                let program = self.audio[index]
                    .as_ref()
                    .is_some_and(|output| output.program.is_some());
                if program && !self.make_room(index, packet, base)? {
                    return Ok(());
                }
                self.audio[index].as_ref().map(|output| output.stream)
            }
        };
        match stream {
            Some(stream) => self.put(
                stream,
                &packet.data,
                packet.time - base,
                packet.duration,
                packet.keyframe,
            ),
            None => Ok(()),
        }
    }

    fn put(&self, stream: u32, data: &[u8], time: i64, length: i64, key: bool) -> Result<()> {
        let sample = memory_sample(data, time, length)?;
        unsafe {
            if key {
                sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
            }
            self.writer.WriteSample(stream, &sample)
        }
    }

    /// Fills a program's track up to `packet`, which is about to be written to it. Returns false
    /// if it has no place in this file: it was muted, or silence has been written there already.
    fn make_room(&mut self, index: usize, packet: &Packet, base: i64) -> Result<bool> {
        if packet.muted && !self.unmuted {
            return Ok(false);
        }
        self.fill_track(index, packet.time, base)?;
        let frame = frame_at(packet.time);
        let Some(filled) = self.audio[index].as_mut().and_then(|o| o.program.as_mut()) else {
            return Ok(false);
        };
        if filled.next.is_some_and(|next| frame < next) {
            return Ok(false);
        }
        filled.next = Some(frame + AAC_FRAMES as i64);
        filled.heard = true;
        Ok(true)
    }

    /// Writes silence to every program's track up to `time`, wherever nothing has been written.
    pub fn fill(&mut self, time: i64, base: i64) -> Result<()> {
        (0..self.audio.len()).try_for_each(|index| self.fill_track(index, time, base))
    }

    fn fill_track(&mut self, index: usize, time: i64, base: i64) -> Result<()> {
        let Some(Output {
            stream,
            program: Some(filled),
        }) = &self.audio[index]
        else {
            return Ok(());
        };
        let stream = *stream;
        let step = AAC_FRAMES as i64;
        let start = filled.next.unwrap_or_else(|| first_frame(base));
        let mut next = start;
        while next + step <= frame_at(time) {
            let at = time_at(next);
            let length = time_at(next + step) - at;
            self.put(stream, &self.silence, at - base, length, true)?;
            next += step;
        }
        if let Some(Some(filled)) = self.audio[index].as_mut().map(|o| o.program.as_mut()) {
            filled.next = Some(next);
        }
        Ok(())
    }

    /// Leaves out everything up to `time`: a recording was paused until then.
    pub fn skip_to(&mut self, time: i64) {
        for output in self.audio.iter_mut().flatten() {
            if let Some(filled) = &mut output.program {
                filled.next = Some(first_frame(time));
            }
        }
    }

    /// Completes the file, which ends at `end`, and removes the tracks of programs that were
    /// never heard. Returns the tracks of those that were.
    pub fn finish(mut self, end: i64, base: i64) -> Result<Vec<usize>> {
        self.fill(end, base)?;
        unsafe { self.writer.Finalize()? };
        let (mut heard, mut unused) = (Vec::new(), Vec::new());
        for (index, output) in self.audio.iter().enumerate() {
            let Some(Output {
                stream,
                program: Some(filled),
            }) = output
            else {
                continue;
            };
            if filled.heard {
                heard.push(index);
            } else {
                unused.push(*stream as usize);
            }
        }
        let path = std::mem::take(&mut self.path);
        // The file stays open for as long as its writer exists.
        drop(self);
        if !unused.is_empty() {
            faststart::drop_tracks(&path, &unused)
                .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))?;
        }
        Ok(heard)
    }
}

/// The first frame at or after `time` that a packet can start at.
fn first_frame(time: i64) -> i64 {
    let step = AAC_FRAMES as i64;
    (frame_at(time) + step - 1).div_euclid(step) * step
}

fn video_type(format: &VideoFormat) -> Result<IMFMediaType> {
    let t = unsafe { MFCreateMediaType()? };
    unsafe {
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &format.config.codec.subtype())?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, format.config.rate.max_bitrate())?;
        t.SetUINT32(
            &MF_MT_MPEG2_PROFILE,
            format
                .config
                .codec
                .profile(format.config.ten_bit, format.config.full_chroma),
        )?;
        if !format.sequence_header.is_empty() {
            t.SetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &format.sequence_header)?;
        }
    }
    encoder::set_video_format(&t, &format.config)?;
    Ok(t)
}

fn audio_type(format: &AudioFormat) -> Result<IMFMediaType> {
    let t = unsafe { MFCreateMediaType()? };
    unsafe {
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, format.sample_rate)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, format.channels)?;
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, format.bytes_per_second)?;
        t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        t.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, format.profile)?;
        t.SetBlob(&MF_MT_USER_DATA, &format.user_data)?;
    }
    Ok(t)
}

/// A sample holding a copy of `data` in system memory.
pub fn memory_sample(data: &[u8], time: i64, duration: i64) -> Result<IMFSample> {
    unsafe {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut dst = std::ptr::null_mut();
        buffer.Lock(&mut dst, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;

        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        Ok(sample)
    }
}

/// Extracts the parameter sets from the first packet of an Annex B stream, keeping start codes,
/// which is the layout Media Foundation expects in MF_MT_MPEG_SEQUENCE_HEADER: SPS and PPS for
/// H.264, and VPS, SPS and PPS for HEVC. AV1 has no such units; its header travels in the stream.
pub fn parameter_sets(codec: Codec, annex_b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for nal in nal_units(annex_b) {
        let kept = match (codec, nal.first()) {
            (Codec::H264, Some(b)) => matches!(b & 0x1f, 7 | 8),
            (Codec::Hevc, Some(b)) => matches!((b >> 1) & 0x3f, 32..=34),
            _ => false,
        };
        if kept {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
    }
    out
}

fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let mut end = starts.get(n + 1).map_or(data.len(), |&next| next - 3);
            // A 4-byte start code leaves one extra zero at the end of the previous NAL.
            while end > start && data[end - 1] == 0 && n + 1 < starts.len() {
                end -= 1;
            }
            &data[start..end]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sps_and_pps() {
        let stream = [
            0, 0, 0, 1, 0x09, 0xf0, // AUD
            0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2a, // SPS
            0, 0, 1, 0x68, 0xee, 0x3c, // PPS (3-byte start code)
            0, 0, 0, 1, 0x65, 0x88, 0x84, // IDR slice
        ];
        assert_eq!(
            parameter_sets(Codec::H264, &stream),
            vec![
                0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2a, 0, 0, 0, 1, 0x68, 0xee, 0x3c
            ]
        );
    }

    #[test]
    fn no_parameter_sets_in_p_frame() {
        assert!(parameter_sets(Codec::H264, &[0, 0, 0, 1, 0x41, 0x9a, 0x00]).is_empty());
    }

    #[test]
    fn extracts_hevc_parameter_sets() {
        let stream = [
            0, 0, 0, 1, 0x40, 0x01, 0x0c, // VPS
            0, 0, 0, 1, 0x42, 0x01, 0x01, // SPS
            0, 0, 0, 1, 0x44, 0x01, 0xc0, // PPS
            0, 0, 0, 1, 0x26, 0x01, 0xaf, // IDR slice
        ];
        assert_eq!(parameter_sets(Codec::Hevc, &stream).len(), 21);
        assert!(parameter_sets(Codec::Av1, &stream).is_empty());
    }
}
