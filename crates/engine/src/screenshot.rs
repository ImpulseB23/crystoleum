//! A single frame of a monitor or window, saved as a PNG.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::capture::{Frame, ScreenCapture};
use crate::d3d::Gpu;
use crate::source::CaptureTarget;
use crate::Runtime;

/// How long to wait for the first frame. A window that isn't being redrawn still delivers one
/// as soon as capture starts.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Saves what `target` shows right now to `path` at its full resolution, whatever a recording
/// of it is scaled to. Returns the picture's size.
pub fn screenshot(target: CaptureTarget, cursor: bool, path: &Path) -> Result<(u32, u32)> {
    let _runtime = Runtime::start()?;
    let gpu = Gpu::new()?;
    let mut capture = ScreenCapture::new(&gpu.winrt, target, cursor, 60)?;

    let deadline = Instant::now() + TIMEOUT;
    let frame = loop {
        if let Some(frame) = capture.next()? {
            break frame;
        }
        if Instant::now() >= deadline {
            return Err(Error::new(E_FAIL, "nothing to capture"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let written = with_pixels(&gpu, &frame, |size, stride, pixels| {
        write_png(path, size, stride, pixels).map(|()| size)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// Gives `read` the frame's size, row length in bytes and BGRA pixels.
pub(crate) fn with_pixels<T>(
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
fn write_png(path: &Path, (width, height): (u32, u32), stride: u32, pixels: &[u8]) -> Result<()> {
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

        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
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
        encoder.Commit()
    }
}
