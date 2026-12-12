//! cargo run --release -p crystoleum-vklayer --example motion -- [seconds] [stops]
//!
//! Covers the main screen with a white bar that crosses it at a steady 3600 pixels a second,
//! drawn the way a game draws: a new frame every 2.5 to 3.3 ms (300 to 400 a second, never
//! the same twice), each showing where the bar is at that moment. In a recording of it, how
//! far the bar moved between two frames says how much time really lies between them.
//!
//! With `stops`, the bar stands still for two seconds after every two seconds of moving, and
//! nothing is drawn meanwhile: a screen that stops changing and starts again without warning.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, FillRect, GdiFlush, GetDC, ReleaseDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetSystemMetrics, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE, SetProcessDPIAware,
    ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Result, w};

const SPEED: f64 = 3600.0;
const BAR: i32 = 300;

unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

fn main() -> Result<()> {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10.0);
    let stops = std::env::args().nth(2).is_some();
    unsafe {
        let _ = SetProcessDPIAware();
        let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let class = w!("CrystoleumMotionTest");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: class,
            hbrBackground: CreateSolidBrush(COLORREF(0)),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!("Motion test"),
            WS_POPUP,
            0,
            0,
            width,
            height,
            None,
            None,
            None,
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let dc = GetDC(Some(hwnd));
        let (black, white) = (
            CreateSolidBrush(COLORREF(0)),
            CreateSolidBrush(COLORREF(0xffffff)),
        );
        let rect = |left: i32| RECT {
            left,
            top: 0,
            right: left + BAR,
            bottom: height,
        };

        let started = Instant::now();
        let mut next = started;
        let mut seed = 0x2545f491u32;
        let mut last = 0;
        // How long the bar has been moving, which with stops is less than how long it's been.
        let mut moved = 0.0;
        let mut before = started;
        while started.elapsed().as_secs_f64() < seconds {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            let now = Instant::now();
            let still = stops && started.elapsed().as_secs() % 4 >= 2;
            if !still {
                moved += (now - before).as_secs_f64();
            }
            before = now;
            if still {
                std::thread::sleep(Duration::from_millis(1));
                next = Instant::now();
                continue;
            }
            let at = (moved * SPEED) as i64;
            let left = (at % (width + BAR) as i64) as i32 - BAR;
            FillRect(dc, &rect(last), black);
            FillRect(dc, &rect(left), white);
            let _ = GdiFlush();
            last = left;

            // Between 2.5 and 3.33 ms to the next frame, never settled on one length.
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            next += Duration::from_micros(2500 + (seed % 833) as u64);
            while Instant::now() < next {
                std::hint::spin_loop();
            }
        }
        ReleaseDC(Some(hwnd), dc);
    }
    Ok(())
}
