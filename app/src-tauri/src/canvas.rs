//! What the windows that float over a game have in common: how they're made, how they're drawn
//! and which screen they belong on.
//!
//! They're native windows drawn by the graphics card and put on screen by the desktop
//! compositor. Nothing is injected into the game.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINE_JOIN_ROUND, D2D1_MAP_OPTIONS_READ, D2D1_STROKE_STYLE_PROPERTIES1,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext,
    ID2D1Factory1, ID2D1PathGeometry1, ID2D1SolidColorBrush, ID2D1StrokeStyle1,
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
    DWRITE_FONT_WEIGHT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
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
    CreateWindowExW, GetForegroundWindow, RegisterClassW, SetWindowDisplayAffinity,
    WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WNDPROC, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::settings::Corner;

// The app's palette.
pub const INK: (f32, f32, f32) = (0.090, 0.075, 0.110);
pub const BONE: (f32, f32, f32) = (0.925, 0.902, 0.863);
pub const DIM: (f32, f32, f32) = (0.647, 0.608, 0.690);
pub const AMBER: (f32, f32, f32) = (0.949, 0.702, 0.239);
pub const CORAL: (f32, f32, f32) = (1.0, 0.353, 0.310);

/// Makes a hidden window that floats over everything, lets clicks through and is left out of
/// recordings. Its messages go to `proc`.
pub unsafe fn window(class: PCWSTR, proc: WNDPROC) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: proc,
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
            w!("Crystoleum"),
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

/// Everything that draws into one of these windows. Made again if the graphics card is reset.
pub struct Graphics {
    swap_chain: IDXGISwapChain1,
    pub context: ID2D1DeviceContext,
    composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    write: IDWriteFactory,
    factory: ID2D1Factory1,
    /// Lines with round ends.
    pub round: ID2D1StrokeStyle1,
    size: (u32, u32),
}

impl Graphics {
    pub unsafe fn new(hwnd: HWND, size: (u32, u32)) -> Result<Self> {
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
                round: factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES1 {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        ..Default::default()
                    },
                    None,
                )?,
                factory,
                size,
            })
        }
    }

    pub unsafe fn resize(&mut self, size: (u32, u32)) -> Result<()> {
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
    pub unsafe fn line(
        &self,
        text: &[u16],
        weight: DWRITE_FONT_WEIGHT,
        size: f32,
        max_width: f32,
    ) -> Result<(IDWriteTextLayout, f32)> {
        unsafe {
            let format: IDWriteTextFormat = self.write.CreateTextFormat(
                w!("Segoe UI Variable Display"),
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

    /// Part of a circle around `centre`, clockwise from the top: `sweep` of the way round.
    pub unsafe fn arc(
        &self,
        centre: Vector2,
        radius: f32,
        sweep: f32,
    ) -> Result<ID2D1PathGeometry1> {
        unsafe {
            let angle = sweep * std::f32::consts::TAU;
            let geometry = self.factory.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.BeginFigure(
                Vector2 {
                    x: centre.x,
                    y: centre.y - radius,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 {
                    x: centre.x + radius * angle.sin(),
                    y: centre.y - radius * angle.cos(),
                },
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            Ok(geometry)
        }
    }

    pub unsafe fn brush(&self, (r, g, b): (f32, f32, f32), a: f32) -> Result<ID2D1SolidColorBrush> {
        unsafe {
            self.context
                .CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)
        }
    }

    /// Draws one frame through `paint` and puts it on screen.
    pub unsafe fn frame(&self, paint: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe { self.frame_read(false, paint) }.map(drop)
    }

    /// Like `frame`. With `read`, also returns the frame's pixels, BGRA with the colours
    /// multiplied by their alpha, for showing it somewhere a window can't be.
    pub unsafe fn frame_read(
        &self,
        read: bool,
        paint: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<Option<Vec<u8>>> {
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
            let pixels = if read {
                Some(self.pixels(&bitmap)?)
            } else {
                None
            };
            self.swap_chain.Present(0, DXGI_PRESENT(0)).ok()?;
            Ok(pixels)
        }
    }

    /// The pixels of a bitmap that was drawn to, row by row.
    unsafe fn pixels(&self, drawn: &ID2D1Bitmap1) -> Result<Vec<u8>> {
        unsafe {
            let (width, height) = self.size;
            // What's drawn to lives on the graphics card; a copy of it can be read.
            let copy = self.context.CreateBitmap(
                D2D_SIZE_U { width, height },
                None,
                0,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                },
            )?;
            copy.CopyFromBitmap(None, drawn, None)?;
            let mapped = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = width as usize * 4;
            let mut pixels = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                let line = mapped.bits.add(y * mapped.pitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(line, row));
            }
            copy.Unmap()?;
            Ok(pixels)
        }
    }
}

/// The whole of the screen the game or program in front is on, and its scaling.
pub fn front_screen() -> (RECT, f32) {
    unsafe { screen(Corner::TopRight) }
}

/// The screen the game or program in front is on, and its scaling.
pub unsafe fn screen(corner: Corner) -> (RECT, f32) {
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
