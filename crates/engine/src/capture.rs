use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{Error, HSTRING, IInspectable, Interface, Result, factory};

use crate::source::{self, CaptureTarget};
use windows::Foundation::Metadata::ApiInformation;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
    GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_ACCESS_LOST;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const BUFFERS: i32 = 2;
const SESSION_CLASS: &str = "Windows.Graphics.Capture.GraphicsCaptureSession";

/// A captured frame. The surface goes back to the pool when this is dropped.
pub struct Frame {
    pub texture: ID3D11Texture2D,
    pub size: SizeInt32,
    frame: Direct3D11CaptureFrame,
}

impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

/// Pull-based capture of a monitor or window: the encoder clock asks for the newest frame on
/// every tick.
pub struct ScreenCapture {
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    item: GraphicsCaptureItem,
    closed_token: i64,
    /// Windows has ended the capture: the window closed, or the displays were rearranged and
    /// the monitor it pointed at no longer exists as such. No frame arrives after this.
    closed: Arc<AtomicBool>,
}

/// Whether capture ended because its source went away, which starting again recovers from.
pub fn source_lost(error: &Error) -> bool {
    error.code() == DXGI_ERROR_ACCESS_LOST
}

impl ScreenCapture {
    pub fn new(
        device: &IDirect3DDevice,
        target: CaptureTarget,
        cursor: bool,
        fps: u32,
    ) -> Result<Self> {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = match target {
            CaptureTarget::Monitor(index) => {
                let monitor = source::monitor_handle(index)
                    .ok_or_else(|| Error::new(E_FAIL, "no monitor"))?;
                unsafe { interop.CreateForMonitor(monitor)? }
            }
            CaptureTarget::Window(hwnd) => unsafe { interop.CreateForWindow(HWND(hwnd as _))? },
        };
        let size = item.Size()?;
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let closed_token = item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                flag.store(true, Ordering::Release);
                Ok(())
            }),
        )?;

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, FORMAT, BUFFERS, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsCursorCaptureEnabled(cursor)?;

        // Both properties only exist on newer Windows 11 builds; older ones keep the defaults.
        if session_has("IsBorderRequired")? && borderless_allowed()? {
            session.SetIsBorderRequired(false)?;
        }
        if session_has("MinUpdateInterval")? {
            // Half the encode interval keeps a fresh frame available on every tick without letting
            // the compositor copy at the full monitor refresh rate.
            let duration = 10_000_000 / (2 * fps as i64);
            session.SetMinUpdateInterval(TimeSpan { duration })?;
        }

        session.StartCapture()?;
        Ok(Self {
            device: device.clone(),
            pool,
            session,
            size,
            item,
            closed_token,
            closed,
        })
    }

    pub fn size(&self) -> SizeInt32 {
        self.size
    }

    /// Newest frame since the last call, or `None` if the screen hasn't changed.
    pub fn next(&mut self) -> Result<Option<Frame>> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::new(DXGI_ERROR_ACCESS_LOST, "capture source closed"));
        }
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        loop {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(older) = newest.replace(frame) {
                        older.Close()?;
                    }
                }
                // windows-rs reports "no frame queued" (a null result) as an error with a success code.
                Err(e) if e.code().is_ok() => break,
                Err(e) => return Err(e),
            }
        }
        let Some(frame) = newest else { return Ok(None) };

        let content = frame.ContentSize()?;
        if content != self.size {
            // Resolution changed (e.g. a game switched to 4:3). The pool surfaces are still the old
            // size, so drop this frame and recreate; the next one arrives at the new size.
            frame.Close()?;
            self.size = content;
            self.pool.Recreate(&self.device, FORMAT, BUFFERS, content)?;
            return Ok(None);
        }

        let access = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?;
        let texture = unsafe { access.GetInterface::<ID3D11Texture2D>()? };
        Ok(Some(Frame {
            texture,
            size: content,
            frame,
        }))
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn session_has(property: &str) -> Result<bool> {
    ApiInformation::IsPropertyPresent(&HSTRING::from(SESSION_CLASS), &HSTRING::from(property))
}

fn borderless_allowed() -> Result<bool> {
    let status =
        GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)?.join()?;
    Ok(status == AppCapabilityAccessStatus::Allowed)
}

/// Captures `target` for `length` and reports once a second how many frames arrived, then the
/// error capture ended with, if it did. A way to see what Windows does to a running capture.
pub fn watch_capture(
    target: CaptureTarget,
    length: std::time::Duration,
    mut report: impl FnMut(u32, Option<&Error>),
) -> Result<()> {
    let _runtime = crate::Runtime::start()?;
    let gpu = crate::d3d::Gpu::new()?;
    let mut capture = ScreenCapture::new(&gpu.winrt, target, true, 60)?;
    let started = std::time::Instant::now();
    let (mut frames, mut second) = (0, 0);
    while started.elapsed() < length {
        match capture.next() {
            Ok(Some(_)) => frames += 1,
            Ok(None) => {}
            Err(e) => {
                report(frames, Some(&e));
                return Ok(());
            }
        }
        if started.elapsed().as_secs() > second {
            second = started.elapsed().as_secs();
            report(frames, None);
            frames = 0;
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    Ok(())
}
