//! Loaded into a game to draw Crystoleum's overlay inside it, so the game never loses focus to
//! a second window. It hooks the call a Direct3D 11 game makes to put a frame on screen and
//! draws on that frame first.
//!
//! It is loaded the ordinary way (`LoadLibrary`) and does nothing to conceal itself.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use minhook::MinHook;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDeviceAndSwapChain, ID3D11Device,
    ID3D11DeviceContext1, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED,
};
use windows::core::{BOOL, HRESULT, Interface, Result, w};

/// Where `IDXGISwapChain::Present` sits in the interface's table of functions.
const PRESENT_SLOT: usize = 8;

/// The game's own `Present`, to call once the overlay is drawn.
static PRESENT: AtomicUsize = AtomicUsize::new(0);

type Present = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;

#[unsafe(no_mangle)]
extern "system" fn DllMain(_module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        // Windows holds a lock while this runs; the real work waits for a thread of its own.
        std::thread::spawn(|| unsafe {
            let _ = install();
        });
    }
    true.into()
}

/// Finds the address of `Present` from a swap chain made just for that, and redirects it.
unsafe fn install() -> Result<()> {
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!(""),
            WS_OVERLAPPED,
            0,
            0,
            8,
            8,
            None,
            None,
            None,
            None,
        )?;
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: 8,
                Height: 8,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: window,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };
        let mut swap_chain = None;
        let made = D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap_chain),
            None,
            None,
            None,
        );
        let address = made.and_then(|()| {
            let swap_chain: IDXGISwapChain = swap_chain.expect("swap chain was made");
            let table = *(swap_chain.as_raw() as *const *const *mut c_void);
            Ok(*table.add(PRESENT_SLOT))
        });
        let _ = DestroyWindow(window);

        let original = MinHook::create_hook(address?, present as *mut c_void)
            .map_err(|_| windows::core::Error::from_hresult(HRESULT(-1)))?;
        PRESENT.store(original as usize, Ordering::SeqCst);
        MinHook::enable_all_hooks().map_err(|_| windows::core::Error::from_hresult(HRESULT(-1)))
    }
}

unsafe extern "system" fn present(swap_chain: *mut c_void, sync: u32, flags: u32) -> HRESULT {
    unsafe {
        let _ = draw(swap_chain);
        let original: Present = std::mem::transmute(PRESENT.load(Ordering::SeqCst));
        original(swap_chain, sync, flags)
    }
}

/// Draws on the frame about to be shown. For now a plain bar, to prove the frame can be reached.
unsafe fn draw(swap_chain: *mut c_void) -> Result<()> {
    unsafe {
        let Some(swap_chain) = IDXGISwapChain::from_raw_borrowed(&swap_chain) else {
            return Ok(());
        };
        // A game on another graphics system has no Direct3D 11 device here; it's left alone.
        let device: ID3D11Device = swap_chain.GetDevice()?;
        let context: ID3D11DeviceContext1 = device.GetImmediateContext()?.cast()?;
        let frame: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
        let mut view = None;
        device.CreateRenderTargetView(&frame, None, Some(&mut view))?;
        let view = view.expect("view was made");
        let bar = RECT {
            left: 48,
            top: 48,
            right: 368,
            bottom: 120,
        };
        context.ClearView(&view, &[0.949, 0.702, 0.239, 1.0], Some(&[bar]));
        Ok(())
    }
}
