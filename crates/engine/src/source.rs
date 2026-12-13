//! What can be captured: a monitor or a single window.

use std::path::PathBuf;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HWND, LPARAM, POINT, RECT, STILL_ACTIVE,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_REGISTRY_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClientRect, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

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
    /// The model name the monitor reports, e.g. `MAG274QRF`. Built-in panels often have none.
    pub name: Option<String>,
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
    /// The window covers its whole monitor, the way a game in fullscreen or borderless does.
    pub fullscreen: bool,
    pub width: u32,
    pub height: u32,
}

/// Connected monitors, primary first, then left to right.
pub fn monitors() -> Vec<MonitorInfo> {
    let names = monitor_names();
    monitor_list()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| MonitorInfo {
            index: index as u32,
            name: names
                .iter()
                .find(|(device, _)| *device == monitor.device)
                .map(|(_, name)| name.clone()),
            width: monitor.size.0,
            height: monitor.size.1,
            primary: monitor.primary,
        })
        .collect()
}

/// The monitor a point on the desktop is on: its index and its bounds as (left, top, width,
/// height) in desktop pixels.
pub fn monitor_at(x: i32, y: i32) -> Option<(u32, (i32, i32, u32, u32))> {
    let handle = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let list = monitor_list();
    let index = list.iter().position(|m| m.handle == handle)?;
    let m = &list[index];
    Some((
        index as u32,
        (m.origin.0, m.origin.1, m.bounds.0, m.bounds.1),
    ))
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
    /// GDI name of the display, `\\.\DISPLAY1`.
    device: [u16; 32],
    origin: (i32, i32),
    primary: bool,
    size: (u32, u32),
    /// Width and height of the area it covers on the desktop.
    bounds: (u32, u32),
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
                device: info.szDevice,
                origin: (rect.left, rect.top),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                size: desktop_size(&info.szDevice).unwrap_or(current),
                bounds: current,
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

/// Model names of the connected monitors, by the GDI name of the display each one shows.
fn monitor_names() -> Vec<([u16; 32], String)> {
    unsafe {
        let (mut path_count, mut mode_count) = (0, 0);
        let sized =
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count);
        if sized != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let queried = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        );
        // Fails if a monitor was plugged in between the two calls; the names are just left out.
        if queried != ERROR_SUCCESS {
            return Vec::new();
        }
        paths.truncate(path_count as usize);

        paths
            .iter()
            .filter_map(|path| {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                        size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                        adapterId: path.sourceInfo.adapterId,
                        id: path.sourceInfo.id,
                    },
                    ..Default::default()
                };
                let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                        size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                        adapterId: path.targetInfo.adapterId,
                        id: path.targetInfo.id,
                    },
                    ..Default::default()
                };
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                    || DisplayConfigGetDeviceInfo(&mut target.header) != 0
                {
                    return None;
                }
                let name = &target.monitorFriendlyDeviceName;
                let length = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                (length > 0).then(|| {
                    (
                        source.viewGdiDeviceName,
                        String::from_utf16_lossy(&name[..length]),
                    )
                })
            })
            .collect()
    }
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

/// Whether the window in front belongs to this program. `windows` leaves our own windows out,
/// so this is how a caller tells "we are in front" from "nothing listed is in front".
pub fn own_window_in_front() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == GetCurrentProcessId()
    }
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
        let mut outer = RECT::default();
        let _ = GetWindowRect(hwnd, &mut outer);
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut screen);
        let screen = screen.rcMonitor;
        let fullscreen = width > 0
            && outer.left <= screen.left
            && outer.top <= screen.top
            && outer.right >= screen.right
            && outer.bottom >= screen.bottom;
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
            fullscreen,
            width,
            height,
        })
    }
}

