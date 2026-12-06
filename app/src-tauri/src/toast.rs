//! A small on-screen confirmation ("Saved 2:00") that shows over games without taking focus.
//!
//! It's a plain native window rather than a webview so that it appears instantly and costs
//! nothing while hidden. Nothing is injected into the game. The window is excluded from screen
//! capture so it never ends up in a recording.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;

use windows::core::{w, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW,
    Ellipse, EndPaint, FillRect, GetDC, InvalidateRect, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, SetWindowRgn, CLEARTYPE_QUALITY, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT,
    DT_SINGLELINE, DT_VCENTER, FW_MEDIUM, HFONT, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics,
    IsWindowVisible, KillTimer, PostMessageW, RegisterClassW, SetLayeredWindowAttributes, SetTimer,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, HWND_TOPMOST, LWA_ALPHA, MSG, SM_CXSCREEN,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_PAINT, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

const SHOW: u32 = WM_APP;
const REFRESH: u32 = WM_APP + 1;
const INDICATOR_SIZE: i32 = 26;
const HEIGHT: i32 = 44;
const MARGIN: i32 = 24;
const PADDING: i32 = 16;
const DOT: i32 = 10;
const VISIBLE_MS: u32 = 2600;

// Colors are 0x00BBGGRR. They match the app's palette.
const BACKGROUND: COLORREF = COLORREF(0x002b1c22);
const TEXT: COLORREF = COLORREF(0x00dce6ec);
const AMBER: COLORREF = COLORREF(0x003db3f2);
const CORAL: COLORREF = COLORREF(0x004f5aff);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    /// Recording state and failures.
    Alert,
}

struct Content {
    text: Vec<u16>,
    tone: Tone,
}

static CONTENT: Mutex<Option<Content>> = Mutex::new(None);
static RECORDING: AtomicBool = AtomicBool::new(false);
/// The window is currently showing the recording dot rather than a message.
static INDICATOR: AtomicBool = AtomicBool::new(false);

/// Handle to the toast window, which lives on its own thread.
#[derive(Clone, Copy)]
pub struct Toast(isize);

impl Toast {
    /// Creates the (hidden) window and its message loop.
    pub fn start() -> Result<Self> {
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

    /// While recording, a small red dot stays in the corner between messages.
    pub fn set_recording(self, recording: bool) {
        RECORDING.store(recording, Ordering::Relaxed);
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), REFRESH, WPARAM(0), LPARAM(0)) };
    }

    pub fn show(self, text: &str, tone: Tone) {
        *CONTENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Content {
            text: text.encode_utf16().collect(),
            tone,
        });
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), SHOW, WPARAM(0), LPARAM(0)) };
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
        // Layered + transparent: clicks fall through. No-activate + tool window: it never takes
        // focus from the game and has no taskbar button.
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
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
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 242, LWA_ALPHA)?;
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        Ok(hwnd)
    }
}

fn font() -> HFONT {
    unsafe {
        CreateFontW(
            -17,
            0,
            0,
            0,
            FW_MEDIUM.0 as i32,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            SHOW => {
                INDICATOR.store(false, Ordering::Relaxed);
                let width = measure(hwnd);
                let x = GetSystemMetrics(SM_CXSCREEN) - width - MARGIN;
                // The window owns the region after this call.
                SetWindowRgn(
                    hwnd,
                    Some(CreateRoundRectRgn(
                        0,
                        0,
                        width + 1,
                        HEIGHT + 1,
                        HEIGHT,
                        HEIGHT,
                    )),
                    true,
                );
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    MARGIN,
                    width,
                    HEIGHT,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(hwnd), None, true);
                SetTimer(Some(hwnd), 1, VISIBLE_MS, None);
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), 1);
                settle(hwnd);
                LRESULT(0)
            }
            REFRESH => {
                // Only the idle state changes here; a message on screen runs out its own timer.
                if INDICATOR.load(Ordering::Relaxed) || !IsWindowVisible(hwnd).as_bool() {
                    settle(hwnd);
                }
                LRESULT(0)
            }
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// What the window shows between messages: a small red dot while recording, nothing otherwise.
unsafe fn settle(hwnd: HWND) {
    unsafe {
        let recording = RECORDING.load(Ordering::Relaxed);
        INDICATOR.store(recording, Ordering::Relaxed);
        if !recording {
            let _ = ShowWindow(hwnd, SW_HIDE);
            return;
        }
        let x = GetSystemMetrics(SM_CXSCREEN) - INDICATOR_SIZE - MARGIN;
        SetWindowRgn(
            hwnd,
            Some(CreateRoundRectRgn(
                0,
                0,
                INDICATOR_SIZE + 1,
                INDICATOR_SIZE + 1,
                INDICATOR_SIZE,
                INDICATOR_SIZE,
            )),
            true,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            MARGIN,
            INDICATOR_SIZE,
            INDICATOR_SIZE,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

fn text_left() -> i32 {
    PADDING + DOT + 10
}

/// Width the current text needs, including the dot and padding.
unsafe fn measure(hwnd: HWND) -> i32 {
    unsafe {
        let mut content = CONTENT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(content) = content.as_mut() else {
            return 0;
        };
        let hdc = GetDC(Some(hwnd));
        let font = font();
        let previous = SelectObject(hdc, font.into());
        let mut area = RECT::default();
        DrawTextW(
            hdc,
            &mut content.text,
            &mut area,
            DT_CALCRECT | DT_SINGLELINE,
        );
        SelectObject(hdc, previous);
        let _ = DeleteObject(font.into());
        ReleaseDC(Some(hwnd), hdc);
        (text_left() + area.right + PADDING + 4).min(GetSystemMetrics(SM_CXSCREEN) / 2)
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let bounds = ps.rcPaint;

        let background = CreateSolidBrush(BACKGROUND);
        FillRect(hdc, &bounds, background);
        let _ = DeleteObject(background.into());

        if INDICATOR.load(Ordering::Relaxed) {
            let dot = CreateSolidBrush(CORAL);
            let previous = SelectObject(hdc, dot.into());
            let inset = (INDICATOR_SIZE - DOT) / 2;
            let _ = Ellipse(hdc, inset, inset, inset + DOT, inset + DOT);
            SelectObject(hdc, previous);
            let _ = DeleteObject(dot.into());
        } else if let Some(content) = CONTENT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let dot = CreateSolidBrush(if content.tone == Tone::Alert {
                CORAL
            } else {
                AMBER
            });
            let previous = SelectObject(hdc, dot.into());
            let top = (HEIGHT - DOT) / 2;
            let _ = Ellipse(hdc, PADDING, top, PADDING + DOT, top + DOT);
            SelectObject(hdc, previous);
            let _ = DeleteObject(dot.into());

            let font = font();
            let previous = SelectObject(hdc, font.into());
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, TEXT);
            let mut area = RECT {
                left: text_left(),
                top: 0,
                right: bounds.right - PADDING,
                bottom: HEIGHT,
            };
            DrawTextW(
                hdc,
                &mut content.text,
                &mut area,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(hdc, previous);
            let _ = DeleteObject(font.into());
        }
        let _ = EndPaint(hwnd, &ps);
    }
}
