use std::path::Path;

use windows::core::{Result, HSTRING};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSinkWriter, MFCreateAttributes, MFCreateMediaType,
    MFCreateSinkWriterFromURL, MFTranscodeContainerType_MPEG4, MF_MT_MPEG_SEQUENCE_HEADER,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE,
};

/// Writes already-encoded H.264 samples into an MP4 without re-encoding (sink writer passthrough).
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    stream: u32,
}

impl Mp4Writer {
    /// `first` must be the encoder's first output sample: it carries SPS/PPS when the encoder's
    /// media type doesn't, and the MP4 header needs them up front.
    pub fn create(path: &Path, encoded: &IMFMediaType, first: &IMFSample) -> Result<Self> {
        let media_type = unsafe { MFCreateMediaType()? };
        unsafe { encoded.CopyAllItems(&media_type)? };
        if unsafe { media_type.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) }.is_err() {
            let header = parameter_sets(&sample_bytes(first)?);
            unsafe { media_type.SetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &header)? };
        }

        let mut attrs: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut attrs, 2)? };
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        unsafe {
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            // Samples arrive in real time from the encoder; the writer shouldn't hold them back.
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

    pub fn write(&self, sample: &IMFSample) -> Result<()> {
        unsafe { self.writer.WriteSample(self.stream, sample) }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

fn sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
    let mut data = std::ptr::null_mut();
    let mut len = 0;
    unsafe {
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes = std::slice::from_raw_parts(data, len as usize).to_vec();
        buffer.Unlock()?;
        Ok(bytes)
    }
}

/// Extracts the SPS and PPS NAL units from an Annex B H.264 stream, keeping start codes, which is
/// the layout Media Foundation expects in MF_MT_MPEG_SEQUENCE_HEADER.
fn parameter_sets(annex_b: &[u8]) -> Vec<u8> {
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
