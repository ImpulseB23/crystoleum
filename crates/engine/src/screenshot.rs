//! A single frame of a monitor or window, as a PNG or held in memory.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_FAIL, HGLOBAL};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::core::{Error, Result};

use crate::Runtime;
use crate::capture::{Frame, ScreenCapture};
use crate::d3d::Gpu;
use crate::source::CaptureTarget;

/// How long to wait for the first frame. A window that isn't being redrawn still delivers one
/// as soon as capture starts.
const TIMEOUT: Duration = Duration::from_secs(2);

/// A picture in memory: rows of BGRA pixels, `width * 4` bytes each.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    /// The part `width` by `height` from (`x`, `y`), kept inside the picture.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Image {
        let x = x.min(self.width.saturating_sub(1));
        let y = y.min(self.height.saturating_sub(1));
        let width = width.clamp(1, self.width - x);
        let height = height.clamp(1, self.height - y);
        let row = self.width as usize * 4;
        let pixels = (y..y + height)
            .flat_map(|line| {
                let start = line as usize * row + x as usize * 4;
                &self.pixels[start..start + width as usize * 4]
            })
            .copied()
            .collect();
        Image {
            width,
            height,
            pixels,
        }
    }

    /// The picture as a PNG file's bytes.
    pub fn png(&self) -> Result<Vec<u8>> {
        let _runtime = Runtime::start()?;
        encode_png((self.width, self.height), self.width * 4, &self.pixels)
    }
}

/// What `target` shows right now, at its full resolution whatever a recording of it is scaled to.
pub fn grab(target: CaptureTarget, cursor: bool) -> Result<Image> {
    let _runtime = Runtime::start()?;
    let gpu = Gpu::new()?;
    let frame = first_frame(&gpu, target, cursor)?;
    with_pixels(&gpu, &frame, |(width, height), stride, pixels| {
        let row = width as usize * 4;
        let pixels = pixels
            .chunks(stride as usize)
            .take(height as usize)
            .flat_map(|line| &line[..row])
            .copied()
            .collect();
        Ok(Image {
            width,
            height,
            pixels,
        })
    })
}

/// Saves what `target` shows right now to `path` at its full resolution, whatever a recording
/// of it is scaled to. Returns the picture's size.
pub fn screenshot(target: CaptureTarget, cursor: bool, path: &Path) -> Result<(u32, u32)> {
    let _runtime = Runtime::start()?;
    let gpu = Gpu::new()?;
    let frame = first_frame(&gpu, target, cursor)?;
    let png = with_pixels(&gpu, &frame, |size, stride, pixels| {
        encode_png(size, stride, pixels).map(|png| (size, png))
    })?;
    std::fs::write(path, png.1)?;
    Ok(png.0)
}

fn first_frame(gpu: &Gpu, target: CaptureTarget, cursor: bool) -> Result<Frame> {
    let mut capture = ScreenCapture::new(&gpu.winrt, target, cursor, 60)?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(frame) = capture.next()? {
            return Ok(frame);
        }
        if Instant::now() >= deadline {
            return Err(Error::new(E_FAIL, "nothing to capture"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Gives `read` the frame's size, row length in bytes and BGRA pixels.
fn with_pixels<T>(
    gpu: &Gpu,
    frame: &Frame,
    read: impl FnOnce((u32, u32), u32, &[u8]) -> Result<T>,
) -> Result<T> {
    let (width, height) = (frame.size.Width as u32, frame.size.Height as u32);
    unsafe {
        // The GPU surface can't be read directly; it's copied to one the CPU can map.
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        gpu.device
            .CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.expect("CreateTexture2D succeeded without a texture");
        let content = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        gpu.context
            .CopySubresourceRegion(&staging, 0, 0, 0, 0, &frame.texture, 0, Some(&content));

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        gpu.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let stride = mapped.RowPitch;
        let pixels =
            std::slice::from_raw_parts(mapped.pData.cast::<u8>(), (stride * height) as usize);
        let result = read((width, height), stride, pixels);
        gpu.context.Unmap(&staging, 0);
        result
    }
}

/// `pixels` are BGRA rows of `stride` bytes. Alpha is dropped: a captured window can carry
/// transparency around its edges that would show through in a viewer.
fn encode_png((width, height): (u32, u32), stride: u32, pixels: &[u8]) -> Result<Vec<u8>> {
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

        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("CreateNewFrame succeeded without a frame");
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let mut bytes = vec![0u8; stat.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut read = 0;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
            .ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(width: u32, height: u32) -> Image {
        let pixels = (0..width * height)
            .flat_map(|i| [i as u8, (i >> 8) as u8, 0, 255])
            .collect();
        Image {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn crop_takes_the_right_pixels() {
        let part = numbered(10, 6).crop(3, 2, 4, 3);
        assert_eq!((part.width, part.height), (4, 3));
        assert_eq!(part.pixels.len(), 4 * 3 * 4);
        // First pixel is (3, 2) of the original: number 23. Last is (6, 4): number 46.
        assert_eq!(part.pixels[0], 23);
        assert_eq!(part.pixels[part.pixels.len() - 4], 46);
    }

    #[test]
    fn crop_stays_inside_the_picture() {
        let part = numbered(10, 6).crop(8, 5, 50, 50);
        assert_eq!((part.width, part.height), (2, 1));
    }

    #[test]
    fn png_has_the_signature() {
        let png = numbered(8, 8).png().unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