/// The process to capture for a program named by its file name: the one the others of that
/// name were started by, since apps like Discord and browsers run as a tree of processes.
pub(crate) fn program_root(exe: &str) -> Option<u32> {
    let mut same: Vec<(u32, u32)> = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more.is_ok() {
            let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            if name.eq_ignore_ascii_case(exe) {
                same.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    same.iter()
        .find(|(_, parent)| !same.iter().any(|(pid, _)| pid == parent))
        .or(same.first())
        .map(|(pid, _)| *pid)
}

/// Whether a process is still running. One that won't say counts as running.
pub(crate) fn running(pid: u32) -> bool {
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process) => process,
            Err(e) => return e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        };
        let mut code = 0;
        let asked = GetExitCodeProcess(process, &mut code);
        let _ = CloseHandle(process);
        asked.is_err() || code == STILL_ACTIVE.0 as u32
    }
}

/// File name of the program behind a process id.
pub(crate) fn program_name(pid: u32) -> Option<String> {
    let path = process_path(pid)?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// The description in a program's file, which is the name Task Manager shows for it.
pub(crate) fn program_title(pid: u32) -> Option<String> {
    let path = HSTRING::from(process_path(pid)?.as_path());
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut info = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, info.as_mut_ptr().cast()).ok()?;
        let value = |block: &HSTRING| {
            let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
            VerQueryValueW(info.as_ptr().cast(), block, &mut data, &mut length)
                .as_bool()
                .then_some((data, length as usize))
                .filter(|(data, length)| !data.is_null() && *length > 0)
        };
        // The texts are filed under the first language the file lists.
        let (data, length) = value(&HSTRING::from(r"\VarFileInfo\Translation"))?;
        if length < 4 {
            return None;
        }
        let language = std::slice::from_raw_parts(data.cast::<u16>(), 2);
        let block = format!(
            r"\StringFileInfo\{:04x}{:04x}\FileDescription",
            language[0], language[1]
        );
        let (data, length) = value(&HSTRING::from(block))?;
        let text = std::slice::from_raw_parts(data.cast::<u16>(), length);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_string())
    }
}

/// Full paths of the programs that are running, as far as Windows lets us see them.
pub fn programs() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return paths;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more.is_ok() {
            paths.extend(process_path(entry.th32ProcessID));
            more = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    paths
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

/// Every running process with the one that started it, as of when this was taken.
pub(crate) struct Processes(Vec<(u32, u32, String)>);

impl Processes {
    pub(crate) fn snapshot() -> Self {
        let mut list = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Self(list);
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more.is_ok() {
                let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
                list.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
                more = Process32NextW(snapshot, &mut entry);
            }
            let _ = CloseHandle(snapshot);
        }
        Self(list)
    }

    /// Like `program_root`, as of when this was taken.
    pub(crate) fn root(&self, exe: &str) -> Option<u32> {
        let same: Vec<_> = self
            .0
            .iter()
            .filter(|(_, _, name)| name.eq_ignore_ascii_case(exe))
            .collect();
        same.iter()
            .find(|(_, parent, _)| !same.iter().any(|(pid, _, _)| pid == parent))
            .or(same.first())
            .map(|(pid, _, _)| *pid)
    }

    /// Ids of the processes running the program with this file name.
    pub(crate) fn named<'a>(&'a self, exe: &'a str) -> impl Iterator<Item = u32> + 'a {
        self.0
            .iter()
            .filter(move |(_, _, name)| name.eq_ignore_ascii_case(exe))
            .map(|(pid, _, _)| *pid)
    }

    /// Whether `pid` is `root` or was started, directly or through others, by it.
    pub(crate) fn within(&self, pid: u32, root: u32) -> bool {
        let mut at = pid;
        // A parent id can outlive its process and be reused, which could close a loop.
        for _ in 0..64 {
            if at == root {
                return true;
            }
            match self.0.iter().find(|(id, _, _)| *id == at) {
                Some((_, parent, _)) if *parent != at => at = *parent,
                _ => return false,
            }
        }
        false
    }
}
