//! A still frame out of a video file, saved as a JPEG, for thumbnails.

use std::path::Path;
use std::time::Duration;

use windows::core::{Error, Result, GUID, HSTRING};
use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSample, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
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

/// Saves the frame `from_end` before the end of `video` (or the middle one, with `None`) to
/// `jpeg`, scaled down to `width` pixels across.
pub fn poster(video: &Path, from_end: Option<Duration>, width: u32, jpeg: &Path) -> Result<()> {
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
        let wanted = match from_end {
            Some(from_end) => {
                // Never further back than the middle, so a short clip isn't shown by its start.
                let back = ((from_end.as_nanos() / 100) as i64).min(length / 2);
                length - back
            }
            None => length / 2,
        };
        reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(wanted))?;

        let mut frame: Option<IMFSample> = None;
        for _ in 0..MOST_FRAMES {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            reader.ReadSample(
                FIRST_VIDEO_STREAM,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?;
            if sample.is_some() {
                frame = sample;
            }
            if time >= wanted || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let frame = frame.ok_or_else(|| Error::new(E_FAIL, "the file has no video frames"))?;

        let current = reader.GetCurrentMediaType(FIRST_VIDEO_STREAM)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (frame_width, frame_height) = ((size >> 32) as u32, size as u32);
        // A negative stride means the rows are stored bottom to top.
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_or(frame_width as i32 * 4, |s| s as i32);
        let row = stride.unsigned_abs() as usize;

        let buffer = frame.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes = std::slice::from_raw_parts(data, len as usize);
        let rows = bytes.chunks_exact(row).take(frame_height as usize);
        let pixels: Vec<u8> = if stride < 0 {
            rows.rev().flatten().copied().collect()
        } else {
            rows.flatten().copied().collect()
        };
        buffer.Unlock()?;
        if pixels.len() < row * frame_height as usize {
            return Err(Error::new(E_FAIL, "the frame came out short"));
        }

        let height = (frame_height as u64 * width as u64 / frame_width.max(1) as u64) as u32;
        write_jpeg(
            jpeg,
            (frame_width, frame_height),
            row as u32,
            &pixels,
            (width, height.max(1)),
        )
    }
}

fn write_jpeg(
    path: &Path,
    (width, height): (u32, u32),
    stride: u32,
    pixels: &[u8],
    (out_width, out_height): (u32, u32),
) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source = wic.CreateBitmapFromMemory(
            width,
            height,
            &GUID_WICPixelFormat32bppBGR,
            stride,
            pixels,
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

        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("CreateNewFrame succeeded without a frame");
        frame.Initialize(None)?;
        frame.SetSize(out_width, out_height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&scaler, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}
