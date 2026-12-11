use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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
/// Pictures kept waiting for the encoder clock: enough to still hold the one a tick asks for
/// on a screen that refreshes several times per tick.
const WAITING: usize = 3;
/// One more than can wait, so Windows always has a surface for the next picture.
const BUFFERS: i32 = WAITING as i32 + 1;
/// Short enough that Windows hands over every refresh of any screen. Asked for less often, it
/// rounds up to whole refreshes, which seldom divide the time between two ticks evenly.
const EVERY_REFRESH: TimeSpan = TimeSpan { duration: 10_000 };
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

/// The newest pictures Windows has handed over, oldest first, each with when it was composed.
type Waiting = Arc<Mutex<VecDeque<(i64, Direct3D11CaptureFrame)>>>;

/// Capture of a monitor or window. Pictures are taken as Windows hands them over, and the
/// encoder clock asks on every tick for the one that was on screen at that moment.
pub struct ScreenCapture {
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    waiting: Waiting,
    arrived_token: i64,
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
    pub fn new(device: &IDirect3DDevice, target: CaptureTarget, cursor: bool) -> Result<Self> {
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
        let waiting = Waiting::default();
        let arrivals = waiting.clone();
        let arrived_token = pool.FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            IInspectable,
        >::new(move |pool, _| {
            let Some(pool) = pool.as_ref() else {
                return Ok(());
            };
            // A null result, reported as an error with a success code, means none is queued.
            while let Ok(frame) = pool.TryGetNextFrame() {
                let time = frame.SystemRelativeTime()?.duration;
                let mut waiting = arrivals.lock().unwrap_or_else(|e| e.into_inner());
                waiting.push_back((time, frame));
                // The oldest goes, so the pool never runs out and drops the newest instead.
                while waiting.len() > WAITING {
                    if let Some((_, old)) = waiting.pop_front() {
                        old.Close()?;
                    }
                }
            }
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsCursorCaptureEnabled(cursor)?;

        // Both properties only exist on newer Windows 11 builds; older ones keep the defaults.
        if session_has("IsBorderRequired")? && borderless_allowed()? {
            session.SetIsBorderRequired(false)?;
        }
        if session_has("MinUpdateInterval")? {
            session.SetMinUpdateInterval(EVERY_REFRESH)?;
        }

        session.StartCapture()?;
        Ok(Self {
            device: device.clone(),
            pool,
            waiting,
            arrived_token,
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

    /// The newest frame since the last call, or `None` if the screen hasn't changed.
    pub fn next(&mut self) -> Result<Option<Frame>> {
        self.next_until(i64::MAX)
    }

    /// The frame that was on screen at `time`, on the performance counter in 100 ns units, or
    /// `None` if that's still the one from the last call. Asking by time and not for the newest
    /// keeps the frames evenly apart however late the caller runs.
    pub fn next_until(&mut self, time: i64) -> Result<Option<Frame>> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::new(DXGI_ERROR_ACCESS_LOST, "capture source closed"));
        }
        let mut shown: Option<Direct3D11CaptureFrame> = None;
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
            while waiting
                .front()
                .is_some_and(|(composed, _)| *composed <= time)
            {
                let (_, frame) = waiting.pop_front().expect("the front was just looked at");
                if let Some(older) = shown.replace(frame) {
                    older.Close()?;
                }
            }
        }
        let Some(frame) = shown else { return Ok(None) };

        let content = frame.ContentSize()?;
        if content != self.size {
            // Resolution changed (e.g. a game switched to 4:3). The pool surfaces are still the old
            // size, so drop this frame and recreate; the next one arrives at the new size.
            frame.Close()?;
            self.size = content;
            self.discard();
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

impl ScreenCapture {
    /// Gives back every picture that's waiting.
    fn discard(&self) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        for (_, frame) in waiting.drain(..) {
            let _ = frame.Close();
        }
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived_token);
        self.discard();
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

/// When Windows handed over each picture of `target` during `length`, in 100 ns units, with
/// `interval` as the least time it's asked to leave between two. A way to see how pictures
/// arrive on a given screen.
pub fn delivery_times(
    target: CaptureTarget,
    interval: std::time::Duration,
    length: std::time::Duration,
) -> Result<Vec<i64>> {
    let _runtime = crate::Runtime::start()?;
    let gpu = crate::d3d::Gpu::new()?;
    let capture = ScreenCapture::new(&gpu.winrt, target, true)?;
    if session_has("MinUpdateInterval")? {
        let duration = (interval.as_nanos() / 100) as i64;
        capture
            .session
            .SetMinUpdateInterval(TimeSpan { duration })?;
    }
    let started = std::time::Instant::now();
    let mut times = Vec::new();
    while started.elapsed() < length {
        let mut waiting = capture.waiting.lock().unwrap_or_else(|e| e.into_inner());
        for (time, frame) in waiting.drain(..) {
            times.push(time);
            frame.Close()?;
        }
        drop(waiting);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(times)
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
    let mut capture = ScreenCapture::new(&gpu.winrt, target, true)?;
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
