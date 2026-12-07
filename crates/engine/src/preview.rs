//! A small, slow picture of what a source is showing, for the app to display live.

use windows::core::Result;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CoCreateInstance, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};

use crate::capture::ScreenCapture;
use crate::d3d::Gpu;
use crate::screenshot::with_pixels;
use crate::source::CaptureTarget;
use crate::Runtime;

/// Its own capture of the source, limited to one frame a second so that it costs next to
/// nothing beside a recording of the same source.
pub struct Preview {
    capture: ScreenCapture,
    gpu: Gpu,
    last: Option<Vec<u8>>,
    _runtime: Runtime,
}

// The device is switched to multithreaded use and the capture pool is created free-threaded;
// a preview is only ever used by one thread at a time.
unsafe impl Send for Preview {}

impl Preview {
    pub fn new(target: CaptureTarget) -> Result<Self> {
        let runtime = Runtime::start()?;
        let gpu = Gpu::new()?;
        let capture = ScreenCapture::new(&gpu.winrt, target, true, 1)?;
        Ok(Self {
            capture,
            gpu,
            last: None,
            _runtime: runtime,
        })
    }

    /// JPEG of what the source shows now, `width` pixels across, or the previous one again if
    /// nothing on it has changed. `None` until the first frame has arrived.
    pub fn frame(&mut self, width: u32) -> Result<Option<&[u8]>> {
        if let Some(frame) = self.capture.next()? {
            let jpeg = with_pixels(&self.gpu, &frame, |size, stride, pixels| {
                jpeg(size, stride, pixels, width)
            })?;
            self.last = Some(jpeg);
        }
        Ok(self.last.as_deref())
    }
}

fn jpeg((width, height): (u32, u32), stride: u32, pixels: &[u8], out_width: u32) -> Result<Vec<u8>> {
    let out_height = (height as u64 * out_width as u64 / width.max(1) as u64).max(1) as u32;
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source =
            wic.CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat32bppBGR, stride, pixels)?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&source, out_width, out_height, WICBitmapInterpolationModeFant)?;

        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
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
        encoder.Commit()?;

        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let mut bytes = vec![0u8; stat.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut read = 0;
        stream
            .Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut read))
            .ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}
