use std::path::Path;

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

use crate::audio::AudioFormat;
use crate::encoder::{self, Codec};
use crate::pipeline::{Formats, Packet, Track, VideoFormat};

/// Writes already-encoded video and AAC packets into an MP4 without re-encoding (sink writer
/// passthrough). Each audio source becomes its own track.
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    /// The stream each track goes to, or `None` for a track this file leaves out.
    video: Option<u32>,
    audio: Vec<Option<u32>>,
}

impl Mp4Writer {
    /// A clip: the video and every audio track that isn't an unmuted twin.
    pub fn create(path: &Path, formats: &Formats) -> Result<Self> {
        Self::with_tracks(path, formats, true, formats.clip_tracks())
    }

    /// The sound of a clip as it would be with nothing muted, as a sound-only file with the
    /// same tracks in the same order, if the session keeps muted sound.
    pub fn kept(path: &Path, formats: &Formats) -> Result<Option<Self>> {
        if formats.kept.is_empty() {
            return Ok(None);
        }
        Self::with_tracks(path, formats, false, formats.unmuted_tracks()).map(Some)
    }

    /// `tracks` are the audio tracks to write, in the order their streams should have.
    fn with_tracks(
        path: &Path,
        formats: &Formats,
        video: bool,
        tracks: impl Iterator<Item = usize>,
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
        let video = video
            .then(|| add(video_type(&formats.video)?))
            .transpose()?;
        let mut audio = vec![None; formats.audio.len()];
        for index in tracks {
            audio[index] = Some(add(audio_type(&formats.audio[index])?)?);
        }
        unsafe { writer.BeginWriting()? };
        Ok(Self {
            writer,
            video,
            audio,
        })
    }

    /// Writes `packet` with its timestamp shifted back by `base`, so a file starts at zero no
    /// matter when in the session it was cut. Packets from before `base`, and those of tracks
    /// this file leaves out, are skipped.
    pub fn write(&self, packet: &Packet, base: i64) -> Result<()> {
        let stream = match packet.track {
            Track::Video => self.video,
            Track::Audio(i) => self.audio[i],
        };
        let Some(stream) = stream.filter(|_| packet.time >= base) else {
            return Ok(());
        };
        let sample = memory_sample(&packet.data, packet.time - base, packet.duration)?;
        unsafe {
            if packet.keyframe {
                sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
            }
            self.writer.WriteSample(stream, &sample)
        }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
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
