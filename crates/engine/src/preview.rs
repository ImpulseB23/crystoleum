//! A small live picture of what a source is showing, for the app to display.

use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::core::Result;

use crate::Runtime;
use crate::capture::ScreenCapture;
use crate::convert::Converter;
use crate::d3d::Gpu;
use crate::source::CaptureTarget;

const FPS: u32 = 30;

/// Its own capture of the source. Frames are scaled down on the graphics card, so only the
/// small picture is ever read back and compressed.
pub struct Preview {
    capture: ScreenCapture,
    converter: Converter,
    size: (u32, u32),
    scaled: ID3D11Texture2D,
    readable: ID3D11Texture2D,
    wic: IWICImagingFactory,
    last: Option<Vec<u8>>,
    // Declared after everything that uses the device and the runtime.
    gpu: Gpu,
    _runtime: Runtime,
}

// The device is switched to multithreaded use and the capture pool is created free-threaded;
// a preview is only ever used by one thread at a time.
unsafe impl Send for Preview {}

impl Preview {
    /// A preview `width` pixels across, as tall as the source's shape makes it.
    pub fn new(target: CaptureTarget, width: u32) -> Result<Self> {
        let runtime = Runtime::start()?;
        let gpu = Gpu::new()?;
        let capture = ScreenCapture::new(&gpu.winrt, target, true, FPS)?;
        let source = capture.size();
        let height =
            (source.Height.max(1) as u64 * width as u64 / source.Width.max(1) as u64) as u32;
        // The video processor works on even sizes.
        let size = (width & !1, height.max(2) & !1);
        let texture = |usage, bind, access| unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: usage,
                BindFlags: bind,
                CPUAccessFlags: access,
                MiscFlags: 0,
            };
            let mut texture = None;
            gpu.device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            Ok::<_, windows::core::Error>(
                texture.expect("CreateTexture2D succeeded without a texture"),
            )
        };
        Ok(Self {
            converter: Converter::scaler(&gpu, size, FPS)?,
            scaled: texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0)?,
            readable: texture(D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?,
            wic: unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? },
            capture,
            size,
            last: None,
            gpu,
            _runtime: runtime,
        })
    }

    /// JPEG of what the source shows now, or the previous one again if nothing on it has
    /// changed. `None` until the first frame has arrived.
    pub fn frame(&mut self) -> Result<Option<&[u8]>> {
        if let Some(frame) = self.capture.next()? {
            let size = (frame.size.Width as u32, frame.size.Height as u32);
            self.converter.load(&frame.texture, size)?;
            drop(frame);
            self.converter.render(&self.scaled, 0)?;
            self.last = Some(self.read()?);
        }
        Ok(self.last.as_deref())
    }

    fn read(&self) -> Result<Vec<u8>> {
        let context = &self.gpu.context;
        unsafe {
            context.CopyResource(&self.readable, &self.scaled);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let stride = mapped.RowPitch;
            let pixels = std::slice::from_raw_parts(
                mapped.pData.cast::<u8>(),
                (stride * self.size.1) as usize,
            );
            let jpeg = self.jpeg(stride, pixels);
            context.Unmap(&self.readable, 0);
            jpeg
        }
    }

    fn jpeg(&self, stride: u32, pixels: &[u8]) -> Result<Vec<u8>> {
        let (width, height) = self.size;
        unsafe {
            let source = self.wic.CreateBitmapFromMemory(
                width,
                height,
                &GUID_WICPixelFormat32bppBGR,
                stride,
                pixels,
            )?;
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let encoder = self
                .wic
                .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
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
}
