//! The small confirmation that shows over a game ("Replay saved, 2:00") and the dot that stays
//! in the corner while recording.
//!
//! It's a native window drawn by the graphics card and put on screen by the desktop compositor,
//! so it has soft edges and real transparency, never takes focus and costs nothing while hidden.
//! Nothing is injected into the game. The window is excluded from screen capture so it never
//! ends up in a recording.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1DeviceContext,
    ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    HWND_TOPMOST, KillTimer, MSG, PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetTimer, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, Result, w};
use windows_numerics::Vector2;

use crate::settings::Corner;

const SHOW: u32 = WM_APP;
const REFRESH: u32 = WM_APP + 1;
const FRAME: usize = 1;
const HOLD: usize = 2;

// Sizes are in pixels at 100% scaling.
const MARGIN: f32 = 24.0;
const CARD_HEIGHT: f32 = 60.0;
const CARD_RADIUS: f32 = 14.0;
const MARK: f32 = 26.0;
const PADDING: f32 = 17.0;
const GAP: f32 = 13.0;
const MAX_TEXT: f32 = 380.0;
const INDICATOR: f32 = 28.0;
/// How far the card travels as it comes in and leaves.
const SLIDE: f32 = 18.0;
const IN_MS: f32 = 190.0;
const OUT_MS: f32 = 240.0;
const HOLD_MS: u32 = 2600;

// The app's palette.
const SURFACE: (f32, f32, f32) = (0.133, 0.110, 0.169);
const BONE: (f32, f32, f32) = (0.925, 0.902, 0.863);
const DIM: (f32, f32, f32) = (0.647, 0.608, 0.690);
const AMBER: (f32, f32, f32) = (0.949, 0.702, 0.239);
const CORAL: (f32, f32, f32) = (1.0, 0.353, 0.310);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    /// Recording state and failures.
    Alert,
}

struct Content {
    title: Vec<u16>,
    detail: Vec<u16>,
    tone: Tone,
}

static CONTENT: Mutex<Option<Content>> = Mutex::new(None);
static RECORDING: AtomicBool = AtomicBool::new(false);
static CORNER: AtomicU8 = AtomicU8::new(Corner::TopRight as u8);

/// Handle to the notification window, which lives on its own thread.
#[derive(Clone, Copy)]
pub struct Toast(isize);

impl Toast {
    /// Creates the (hidden) window and its message loop.
    pub fn start(corner: Corner) -> Result<Self> {
        CORNER.store(corner as u8, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("iterum-toast".into())
            .spawn(move || {
                let hwnd = unsafe { create() };
                let _ = tx.send(hwnd.as_ref().map(|h| h.0 as isize).map_err(Clone::clone));
                if hwnd.is_ok() {
                    let mut msg = MSG::default();
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                        unsafe { DispatchMessageW(&msg) };
                    }
                }
            })
            .expect("spawn toast thread");
        rx.recv()
            .expect("toast thread reports its window")
            .map(Self)
    }

    fn post(self, message: u32) {
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), message, WPARAM(0), LPARAM(0)) };
    }

    /// While recording, a small red dot stays in the corner between messages.
    pub fn set_recording(self, recording: bool) {
        RECORDING.store(recording, Ordering::Relaxed);
        self.post(REFRESH);
    }

    /// Which corner of the screen it shows in.
    pub fn set_corner(self, corner: Corner) {
        CORNER.store(corner as u8, Ordering::Relaxed);
        self.post(REFRESH);
    }

    /// Shows `title`, with `detail` under it unless that's empty.
    pub fn show(self, title: &str, detail: &str, tone: Tone) {
        *CONTENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Content {
            title: title.encode_utf16().collect(),
            detail: detail.encode_utf16().collect(),
            tone,
        });
        self.post(SHOW);
    }
}

unsafe fn create() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("IterumToast");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        // No redirection bitmap: the compositor shows what's drawn, with its transparency.
        // Layered + transparent: clicks fall through. No-activate + tool window: it never takes
        // focus from the game and has no taskbar button.
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW,
            class,
            w!("Iterum"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        Ok(hwnd)
    }
}

