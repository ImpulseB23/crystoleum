//! What can be captured: a monitor or a single window.

use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindow, GetWindowLongPtrW, GetWindowTextW,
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
    pub width: u32,
    pub height: u32,
}

/// Connected monitors, primary first, then left to right.
pub fn monitors() -> Vec<MonitorInfo> {
    monitor_handles()
        .into_iter()
        .enumerate()
        .map(|(index, (_, rect, primary))| MonitorInfo {
            index: index as u32,
            width: (rect.right - rect.left) as u32,
            height: (rect.bottom - rect.top) as u32,
            primary,
        })
        .collect()
}

pub(crate) fn monitor_handle(index: u32) -> Option<HMONITOR> {
    let handles = monitor_handles();
    handles
        .get(index as usize)
        .or(handles.first())
        .map(|(handle, _, _)| *handle)
}

fn monitor_handles() -> Vec<(HMONITOR, RECT, bool)> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<(HMONITOR, RECT, bool)>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            list.push((
                monitor,
                info.rcMonitor,
                info.dwFlags & MONITORINFOF_PRIMARY != 0,
            ));
        }
        true.into()
    }

    let mut list: Vec<(HMONITOR, RECT, bool)> = Vec::new();
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize)) };
    list.sort_by_key(|(_, rect, primary)| (!primary, rect.left, rect.top));
    list
}

/// Top-level windows a person would recognise as an app: visible, titled, not tool windows.
pub fn windows() -> Vec<WindowInfo> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<WindowInfo>) };
        if let Some(info) = unsafe { describe(hwnd) } {
            list.push(info);
        }
        true.into()
    }

    let mut list: Vec<WindowInfo> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut list as isize)) };
    list
}

pub fn window_exists(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as _))) }.as_bool()
}

unsafe fn describe(hwnd: HWND) -> Option<WindowInfo> {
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

        let mut title = [0u16; 256];
        let length = GetWindowTextW(hwnd, &mut title);
        if length == 0 {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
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

        Some(WindowInfo {
            hwnd: hwnd.0 as isize,
            pid,
            title: String::from_utf16_lossy(&title[..length as usize]),
            exe: process_name(pid)?,
            width,
            height,
        })
    }
}

fn process_name(pid: u32) -> Option<String> {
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
        let path = String::from_utf16_lossy(&path[..length as usize]);
        Some(path.rsplit(['\\', '/']).next()?.to_string())
    }
}
