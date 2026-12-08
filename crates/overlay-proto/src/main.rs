//! Overlay feasibility test. Shows a small always-on-top, click-through badge in the top-right
//! corner without injecting into anything, to find out which games and fullscreen modes a plain
//! window can draw over.
//!
//! crystoleum-overlay-proto [--seconds N] [--capturable]
//!
//! Ctrl+Alt+O hides and shows the badge. By default the badge is excluded from screen capture,
//! the way the real overlay should be; --capturable turns that off.

use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    Ellipse, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, MSG, PostQuitMessage,
    RegisterClassW, SM_CXSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowPos,
    ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_DESTROY, WM_HOTKEY, WM_PAINT, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};

const WIDTH: i32 = 300;
const HEIGHT: i32 = 56;
const MARGIN: i32 = 24;

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static LIFETIME: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds = args
        .windows(2)
        .find(|w| w[0] == "--seconds")
        .and_then(|w| w[1].parse().ok());
    let capturable = args.iter().any(|a| a == "--capturable");
    START.get_or_init(Instant::now);
    LIFETIME.get_or_init(|| seconds);

    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("CrystoleumOverlayProto");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });

        // Layered + transparent: clicks fall through to the game. No-activate + tool window: it
        // never takes focus and has no taskbar button, so the game isn't minimized or tabbed out.
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!("Crystoleum overlay test"),
            WS_POPUP,
            GetSystemMetrics(SM_CXSCREEN) - WIDTH - MARGIN,
            MARGIN,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 230, LWA_ALPHA)?;
        if !capturable {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 100, None);
        RegisterHotKey(
            Some(hwnd),
            1,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            'O' as u32,
        )?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                let elapsed = START.get().map_or(0, |s| s.elapsed().as_secs());
                if LIFETIME
                    .get()
                    .copied()
                    .flatten()
                    .is_some_and(|max| elapsed >= max)
                {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                // A game going fullscreen can end up above us; put the badge back on top.
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_HOTKEY => {
                let show = !IsWindowVisible(hwnd).as_bool();
                let _ = ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);

        let background = CreateSolidBrush(COLORREF(0x00201a18));
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: 0,
                right: WIDTH,
                bottom: HEIGHT,
            },
            background,
        );
        let _ = DeleteObject(background.into());

        // A blinking dot and a running counter show the window is still being repainted.
        let elapsed = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
        let dot = CreateSolidBrush(COLORREF(if ((elapsed * 2.0) as u64).is_multiple_of(2) {
            0x003c3ce6
        } else {
            0x00303060
        }));
        let previous = SelectObject(hdc, dot.into());
        let _ = Ellipse(hdc, 16, 18, 36, 38);
        SelectObject(hdc, previous);
        let _ = DeleteObject(dot.into());

        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00f0f0f0));
        let mut text: Vec<u16> = format!("CRYSTOLEUM overlay test  {elapsed:.1}s")
            .encode_utf16()
            .collect();
        let mut area = RECT {
            left: 50,
            top: 0,
            right: WIDTH - 8,
            bottom: HEIGHT,
        };
        DrawTextW(
            hdc,
            &mut text,
            &mut area,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        let _ = EndPaint(hwnd, &ps);
    }
}
