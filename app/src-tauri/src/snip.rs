//! Picking part of the screen, like Snipping Tool: the screen freezes and dims, and the
//! rectangle dragged over it is cut out of the frozen picture.
//!
//! It's a native window drawn by Direct2D, so it's up the moment the shortcut is pressed. It's
//! kept out of screen capture, so a recording or instant replay shows the real screen meanwhile.

use std::cell::RefCell;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use crystoleum_engine::Image;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IDC_CROSS,
    LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOW, SetForegroundWindow,
    SetWindowDisplayAffinity, ShowWindow, TranslateMessage, WA_INACTIVE, WDA_EXCLUDEFROMCAPTURE,
    WM_ACTIVATE, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

/// One snip at a time: the shortcut does nothing while one is open.
static OPEN: AtomicBool = AtomicBool::new(false);
/// The window of the open snip, for `dismiss`.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Dismisses the open snip. Returns whether there was one.
pub fn dismiss() -> bool {
    let hwnd = WINDOW.load(Ordering::Acquire);
    hwnd != 0
        && unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

thread_local! {
    static SNIP: RefCell<Option<Snip>> = const { RefCell::new(None) };
}

/// Shows `image`, a picture of the monitor at `bounds` (left, top, width, height in desktop
/// pixels), over that monitor and waits for a rectangle to be dragged on it. Returns that part
/// of the picture, or `None` if the snip was dismissed or one is already open. Blocks until then.
pub fn select(image: Image, bounds: (i32, i32, u32, u32)) -> Result<Option<Image>> {
    if OPEN.swap(true, Ordering::AcqRel) {
        return Ok(None);
    }
    struct Closed;
    impl Drop for Closed {
        fn drop(&mut self) {
            WINDOW.store(0, Ordering::Release);
            OPEN.store(false, Ordering::Release);
        }
    }
    let _closed = Closed;

    unsafe {
        let hwnd = create(bounds)?;
        let snip = Snip {
            factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
            write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            image,
            size: (bounds.2, bounds.3),
            scale: GetDpiForWindow(hwnd).max(96) as f32 / 96.0,
            drawing: None,
            from: None,
            to: (0, 0),
            picked: None,
        };
        SNIP.with_borrow_mut(|slot| *slot = Some(snip));

        // A recording keeps showing the real screen, not the frozen one.
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        // Windows only allows this when the app is in front already. Esc doesn't depend on it:
        // the keyboard hook dismisses the snip.
        let _ = SetForegroundWindow(hwnd);
        WINDOW.store(hwnd.0 as isize, Ordering::Release);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.store(0, Ordering::Release);
        let snip = SNIP.with_borrow_mut(Option::take);
        let _ = DestroyWindow(hwnd);
        Ok(snip.and_then(|snip| {
            let area = snip.picked.flatten()?;
            Some(snip.image.crop(area.0, area.1, area.2, area.3))
        }))
    }
}

unsafe fn create(bounds: (i32, i32, u32, u32)) -> Result<HWND> {
    static CLASS: Once = Once::new();
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("CrystoleumSnip");
        let cursor = LoadCursorW(None, IDC_CROSS)?;
        CLASS.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hCursor: cursor,
                lpszClassName: class,
                ..Default::default()
            });
        });
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Snip"),
            WS_POPUP,
            bounds.0,
            bounds.1,
            bounds.2 as i32,
            bounds.3 as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

struct Snip {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    image: Image,
    /// The window's size in pixels.
    size: (u32, u32),
    /// The monitor's scale, for the size of the label.
    scale: f32,
    /// Made on first paint, and again if the graphics card was reset.
    drawing: Option<Drawing>,
    /// Where the drag started and where it is now, in window pixels.
    from: Option<(i32, i32)>,
    to: (i32, i32),
    /// Set once it's over: the part picked as (x, y, width, height) in picture pixels, or `None`
    /// when dismissed.
    picked: Option<Option<(u32, u32, u32, u32)>>,
}