/// Everything that draws. Made when the first notification shows and again if the graphics
/// card is reset.
struct Graphics {
    swap_chain: IDXGISwapChain1,
    context: ID2D1DeviceContext,
    composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    write: IDWriteFactory,
    size: (u32, u32),
}

impl Graphics {
    unsafe fn new(hwnd: HWND, size: (u32, u32)) -> Result<Self> {
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device: IDXGIDevice = device.expect("device was created").cast()?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(Default::default())?;
            let swap_chain = factory.CreateSwapChainForComposition(
                &device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context = factory
                .CreateDevice(&device)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&device)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            Ok(Self {
                swap_chain,
                context,
                composition,
                _target: target,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                size,
            })
        }
    }

    unsafe fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if size == self.size {
            return Ok(());
        }
        unsafe {
            self.swap_chain.ResizeBuffers(
                0,
                size.0,
                size.1,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
            self.composition.Commit()?;
        }
        self.size = size;
        Ok(())
    }

    /// One line of text, cut short with an ellipsis if it's wider than `max_width`.
    unsafe fn line(
        &self,
        text: &[u16],
        weight: DWRITE_FONT_WEIGHT,
        size: f32,
        max_width: f32,
    ) -> Result<(IDWriteTextLayout, f32)> {
        unsafe {
            let format: IDWriteTextFormat = self.write.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;
            let layout = self
                .write
                .CreateTextLayout(text, &format, max_width, size * 2.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok((layout, metrics.width.min(max_width)))
        }
    }

    unsafe fn brush(&self, (r, g, b): (f32, f32, f32), a: f32) -> Result<ID2D1SolidColorBrush> {
        unsafe {
            self.context
                .CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)
        }
    }

    /// Draws one frame through `paint` and puts it on screen.
    unsafe fn frame(&self, paint: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let bitmap = self.context.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                }),
            )?;
            self.context.SetTarget(&bitmap);
            self.context.BeginDraw();
            self.context.Clear(None);
            let painted = paint(self);
            let drawn = self.context.EndDraw(None, None);
            // The buffer can't be resized or presented while the context still holds it.
            self.context.SetTarget(None);
            painted.and(drawn)?;
            self.swap_chain.Present(0, DXGI_PRESENT(0)).ok()
        }
    }
}

/// A notification laid out for the screen it shows on.
struct Card {
    title: IDWriteTextLayout,
    detail: Option<IDWriteTextLayout>,
    tone: Tone,
    width: f32,
    scale: f32,
}

enum Phase {
    Hidden,
    In(Instant),
    Hold,
    Out(Instant),
    /// The recording dot.
    Dot,
}

struct State {
    graphics: Option<Graphics>,
    card: Option<Card>,
    phase: Phase,
    corner: Corner,
    scale: f32,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            graphics: None,
            card: None,
            phase: Phase::Hidden,
            corner: Corner::TopRight,
            scale: 1.0,
        })
    };
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Moving and showing the window sends it messages while the state is in use below, so
    // only the messages that arrive through the queue may touch the state.
    if !matches!(msg, SHOW | REFRESH | WM_TIMER) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    STATE.with_borrow_mut(|state| unsafe {
        let step = match msg {
            SHOW => state.show(hwnd),
            REFRESH => state.refresh(hwnd),
            WM_TIMER if wparam.0 == FRAME => state.tick(hwnd),
            _ => {
                let _ = KillTimer(Some(hwnd), HOLD);
                state.phase = Phase::Out(Instant::now());
                SetTimer(Some(hwnd), FRAME, 15, None);
                Ok(())
            }
        };
        // A reset graphics card or a changed driver: start over with the next notification.
        if step.is_err() {
            state.graphics = None;
            state.card = None;
            state.phase = Phase::Hidden;
            let _ = KillTimer(Some(hwnd), FRAME);
            let _ = KillTimer(Some(hwnd), HOLD);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    });
    LRESULT(0)
}

/// The whole of the screen the game or program in front is on.
pub fn front_screen() -> RECT {
    unsafe { screen(Corner::TopRight).0 }
}

