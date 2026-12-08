//! cargo run --release -p crystoleum-hook --example target -- [seconds]
//!
//! Stands in for a game: a Direct3D 11 window that redraws every frame and says once a second
//! whether it is still the window in front.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDeviceAndSwapChain, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WNDCLASSW, WS_POPUP,
};
use windows::core::{Result, w};

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn main() -> Result<()> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("CrystoleumHookTarget"),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("CrystoleumHookTarget"),
            w!("Hook target"),
            WS_POPUP,
            200,
            200,
            960,
            540,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);

        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: 960,
                Height: 540,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };
        let (mut swap_chain, mut device, mut context) = (None, None, None);
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap_chain),
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (swap_chain, device, context) =
            (swap_chain.unwrap(), device.unwrap(), context.unwrap());
        let frame: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
        let mut view = None;
        device.CreateRenderTargetView(&frame, None, Some(&mut view))?;
        let view = view.unwrap();

        println!("pid {}", std::process::id());
        let started = Instant::now();
        let mut said = 0;
        while started.elapsed() < Duration::from_secs(seconds) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let t = started.elapsed().as_secs_f32();
            context.ClearRenderTargetView(&view, &[0.1, 0.2 + 0.1 * t.sin(), 0.35, 1.0]);
            let _ = swap_chain.Present(1, DXGI_PRESENT(0));
            if started.elapsed().as_secs() > said {
                said = started.elapsed().as_secs();
                println!(
                    "second {said}: in front = {}",
                    GetForegroundWindow() == hwnd
                );
            }
        }
    }
    Ok(())
}
