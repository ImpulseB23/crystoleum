//! Shortcuts that work in every game.
//!
//! Windows lets the program in front switch off the hotkeys other programs have registered, and
//! some games do. A keyboard hook still sees the keys, so the shortcuts Windows accepted are
//! watched for here as well. The key that completes one is kept from the game, which also keeps
//! Windows from reporting the same shortcut a second time.

use std::cell::RefCell;
use std::sync::Mutex;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_NUMPAD0, VK_OEM_1, VK_OEM_2,
    VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD,
    VK_OEM_PLUS, VK_PAUSE, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SCROLL, VK_SHIFT,
    VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::{Action, lock};

/// A key with the modifiers held while it's pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    key: VIRTUAL_KEY,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

/// Keys with a name of their own, as the settings spell them.
const NAMED: [(&str, VIRTUAL_KEY); 28] = [
    ("Space", VK_SPACE),
    ("Tab", VK_TAB),
    ("Enter", VK_RETURN),
    ("Backspace", VK_BACK),
    ("Insert", VK_INSERT),
    ("Delete", VK_DELETE),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("ArrowUp", VK_UP),
    ("ArrowDown", VK_DOWN),
    ("ArrowLeft", VK_LEFT),
    ("ArrowRight", VK_RIGHT),
    ("Pause", VK_PAUSE),
    ("ScrollLock", VK_SCROLL),
    ("PrintScreen", VK_SNAPSHOT),
    ("Backquote", VK_OEM_3),
    ("Minus", VK_OEM_MINUS),
    ("Equal", VK_OEM_PLUS),
    ("Comma", VK_OEM_COMMA),
    ("Period", VK_OEM_PERIOD),
    ("Slash", VK_OEM_2),
    ("Semicolon", VK_OEM_1),
    ("BracketLeft", VK_OEM_4),
    ("BracketRight", VK_OEM_6),
    ("Backslash", VK_OEM_5),
    ("Quote", VK_OEM_7),
];

/// The key a name stands for: a letter, a digit, `F1` to `F24`, `Numpad0` to `Numpad9` or one
/// of the named ones.
fn key(name: &str) -> Option<VIRTUAL_KEY> {
    let numbered = |prefix: &str, most: u16| {
        let number = name.strip_prefix(prefix)?;
        let plain = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        number.parse().ok().filter(|n| plain && *n <= most)
    };
    let code = match name.as_bytes() {
        // Letters and digits are their own key codes.
        [c @ (b'A'..=b'Z' | b'0'..=b'9')] => u16::from(*c),
        _ => match (numbered("F", 24), numbered("Numpad", 9)) {
            (Some(n @ 1..), _) => VK_F1.0 + n - 1,
            (_, Some(n)) => VK_NUMPAD0.0 + n,
            _ => NAMED.iter().find(|(named, _)| *named == name)?.1.0,
        },
    };
    Some(VIRTUAL_KEY(code))
}

impl Combo {
    /// Reads a shortcut as the settings store it, e.g. `Ctrl+Alt+F10`.
    pub fn parse(text: &str) -> Option<Self> {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut pressed = None;
        for part in text.split('+').map(str::trim) {
            match part {
                "Ctrl" => ctrl = true,
                "Alt" => alt = true,
                "Shift" => shift = true,
                name if pressed.is_none() => pressed = Some(key(name)?),
                _ => return None,
            }
        }
        Some(Self {
            key: pressed?,
            ctrl,
            alt,
            shift,
        })
    }
}

type Act = Box<dyn Fn(Action)>;

/// The shortcuts being watched for.
static BOUND: Mutex<Vec<(Combo, Action)>> = Mutex::new(Vec::new());

