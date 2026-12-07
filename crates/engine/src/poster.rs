//! A still frame out of a video file, saved as a JPEG, for thumbnails. Several moments are
//! looked at and the one that makes the best picture is kept.

use std::path::Path;

use windows::core::{Error, Result, GUID, HSTRING};
use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Video, MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_MEDIASOURCE,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::Runtime;

const FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
/// Seeking lands on the keyframe before the wanted time; this many frames cover the gap to it
/// at one keyframe a second and 120 fps, with room to spare.
const MOST_FRAMES: usize = 300;

/// A moment to consider for the thumbnail: how far into the video, from 0 at the start to 1 at
/// the end, and how much a good picture there counts compared with one elsewhere.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub position: f64,
    pub weight: f32,
}

struct Frame {
    width: u32,
    height: u32,
    /// Bytes per row.
    row: usize,
    /// BGRA, top row first.
    pixels: Vec<u8>,
}

/// Saves the best-looking of the `candidates` in `video` to `jpeg`, scaled down to `width`
/// pixels across.
pub fn poster(video: &Path, candidates: &[Candidate], width: u32, jpeg: &Path) -> Result<()> {
    let _runtime = Runtime::start()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        // Lets the reader hand out RGB whatever the file is encoded as.
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(video.as_os_str()), &attrs)?;

        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(FIRST_VIDEO_STREAM, None, &rgb)?;

        let duration = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        let length = u64::try_from(&duration)? as i64;

        let mut best: Option<(f32, Frame)> = None;
        for candidate in candidates {
            let at = (length as f64 * candidate.position.clamp(0.0, 1.0)) as i64;
            // A moment that can't be read is skipped; the others still stand.
            let Ok(frame) = frame_at(&reader, at) else {
                continue;
            };
            let score = appeal(&frame) * candidate.weight;
            if best.as_ref().is_none_or(|(top, _)| score > *top) {
                best = Some((score, frame));
            }
        }
        let (_, frame) = best.ok_or_else(|| Error::new(E_FAIL, "no frame could be read"))?;
        let height = (frame.height as u64 * width as u64 / frame.width.max(1) as u64) as u32;
        write_jpeg(jpeg, &frame, (width, height.max(1)))
    }
}

/// Decodes the frame showing at `time` (in 100 ns units).
unsafe fn frame_at(reader: &IMFSourceReader, time: i64) -> Result<Frame> {
    unsafe {
        reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time))?;
        let mut found: Option<IMFSample> = None;
        for _ in 0..MOST_FRAMES {
            let (mut flags, mut stamp, mut sample) = (0, 0, None);
            reader.ReadSample(
                FIRST_VIDEO_STREAM,
                0,
                None,
                Some(&mut flags),
                Some(&mut stamp),
                Some(&mut sample),
            )?;
            if sample.is_some() {
                found = sample;
            }
            if stamp >= time || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let sample = found.ok_or_else(|| Error::new(E_FAIL, "the file has no video frames"))?;

        let current = reader.GetCurrentMediaType(FIRST_VIDEO_STREAM)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        // A negative stride means the rows are stored bottom to top.
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_or(width as i32 * 4, |s| s as i32);
        let row = stride.unsigned_abs() as usize;

        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes = std::slice::from_raw_parts(data, len as usize);
        let rows = bytes.chunks_exact(row.max(1)).take(height as usize);
        let pixels: Vec<u8> = if stride < 0 {
            rows.rev().flatten().copied().collect()
        } else {
            rows.flatten().copied().collect()
        };
        buffer.Unlock()?;
        if row == 0 || pixels.len() < row * height as usize {
            return Err(Error::new(E_FAIL, "the frame came out short"));
        }
        Ok(Frame {
            width,
            height,
            row,
            pixels,
        })
    }
}

/// How good a thumbnail a frame would make: detailed, sharp and colourful frames score high;
/// dark, washed-out, flat or motion-blurred ones score low. Measured on a grid of samples
/// rather than every pixel.
fn appeal(frame: &Frame) -> f32 {
    const STEP: usize = 8;
    let (mut count, mut sum, mut squares, mut edges, mut colour) = (0u64, 0f64, 0f64, 0f64, 0f64);
    for y in (0..frame.height as usize).step_by(STEP) {
        let line = &frame.pixels[y * frame.row..];
        let mut previous: Option<f64> = None;
        for x in (0..frame.width as usize).step_by(STEP) {
            let [b, g, r] = [line[x * 4], line[x * 4 + 1], line[x * 4 + 2]].map(f64::from);
            let luma = 0.114 * b + 0.587 * g + 0.299 * r;
            sum += luma;
            squares += luma * luma;
            colour += r.max(g).max(b) - r.min(g).min(b);
            if let Some(previous) = previous {
                edges += (luma - previous).abs();
            }
            previous = Some(luma);
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let count = count as f64;
    let mean = sum / count;
    let contrast = (squares / count - mean * mean).max(0.0).sqrt();
    let sharpness = edges / count;
    let colourful = colour / count;
    // Loading screens and fades: mostly black or mostly white.
    let exposure = if (40.0..=215.0).contains(&mean) {
        1.0
    } else {
        0.4
    };
    ((contrast + 2.0 * sharpness + 0.5 * colourful) * exposure) as f32
}

fn write_jpeg(path: &Path, frame: &Frame, (out_width, out_height): (u32, u32)) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source = wic.CreateBitmapFromMemory(
            frame.width,
            frame.height,
            &GUID_WICPixelFormat32bppBGR,
            frame.row as u32,
            &frame.pixels,
        )?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &source,
            out_width,
            out_height,
            WICBitmapInterpolationModeFant,
        )?;

        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

        let mut output = None;
        encoder.CreateNewFrame(&mut output, std::ptr::null_mut())?;
        let output = output.expect("CreateNewFrame succeeded without a frame");
        output.Initialize(None)?;
        output.SetSize(out_width, out_height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        output.SetPixelFormat(&mut format)?;
        output.WriteSource(&scaler, std::ptr::null())?;
        output.Commit()?;
        encoder.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64x64 frame painted by `colour`, which is given each pixel's position.
    fn frame(colour: impl Fn(usize, usize) -> [u8; 3]) -> Frame {
        let mut pixels = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                let [r, g, b] = colour(x, y);
                pixels.extend([b, g, r, 255]);
            }
        }
        Frame {
            width: 64,
            height: 64,
            row: 64 * 4,
            pixels,
        }
    }

    #[test]
    fn a_detailed_frame_beats_a_flat_or_dark_one() {
        let checks = |x: usize, y: usize| {
            if (x / 8 + y / 8).is_multiple_of(2) {
                [220, 60, 40]
            } else {
                [30, 90, 200]
            }
        };
        let detailed = appeal(&frame(checks));
        let flat = appeal(&frame(|_, _| [120, 120, 120]));
        let black = appeal(&frame(|_, _| [2, 2, 2]));
        // The same pattern, nearly black: what a fade to a loading screen looks like.
        let dim = appeal(&frame(|x, y| checks(x, y).map(|c| c / 12)));

        assert!(detailed > flat, "{detailed} vs {flat}");
        assert!(detailed > dim * 4.0, "{detailed} vs {dim}");
        assert!(flat >= black);
    }
}