/// The screen the game or program in front is on, and its scaling.
unsafe fn screen(corner: Corner) -> (RECT, f32) {
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        // At the bottom it stays clear of the taskbar.
        let area = if corner.is_top() {
            info.rcMonitor
        } else {
            info.rcWork
        };
        (area, dpi as f32 / 96.0)
    }
}

impl State {
    /// Sizes the window for `width` x `height` of content and puts it in its corner. The
    /// window is `slide` wider than the content, on the side the content comes in from.
    unsafe fn place(
        &mut self,
        hwnd: HWND,
        area: RECT,
        width: f32,
        height: f32,
        slide: f32,
    ) -> Result<()> {
        let margin = (MARGIN * self.scale) as i32;
        let size = ((width + slide).ceil() as i32, height.ceil() as i32);
        let x = if self.corner.is_left() {
            area.left + margin - slide as i32
        } else {
            area.right - margin - width.ceil() as i32
        };
        let y = if self.corner.is_top() {
            area.top + margin
        } else {
            area.bottom - margin - size.1
        };
        unsafe {
            let pixels = (size.0 as u32, size.1 as u32);
            match &mut self.graphics {
                Some(graphics) => graphics.resize(pixels)?,
                None => self.graphics = Some(Graphics::new(hwnd, pixels)?),
            }
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                size.0,
                size.1,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
    }

    unsafe fn show(&mut self, hwnd: HWND) -> Result<()> {
        let Some(content) = CONTENT.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return Ok(());
        };
        unsafe {
            self.corner = Corner::from_u8(CORNER.load(Ordering::Relaxed));
            let (area, scale) = screen(self.corner);
            self.scale = scale;
            // Text is measured before the window has its size, so the graphics have to exist.
            if self.graphics.is_none() {
                self.graphics = Some(Graphics::new(hwnd, (1, 1))?);
            }
            let graphics = self.graphics.as_ref().expect("graphics were just made");
            let max = MAX_TEXT * scale;
            let (title, title_width) = graphics.line(
                &content.title,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                15.0 * scale,
                max,
            )?;
            let detail = if content.detail.is_empty() {
                None
            } else {
                Some(graphics.line(
                    &content.detail,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    13.0 * scale,
                    max,
                )?)
            };
            let text_width = detail
                .as_ref()
                .map_or(title_width, |(_, width)| width.max(title_width));
            let width = ((PADDING + MARK + GAP + PADDING + 3.0) * scale + text_width).ceil();
            self.card = Some(Card {
                title,
                detail: detail.map(|(layout, _)| layout),
                tone: content.tone,
                width,
                scale,
            });
            self.place(hwnd, area, width, CARD_HEIGHT * scale, SLIDE * scale)?;

            let _ = KillTimer(Some(hwnd), HOLD);
            // A card already on screen changes in place instead of coming in again.
            if matches!(self.phase, Phase::Hold | Phase::In(_)) {
                self.phase = Phase::Hold;
                let _ = KillTimer(Some(hwnd), FRAME);
                SetTimer(Some(hwnd), HOLD, HOLD_MS, None);
                self.draw_card(1.0)
            } else {
                self.phase = Phase::In(Instant::now());
                SetTimer(Some(hwnd), FRAME, 15, None);
                self.draw_card(0.0)
            }
        }
    }

    unsafe fn tick(&mut self, hwnd: HWND) -> Result<()> {
        unsafe {
            match self.phase {
                Phase::In(since) => {
                    let t = (since.elapsed().as_secs_f32() * 1000.0 / IN_MS).min(1.0);
                    if t >= 1.0 {
                        self.phase = Phase::Hold;
                        let _ = KillTimer(Some(hwnd), FRAME);
                        SetTimer(Some(hwnd), HOLD, HOLD_MS, None);
                    }
                    self.draw_card(1.0 - (1.0 - t).powi(3))
                }
                Phase::Out(since) => {
                    let t = (since.elapsed().as_secs_f32() * 1000.0 / OUT_MS).min(1.0);
                    if t >= 1.0 {
                        let _ = KillTimer(Some(hwnd), FRAME);
                        self.card = None;
                        return self.settle(hwnd);
                    }
                    self.draw_card(1.0 - t.powi(3))
                }
                _ => {
                    let _ = KillTimer(Some(hwnd), FRAME);
                    Ok(())
                }
            }
        }
    }

