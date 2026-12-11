//! What the panel reacts to while it's open. It never takes the keyboard focus, so the game in
//! front keeps it and doesn't go quiet, which also means the panel's window can't see key
//! presses, clicks elsewhere or the user leaving the game on its own.
//!
//! The keys the panel uses are kept from the game: Escape closes the panel without opening the
//! game's menu. Everything else goes through untouched.

use std::cell::RefCell;
use std::sync::mpsc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MENU,
    VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_QUIT,
    WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A click anywhere but on the panel.
    Outside,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Enter,
    /// Another program came to the front.
    Switched,
}

impl Input {
    fn from_key(key: VIRTUAL_KEY) -> Option<Self> {
        Some(match key {
            VK_ESCAPE => Self::Escape,
            VK_UP => Self::Up,
            VK_DOWN => Self::Down,
            VK_LEFT => Self::Left,
            VK_RIGHT => Self::Right,
            VK_RETURN => Self::Enter,
            _ => return None,
        })
    }
}

/// Watches for as long as it lives.
pub struct Watch {
    thread: u32,
}

struct Target {
    area: RECT,
    /// The program in front when the panel opened.
    program: u32,
    /// Keys whose press was kept from the game, so their release has to be as well.
    held: Vec<VIRTUAL_KEY>,
    react: Box<dyn Fn(Input) + Send>,
}

thread_local! {
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

impl Watch {
    /// `area` is the panel in screen pixels. `react` must return quickly: every click and key
    /// press on the PC waits for it.
    pub fn start(area: RECT, react: impl Fn(Input) + Send + 'static) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            // Makes the thread's message queue, so the quit message can be posted to it.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            TARGET.set(Some(Target {
                area,
                program: program_of(GetForegroundWindow()),
                held: Vec::new(),
                react: Box::new(react),
            }));
            let module = GetModuleHandleW(None).ok().map(Into::into);
            let hooks = [
                SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0),
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), module, 0),
            ];
            let switches = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(switched),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            let started = hooks.iter().all(Result::is_ok);
            let _ = sender.send(started.then(|| GetCurrentThreadId()));
            if started {
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            }
            let _ = UnhookWinEvent(switches);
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

impl Target {
    /// Takes a key press or release. Returns whether it's kept from the game.
    fn key(&mut self, key: VIRTUAL_KEY, press: bool, combined: bool) -> bool {
        let Some(input) = Input::from_key(key) else {
            return false;
        };
        let held = self.held.iter().position(|&k| k == key);
        if press {
            // Alt+Enter and the like mean something else.
            if combined && held.is_none() {
                return false;
            }
            if held.is_none() {
                self.held.push(key);
            }
            // Escape counts when it's let go: by then both halves have been kept from the game,
            // and the panel can close.
            if input != Input::Escape {
                (self.react)(input);
            }
            return true;
        }
        let Some(held) = held else { return false };
        self.held.swap_remove(held);
        if input == Input::Escape {
            (self.react)(input);
        }
        true
    }
}

fn inside(area: &RECT, point: POINT) -> bool {
    (area.left..area.right).contains(&point.x) && (area.top..area.bottom).contains(&point.y)
}

fn program_of(window: HWND) -> u32 {
    let mut program = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut program)) };
    program
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let press = matches!(
        wparam.0 as u32,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
    );
    if code == HC_ACTION as i32 && press {
        let point = unsafe { (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt };
        TARGET.with_borrow(|target| {
            if let Some(target) = target
                && !inside(&target.area, point)
            {
                (target.react)(Input::Outside);
            }
        });
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let press = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let combined = [VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            .any(|modifier| unsafe { GetAsyncKeyState(modifier.0 as i32) } < 0);
        let kept = TARGET.with_borrow_mut(|target| {
            target
                .as_mut()
                .is_some_and(|target| target.key(VIRTUAL_KEY(key as u16), press, combined))
        });
        if kept {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn switched(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let program = program_of(window);
    TARGET.with_borrow(|target| {
        if let Some(target) = target
            && program != 0
            && program != target.program
            && program != unsafe { GetCurrentProcessId() }
        {
            (target.react)(Input::Switched);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use windows::Win32::UI::Input::KeyboardAndMouse::VK_W;

    use super::*;

    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 400,
        bottom: 1440,
    };

    fn target() -> (Target, Arc<Mutex<Vec<Input>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let target = Target {
            area: AREA,
            program: 1,
            held: Vec::new(),
            react: Box::new(move |input| log.lock().unwrap().push(input)),
        };
        (target, seen)
    }

    #[test]
    fn edges_count_as_inside_on_the_top_left_only() {
        assert!(inside(&AREA, POINT { x: 0, y: 0 }));
        assert!(inside(&AREA, POINT { x: 399, y: 1439 }));
        assert!(!inside(&AREA, POINT { x: 400, y: 10 }));
        assert!(!inside(&AREA, POINT { x: 10, y: 1440 }));
    }

    #[test]
    fn escape_is_kept_whole_and_counts_on_release() {
        let (mut target, seen) = target();
        assert!(target.key(VK_ESCAPE, true, false));
        assert!(seen.lock().unwrap().is_empty());
        assert!(target.key(VK_ESCAPE, false, false));
        assert_eq!(*seen.lock().unwrap(), [Input::Escape]);
    }

    #[test]
    fn the_games_own_keys_go_through() {
        let (mut target, seen) = target();
        assert!(!target.key(VK_W, true, false));
        assert!(!target.key(VK_RETURN, true, true));
        // Pressed before the panel opened.
        assert!(!target.key(VK_UP, false, false));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn holding_an_arrow_repeats_it() {
        let (mut target, seen) = target();
        assert!(target.key(VK_DOWN, true, false));
        assert!(target.key(VK_DOWN, true, false));
        assert!(target.key(VK_DOWN, false, false));
        assert_eq!(*seen.lock().unwrap(), [Input::Down, Input::Down]);
    }
}
