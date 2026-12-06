use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSinkWriter, MF_MT_AVG_BITRATE, MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER,
    MF_MT_SUBTYPE, MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Video, MFSampleExtension_CleanPoint,
    MFTranscodeContainerType_MPEG4, MFVideoFormat_H264,
};
use windows::core::{HSTRING, Result};

use crate::encoder;
use crate::pipeline::{Packet, VideoFormat};

/// Writes already-encoded H.264 packets into an MP4 without re-encoding (sink writer passthrough).
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    stream: u32,
}

impl Mp4Writer {
    pub fn create(path: &Path, format: &VideoFormat) -> Result<Self> {
        let media_type = unsafe { MFCreateMediaType()? };
        unsafe {
            media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            media_type.SetUINT32(&MF_MT_AVG_BITRATE, format.config.rate.max_bitrate())?;
            media_type.SetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &format.sequence_header)?;
        }
        encoder::set_video_format(&media_type, &format.config)?;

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
        let stream = unsafe { writer.AddStream(&media_type)? };
        // Same input and output type means passthrough, no transcoding.
        unsafe {
            writer.SetInputMediaType(stream, &media_type, None)?;
            writer.BeginWriting()?;
        }
        Ok(Self { writer, stream })
    }

    /// Writes `packet` with its timestamp shifted back by `base`, so a clip cut from the middle of
    /// a session starts at zero.
    pub fn write(&self, packet: &Packet, base: i64) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(packet.data.len() as u32)?;
            let mut dst = std::ptr::null_mut();
            buffer.Lock(&mut dst, None, None)?;
            std::ptr::copy_nonoverlapping(packet.data.as_ptr(), dst, packet.data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(packet.data.len() as u32)?;

            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(packet.time - base)?;
            sample.SetSampleDuration(packet.duration)?;
            if packet.keyframe {
                sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
            }
            self.writer.WriteSample(self.stream, &sample)
        }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}
/// Extracts the SPS and PPS NAL units from an Annex B H.264 stream, keeping start codes, which is
/// the layout Media Foundation expects in MF_MT_MPEG_SEQUENCE_HEADER.
pub fn parameter_sets(annex_b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for nal in nal_units(annex_b) {
        if matches!(nal.first().map(|b| b & 0x1f), Some(7 | 8)) {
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
            parameter_sets(&stream),
            vec![0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2a, 0, 0, 0, 1, 0x68, 0xee, 0x3c]
        );
    }

    #[test]
    fn no_parameter_sets_in_p_frame() {
        assert!(parameter_sets(&[0, 0, 0, 1, 0x41, 0x9a, 0x00]).is_empty());
    }
}