    /// The recording state or the corner changed. A card on screen runs out its own time.
    unsafe fn refresh(&mut self, hwnd: HWND) -> Result<()> {
        if matches!(self.phase, Phase::Hidden | Phase::Dot) {
            unsafe { self.settle(hwnd) }
        } else {
            Ok(())
        }
    }

    /// What shows between notifications: a small red dot while recording, nothing otherwise.
    unsafe fn settle(&mut self, hwnd: HWND) -> Result<()> {
        unsafe {
            if !RECORDING.load(Ordering::Relaxed) {
                self.phase = Phase::Hidden;
                let _ = ShowWindow(hwnd, SW_HIDE);
                return Ok(());
            }
            self.corner = Corner::from_u8(CORNER.load(Ordering::Relaxed));
            let (area, scale) = screen(self.corner);
            self.scale = scale;
            let size = INDICATOR * scale;
            self.place(hwnd, area, size, size, 0.0)?;
            self.phase = Phase::Dot;
            let graphics = self.graphics.as_ref().expect("place made the graphics");
            graphics.frame(|g| {
                let centre = Vector2 {
                    x: size / 2.0,
                    y: size / 2.0,
                };
                let circle = |radius: f32| D2D1_ELLIPSE {
                    point: centre,
                    radiusX: radius,
                    radiusY: radius,
                };
                g.context
                    .FillEllipse(&circle(size / 2.0), &g.brush(SURFACE, 0.92)?);
                g.context
                    .FillEllipse(&circle(5.0 * scale), &g.brush(CORAL, 1.0)?);
                Ok(())
            })
        }
    }

    /// Draws the card `shown` of the way in: 0 is just off its place and clear, 1 is settled.
    unsafe fn draw_card(&self, shown: f32) -> Result<()> {
        let (Some(graphics), Some(card)) = (&self.graphics, &self.card) else {
            return Ok(());
        };
        let s = card.scale;
        let slide = SLIDE * s;
        // It comes in from the edge of the screen it sits against.
        let left = if self.corner.is_left() {
            slide * shown
        } else {
            slide * (1.0 - shown)
        };
        unsafe {
            graphics.frame(|g| {
                let height = CARD_HEIGHT * s;
                let shape = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: left + 0.5,
                        top: 0.5,
                        right: left + card.width - 0.5,
                        bottom: height - 0.5,
                    },
                    radiusX: CARD_RADIUS * s,
                    radiusY: CARD_RADIUS * s,
                };
                g.context
                    .FillRoundedRectangle(&shape, &g.brush(SURFACE, 0.94 * shown)?);
                g.context.DrawRoundedRectangle(
                    &shape,
                    &g.brush((1.0, 1.0, 1.0), 0.09 * shown)?,
                    1.0,
                    None,
                );

                // The app's mark: a ring with a dot in it, red for recording and failures.
                let colour = if card.tone == Tone::Alert {
                    CORAL
                } else {
                    AMBER
                };
                let centre = Vector2 {
                    x: left + (PADDING + MARK / 2.0) * s,
                    y: height / 2.0,
                };
                let circle = |radius: f32| D2D1_ELLIPSE {
                    point: centre,
                    radiusX: radius,
                    radiusY: radius,
                };
                g.context.DrawEllipse(
                    &circle((MARK / 2.0 - 1.0) * s),
                    &g.brush(colour, 0.45 * shown)?,
                    2.0 * s,
                    None,
                );
                g.context
                    .FillEllipse(&circle(4.5 * s), &g.brush(colour, shown)?);

                let x = left + (PADDING + MARK + GAP) * s;
                let title_top = if card.detail.is_some() { 10.5 } else { 19.5 } * s;
                g.context.DrawTextLayout(
                    Vector2 { x, y: title_top },
                    &card.title,
                    &g.brush(BONE, shown)?,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if let Some(detail) = &card.detail {
                    g.context.DrawTextLayout(
                        Vector2 { x, y: 31.5 * s },
                        detail,
                        &g.brush(DIM, shown)?,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                Ok(())
            })
        }
    }
}