struct Drawing {
    target: ID2D1HwndRenderTarget,
    picture: ID2D1Bitmap,
    shade: ID2D1SolidColorBrush,
    edge: ID2D1SolidColorBrush,
    plate: ID2D1SolidColorBrush,
    ink: ID2D1SolidColorBrush,
}

const fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

impl Snip {
    /// The dragged rectangle in window pixels, as (left, top, right, bottom).
    fn rect(&self) -> Option<(i32, i32, i32, i32)> {
        let (x0, y0) = self.from?;
        let (x1, y1) = self.to;
        let clamp = |v: i32, max: u32| v.clamp(0, max as i32);
        Some((
            clamp(x0.min(x1), self.size.0),
            clamp(y0.min(y1), self.size.1),
            clamp(x0.max(x1), self.size.0),
            clamp(y0.max(y1), self.size.1),
        ))
    }

    /// The dragged rectangle in picture pixels. The window covers the monitor and the picture is
    /// of the monitor, so these normally match one to one.
    fn area(&self) -> Option<(u32, u32, u32, u32)> {
        let (l, t, r, b) = self.rect()?;
        let sx = self.image.width as f64 / self.size.0 as f64;
        let sy = self.image.height as f64 / self.size.1 as f64;
        let x = (l as f64 * sx).round() as u32;
        let y = (t as f64 * sy).round() as u32;
        let width = ((r as f64 * sx).round() as u32).saturating_sub(x);
        let height = ((b as f64 * sy).round() as u32).saturating_sub(y);
        (width >= 2 && height >= 2).then_some((x, y, width, height))
    }

    unsafe fn drawing(&mut self, hwnd: HWND) -> Result<&Drawing> {
        if self.drawing.is_none() {
            self.drawing = Some(unsafe { self.make_drawing(hwnd)? });
        }
        Ok(self.drawing.as_ref().expect("just made"))
    }

    unsafe fn make_drawing(&self, hwnd: HWND) -> Result<Drawing> {
        unsafe {
            let format = D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            };
            // 96 DPI makes one unit one pixel, so the picture is drawn at its own size.
            let target = self.factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: format,
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: self.size.0,
                        height: self.size.1,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                },
            )?;
            let picture = target.CreateBitmap(
                D2D_SIZE_U {
                    width: self.image.width,
                    height: self.image.height,
                },
                Some(self.image.pixels.as_ptr().cast()),
                self.image.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: format,
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )?;
            let brush = |c: D2D1_COLOR_F| target.CreateSolidColorBrush(&c, None);
            Ok(Drawing {
                shade: brush(color(0.0, 0.0, 0.0, 0.45))?,
                // The app's amber.
                edge: brush(color(0.949, 0.702, 0.239, 1.0))?,
                plate: brush(color(0.09, 0.075, 0.11, 0.85))?,
                ink: brush(color(0.925, 0.902, 0.863, 1.0))?,
                target,
                picture,
            })
        }
    }

    unsafe fn paint(&mut self, hwnd: HWND) -> Result<()> {
        unsafe {
            let rect = self.rect();
            let area = self.area();
            let (w, h) = (self.size.0 as f32, self.size.1 as f32);
            let scale = self.scale;
            let label: Option<Vec<u16>> = area.map(|(_, _, width, height)| {
                format!("{width} \u{00d7} {height}")
                    .encode_utf16()
                    .collect()
            });
            let layout = match &label {
                Some(text) => {
                    let format = self.write.CreateTextFormat(
                        w!("Segoe UI Variable Display"),
                        None,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        13.0 * scale,
                        w!(""),
                    )?;
                    Some(self.write.CreateTextLayout(text, &format, w, h)?)
                }
                None => None,
            };

            let d = self.drawing(hwnd)?;
            let t = &d.target;
            t.BeginDraw();
            let full = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w,
                bottom: h,
            };
            t.DrawBitmap(
                &d.picture,
                Some(&full),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            match rect {
                Some((l, top, r, b)) if area.is_some() => {
                    let (l, top, r, b) = (l as f32, top as f32, r as f32, b as f32);
                    // Everything but the picked part stays dim.
                    for side in [
                        (0.0, 0.0, w, top),
                        (0.0, b, w, h),
                        (0.0, top, l, b),
                        (r, top, w, b),
                    ] {
                        t.FillRectangle(
                            &D2D_RECT_F {
                                left: side.0,
                                top: side.1,
                                right: side.2,
                                bottom: side.3,
                            },
                            &d.shade,
                        );
                    }
                    t.DrawRectangle(
                        &D2D_RECT_F {
                            left: l + 0.5,
                            top: top + 0.5,
                            right: r - 0.5,
                            bottom: b - 0.5,
                        },
                        &d.edge,
                        1.0,
                        None,
                    );
                    if let Some(layout) = &layout {
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        layout.GetMetrics(&mut metrics)?;
                        let pad = (8.0 * scale, 4.0 * scale);
                        let plate = (metrics.width + pad.0 * 2.0, metrics.height + pad.1 * 2.0);
                        // Above the picked part, or inside it at the top of the screen.
                        let gap = 6.0 * scale;
                        let y = if top - plate.1 - gap >= 0.0 {
                            top - plate.1 - gap
                        } else {
                            top + gap
                        };
                        let x = l.min(w - plate.0).max(0.0);
                        t.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: x,
                                    top: y,
                                    right: x + plate.0,
                                    bottom: y + plate.1,
                                },
                                radiusX: 4.0 * scale,
                                radiusY: 4.0 * scale,
                            },
                            &d.plate,
                        );
                        t.DrawTextLayout(
                            Vector2 {
                                x: x + pad.0,
                                y: y + pad.1,
                            },
                            layout,
                            &d.ink,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
                _ => t.FillRectangle(&full, &d.shade),
            }
            match t.EndDraw(None, None) {
                Err(e) if e.code() == D2DERR_RECREATE_TARGET => {
                    // The graphics card was reset: everything is made again on the next paint.
                    self.drawing = None;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    Ok(())
                }
                other => other,
            }
        }
    }
}

