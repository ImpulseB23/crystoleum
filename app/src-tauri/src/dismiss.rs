//! Closes the panel on a click outside it or on Escape. The panel never takes the keyboard
//! focus, so the game in front keeps it and doesn't go quiet, which also means the panel's
//! window can't see either of those on its own.

use std::cell::RefCell;
use std::sync::mpsc;

use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN,
    WM_SYSKEYDOWN,
};

/// Watches for as long as it lives.
pub struct Watch {
    thread: u32,
}

struct Target {
    area: RECT,
    close: Option<Box<dyn FnOnce() + Send>>,
}

thread_local! {
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

impl Watch {
    /// `area` is the panel in screen pixels. `close` is called at most once, and must return
    /// quickly: every click and key press on the PC waits for it.
    pub fn start(area: RECT, close: impl FnOnce() + Send + 'static) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            // Makes the thread's message queue, so the quit message can be posted to it.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            TARGET.with_borrow_mut(|target| {
                *target = Some(Target {
                    area,
                    close: Some(Box::new(close)),
                })
            });
            let module = GetModuleHandleW(None).ok().map(Into::into);
            let hooks = [
                SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0),
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), module, 0),
            ];
            let started = hooks.iter().all(Result::is_ok);
            let _ = sender.send(started.then(|| GetCurrentThreadId()));
            if started {
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            }
            for hook in hooks.into_iter().flatten() {
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        receiver.recv().ok().flatten().map(|thread| Self { thread })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn fire(when: impl FnOnce(&RECT) -> bool) {
    let close = TARGET.with_borrow_mut(|target| {
        target
            .as_mut()
            .filter(|target| when(&target.area))
            .and_then(|target| target.close.take())
    });
    if let Some(close) = close {
        close();
    }
}

fn inside(area: &RECT, point: POINT) -> bool {
    (area.left..area.right).contains(&point.x) && (area.top..area.bottom).contains(&point.y)
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let press = matches!(
        wparam.0 as u32,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
    );
    if code == HC_ACTION as i32 && press {
        let point = unsafe { (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt };
        fire(|area| !inside(area, point));
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let press = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if code == HC_ACTION as i32 && press {
        let key = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        fire(|_| key == VK_ESCAPE.0 as u32);
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_count_as_inside_on_the_top_left_only() {
        let area = RECT {
            left: 0,
            top: 0,
            right: 400,
            bottom: 1440,
        };
        assert!(inside(&area, POINT { x: 0, y: 0 }));
        assert!(inside(&area, POINT { x: 399, y: 1439 }));
        assert!(!inside(&area, POINT { x: 400, y: 10 }));
        assert!(!inside(&area, POINT { x: 10, y: 1440 }));
    }
}
