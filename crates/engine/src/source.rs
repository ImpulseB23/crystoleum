//! What can be captured: a monitor or a single window.

use std::path::PathBuf;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
    ENUM_REGISTRY_SETTINGS, HDC, HMONITOR, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, GW_OWNER,
    MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureTarget {
    /// Index into `monitors()`; 0 is the primary monitor.
    Monitor(u32),
    /// A window handle from `windows()`.
    Window(isize),
}

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub index: u32,
    /// The resolution the desktop is set to, which a fullscreen game at another resolution
    /// doesn't change.
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    /// File name of the program that owns the window, e.g. `VALORANT.exe`.
    pub exe: String,
    /// Full path of that program.
    pub path: PathBuf,
    /// Index into `monitors()` of the monitor most of the window is on.
    pub monitor: u32,
    /// The window the user is working in.
    pub foreground: bool,
    pub width: u32,
    pub height: u32,
}

/// Connected monitors, primary first, then left to right.
pub fn monitors() -> Vec<MonitorInfo> {
    monitor_list()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| MonitorInfo {
            index: index as u32,
            width: monitor.size.0,
            height: monitor.size.1,
            primary: monitor.primary,
        })
        .collect()
}

pub(crate) fn monitor_handle(index: u32) -> Option<HMONITOR> {
    monitor(index).map(|m| m.handle)
}

pub(crate) fn monitor_size(index: u32) -> Option<(u32, u32)> {
    monitor(index).map(|m| m.size)
}

/// The monitor at `index`, or the primary one if that monitor is gone.
fn monitor(index: u32) -> Option<Monitor> {
    let mut list = monitor_list();
    let index = if (index as usize) < list.len() {
        index as usize
    } else {
        0
    };
    (!list.is_empty()).then(|| list.swap_remove(index))
}

struct Monitor {
    handle: HMONITOR,
    origin: (i32, i32),
    primary: bool,
    size: (u32, u32),
}

fn monitor_list() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
            let rect = info.monitorInfo.rcMonitor;
            let current = (
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            );
            list.push(Monitor {
                handle: monitor,
                origin: (rect.left, rect.top),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                size: desktop_size(&info.szDevice).unwrap_or(current),
            });
        }
        true.into()
    }

    let mut list: Vec<Monitor> = Vec::new();
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize)) };
    list.sort_by_key(|m| (!m.primary, m.origin));
    list
}

/// The resolution saved for a display, as opposed to the one it's showing right now. A game
/// that runs fullscreen at its own resolution only changes the latter, so recordings sized by
/// this keep the desktop's shape and a 4:3 game can be stretched to fill it.
fn desktop_size(device: &[u16; 32]) -> Option<(u32, u32)> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe { EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_REGISTRY_SETTINGS, &mut mode) }
        .as_bool()
        .then_some((mode.dmPelsWidth, mode.dmPelsHeight))
}

/// Top-level windows a person would recognise as an app: visible, titled, not tool windows.
pub fn windows() -> Vec<WindowInfo> {
    struct Scan {
        monitors: Vec<Monitor>,
        foreground: HWND,
        found: Vec<WindowInfo>,
    }
    unsafe extern "system" fn collect(hwnd: HWND, scan: LPARAM) -> BOOL {
        let scan = unsafe { &mut *(scan.0 as *mut Scan) };
        if let Some(info) = unsafe { describe(hwnd, &scan.monitors, scan.foreground) } {
            scan.found.push(info);
        }
        true.into()
    }

    let mut scan = Scan {
        monitors: monitor_list(),
        foreground: unsafe { GetForegroundWindow() },
        found: Vec::new(),
    };
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut scan as isize)) };
    scan.found
}

pub fn window_exists(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as _))) }.as_bool()
}

unsafe fn describe(hwnd: HWND, monitors: &[Monitor], foreground: HWND) -> Option<WindowInfo> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
        {
            return None;
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        // Store apps keep hidden "cloaked" windows around that still report as visible.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }

        // Our own windows are skipped before asking for a title: for a window of this process
        // that sends a message to its thread, which deadlocks if that thread is waiting on us.
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let mut title = [0u16; 256];
        let length = GetWindowTextW(hwnd, &mut title);
        if length == 0 {
            return None;
        }

        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        // A minimized window reports no size; it gets one once it's restored.
        let (width, height) = if IsIconic(hwnd).as_bool() {
            (0, 0)
        } else {
            (client.right as u32, client.bottom as u32)
        };

        let path = process_path(pid)?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        Some(WindowInfo {
            hwnd: hwnd.0 as isize,
            pid,
            title: String::from_utf16_lossy(&title[..length as usize]),
            exe: path.file_name()?.to_string_lossy().into_owned(),
            path,
            monitor: monitors
                .iter()
                .position(|m| m.handle == monitor)
                .unwrap_or(0) as u32,
            foreground: hwnd == foreground,
            width,
            height,
        })
    }
}

fn process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..length as usize]).into())
    }
}