/// Ends the snip with `picked`, or as dismissed with `None`.
fn finish(picked: Option<(u32, u32, u32, u32)>) {
    SNIP.with_borrow_mut(|snip| {
        if let Some(snip) = snip
            && snip.picked.is_none()
        {
            snip.picked = Some(picked);
            unsafe { PostQuitMessage(0) };
        }
    });
}

fn point(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

// Nothing here holds the state while calling something that could send this window another
// message, so it's never borrowed twice.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            // Everything is painted over; nothing needs clearing first.
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut paint);
                let failed = SNIP.with_borrow_mut(|snip| {
                    snip.as_mut().is_some_and(|snip| snip.paint(hwnd).is_err())
                });
                let _ = EndPaint(hwnd, &paint);
                if failed {
                    finish(None);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let at = point(lparam);
                SNIP.with_borrow_mut(|snip| {
                    if let Some(snip) = snip {
                        snip.from = Some(at);
                        snip.to = at;
                    }
                });
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let moved = SNIP.with_borrow_mut(|snip| match snip {
                    Some(snip) if snip.from.is_some() => {
                        snip.to = point(lparam);
                        true
                    }
                    _ => false,
                });
                if moved {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let area = SNIP.with_borrow_mut(|snip| {
                    let snip = snip.as_mut()?;
                    snip.from?;
                    snip.to = point(lparam);
                    let area = snip.area();
                    // A click without a drag starts over.
                    if area.is_none() {
                        snip.from = None;
                    }
                    Some(area)
                });
                let _ = ReleaseCapture();
                match area {
                    Some(Some(area)) => finish(Some(area)),
                    _ => {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_RBUTTONUP | WM_CLOSE => {
                finish(None);
                LRESULT(0)
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
                finish(None);
                LRESULT(0)
            }
            // Switching to another window, or a click on another monitor, dismisses it.
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                finish(None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