thread_local! {
    static ACT: RefCell<Option<Act>> = const { RefCell::new(None) };
    /// Keys whose press was kept from the program in front, so their release has to be as well.
    static HELD: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Replaces the shortcuts being watched for.
pub fn bind(shortcuts: Vec<(Combo, Action)>) {
    *lock(&BOUND) = shortcuts;
}

/// Starts watching the keyboard, for as long as the app runs. `act` is called when a bound
/// shortcut is pressed and must return quickly: every key press on the PC waits for it.
pub fn start(act: impl Fn(Action) + Send + 'static) {
    std::thread::Builder::new()
        .name("crystoleum-keys".into())
        .spawn(move || unsafe {
            ACT.set(Some(Box::new(act)));
            let module = GetModuleHandleW(None).ok().map(Into::into);
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(pressed), module, 0) {
                Ok(_) => {
                    // The hook is called through this thread's messages.
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
                }
                Err(e) => log::warn!("no keyboard hook: {}", e.message()),
            }
        })
        .expect("spawn keys thread");
}

fn bound(shortcuts: &[(Combo, Action)], combo: Combo) -> Option<Action> {
    shortcuts
        .iter()
        .find(|(bound, _)| *bound == combo)
        .map(|(_, action)| *action)
}

/// Takes a key going down or up. Returns whether it's kept from the program in front.
fn take(key: u32, down: bool) -> bool {
    let held = HELD.with_borrow(|held| held.contains(&key));
    if !down {
        if held {
            HELD.with_borrow_mut(|held| held.retain(|k| *k != key));
        }
        return held;
    }
    // Held down, the key repeats.
    if held {
        return true;
    }
    // The snip rarely has the keyboard: the program in front keeps it.
    if key == u32::from(VK_ESCAPE.0) && crate::snip::dismiss() {
        HELD.with_borrow_mut(|held| held.push(key));
        return true;
    }
    let is_down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
    if is_down(VK_LWIN) || is_down(VK_RWIN) {
        return false;
    }
    let combo = Combo {
        key: VIRTUAL_KEY(key as u16),
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
    };
    let Some(action) = bound(&lock(&BOUND), combo) else {
        return false;
    };
    HELD.with_borrow_mut(|held| held.push(key));
    ACT.with_borrow(|act| {
        if let Some(act) = act {
            act(action);
        }
    });
    true
}

unsafe extern "system" fn pressed(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if take(key, down) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F10, VK_NUMPAD7, VK_U};

    use super::*;

    #[test]
    fn reads_shortcuts_the_way_settings_store_them() {
        let combo = Combo::parse("Ctrl+Alt+F10").unwrap();
        assert_eq!(
            (combo.key, combo.ctrl, combo.alt, combo.shift),
            (VK_F10, true, true, false)
        );
        let combo = Combo::parse("Alt+U").unwrap();
        assert_eq!((combo.key, combo.ctrl, combo.alt), (VK_U, false, true));
        assert_eq!(Combo::parse("Shift+Numpad7").unwrap().key, VK_NUMPAD7);
        assert_eq!(Combo::parse("Ctrl+Backquote").unwrap().key, VK_OEM_3);
        // `F` is the letter, not a function key without a number.
        assert_eq!(
            Combo::parse("Ctrl+F").unwrap().key,
            VIRTUAL_KEY(b'F'.into())
        );
    }

    #[test]
    fn leaves_what_it_cant_read() {
        for text in [
            "", "Ctrl+Alt", "Ctrl+F0", "Ctrl+F25", "Ctrl+A+B", "Hyper+Q", "Numpad12",
        ] {
            assert_eq!(Combo::parse(text), None, "{text}");
        }
    }

    #[test]
    fn modifiers_have_to_match_exactly() {
        let shortcuts = [(Combo::parse("Alt+U").unwrap(), Action::ToggleOverlay)];
        let pressed = |text| bound(&shortcuts, Combo::parse(text).unwrap());
        assert_eq!(pressed("Alt+U"), Some(Action::ToggleOverlay));
        assert_eq!(pressed("Ctrl+Alt+U"), None);
        assert_eq!(pressed("U"), None);
    }
}
