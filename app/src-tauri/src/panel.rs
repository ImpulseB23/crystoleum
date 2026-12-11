//! The panel over the game. It's a window of its own, so nothing is loaded into the game, but it
//! shouldn't feel like another program: it never takes the focus, isn't in Alt+Tab, slides in and
//! out, can be used from the keyboard, and goes away with the game.
//!
//! Making its window takes a moment, so one is kept ready while a game is open. Otherwise it only
//! exists while it's on screen and costs nothing in between.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, HWND_TOPMOST, SW_HIDE, SWP_FRAMECHANGED,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::panel_input::{Input, Watch};
use crate::{App, canvas, lock};

pub const LABEL: &str = "overlay";

/// How wide the panel is for the height of the screen, so that it looks the same on every one,
/// and the most of a narrow screen it may cover.
const WIDTH: f32 = 4.0 / 9.0;
const MOST: f32 = 0.45;
/// The shadow the panel casts on the game, as a share of its width. overlay.css divides the
/// window the same way.
const SHADOW: f32 = 1.5 / 34.0;
/// As long as the page takes to slide out.
const LEAVE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub struct Panel {
    state: Mutex<State>,
    /// A game is open: keep the window ready.
    keep: AtomicBool,
}

#[derive(Default)]
struct State {
    phase: Phase,
    /// The page has loaded, so it hears the events sent to it.
    loaded: bool,
    watch: Option<Watch>,
    /// How wide the panel is on the screen it's on, in pixels.
    width: i32,
    /// Counts openings, so that a late hide can't catch the next one.
    opened: u32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    /// No window, or one that's hidden and ready.
    #[default]
    Hidden,
    /// Waiting for the page to have something to show.
    Opening,
    Shown,
    Leaving,
}

impl Panel {
    /// How much of the left side of the screen it covers right now, in pixels.
    pub fn covers(&self) -> i32 {
        let state = lock(&self.state);
        if state.phase == Phase::Shown {
            state.width
        } else {
            0
        }
    }
}

/// The numbers make room for the panel and take it back.
fn move_stats(app: &AppHandle) {
    if let Some(stats) = app.state::<App>().stats {
        stats.refresh();
    }
}

fn window(app: &AppHandle) -> Option<(WebviewWindow, HWND)> {
    let window = app.get_webview_window(LABEL)?;
    let hwnd = HWND(window.hwnd().ok()?.0 as _);
    Some((window, hwnd))
}

// Making or destroying a window from a command on the main thread deadlocks the app on Windows,
// so none of these may be called there.

fn create(app: &AppHandle) -> Result<(), String> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay".into()))
        .title("Crystoleum")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .content_protected(true)
        .focusable(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    let (_, hwnd) = window(app).ok_or("The overlay couldn't be opened")?;
    // Out of Alt+Tab, and without the title bar it would have: that's what makes Windows play
    // its animation for an opening program.
    unsafe {
        let chrome = WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !(chrome.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_POPUP.0 as isize);
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended | WS_EX_TOOLWINDOW.0 as isize);
    }
    Ok(())
}

/// Puts the window down the left edge of the screen the game is on, still hidden. Returns the
/// part of it that's the panel.
fn place(hwnd: HWND) -> Result<RECT, String> {
    let (screen, _) = canvas::front_screen();
    let height = screen.bottom - screen.top;
    let most = (screen.right - screen.left) as f32 * MOST;
    let panel = (height as f32 * WIDTH).min(most);
    let width = (panel * (1.0 + SHADOW)) as i32;
    // Twice, because moving to a screen with another scaling makes the window resize itself.
    for _ in 0..2 {
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                screen.left,
                screen.top,
                width,
                height,
                SWP_NOACTIVATE | SWP_HIDEWINDOW | SWP_FRAMECHANGED,
            )
        }
        .map_err(|e| e.message())?;
    }
    Ok(RECT {
        right: screen.left + panel as i32,
        ..screen
    })
}

pub fn toggle(app: &AppHandle) -> Result<(), String> {
    let panel = &app.state::<App>().panel;
    let mut state = lock(&panel.state);
    if matches!(state.phase, Phase::Opening | Phase::Shown) {
        drop(state);
        leave(app);
        return Ok(());
    }
    // A window shown over a game in exclusive fullscreen throws the game out of it.
    if unsafe { SHQueryUserNotificationState() } == Ok(QUNS_RUNNING_D3D_FULL_SCREEN) {
        log::info!("overlay not opened: the game is in exclusive fullscreen");
        return Ok(());
    }
    state.phase = Phase::Opening;
    state.opened += 1;
    let loaded = state.loaded;
    drop(state);
    if window(app).is_none()
        && let Err(e) = create(app)
    {
        lock(&panel.state).phase = Phase::Hidden;
        return Err(e);
    }
    // A page that's still loading reports by itself once it's done.
    if loaded {
        let _ = app.emit_to(LABEL, "overlay-enter", ());
    }
    Ok(())
}

/// The page has drawn what it will show, still out of sight. Returns whether it should slide in.
#[tauri::command(async)]
pub fn overlay_ready(app: AppHandle) -> Result<bool, String> {
    let panel = &app.state::<App>().panel;
    let mut state = lock(&panel.state);
    state.loaded = true;
    if state.phase != Phase::Opening {
        return Ok(false);
    }
    let (_, hwnd) = window(&app).ok_or("The overlay is gone")?;
    let area = place(hwnd)?;
    state.width = area.right - area.left;
    let handle = app.clone();
    let mut watch = Watch::start(area, move |input| {
        let name = match input {
            // Called from inside an input hook, which has to return right away.
            Input::Outside => {
                let app = handle.clone();
                std::thread::spawn(move || leave(&app));
                return;
            }
            Input::Switched => {
                let app = handle.clone();
                std::thread::spawn(move || hide(&app));
                return;
            }
            // Goes back a page, and closes the panel from the first one.
            Input::Escape => "escape",
            Input::Up => "up",
            Input::Down => "down",
            Input::Left => "left",
            Input::Right => "right",
            Input::Enter => "enter",
        };
        let _ = handle.emit_to(LABEL, "overlay-key", name);
    });
    std::mem::swap(&mut state.watch, &mut watch);
    state.phase = Phase::Shown;
    unsafe {
        // Above anything that put itself on top since.
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
        )
    }
    .map_err(|e| e.message())?;
    drop(state);
    log::info!(
        "overlay shown at {},{} {}x{}",
        area.left,
        area.top,
        area.right - area.left,
        area.bottom - area.top
    );
    move_stats(&app);
    Ok(true)
}

/// Slides the panel out, then hides it.
pub fn leave(app: &AppHandle) {
    let opened = {
        let app = app.state::<App>();
        let mut state = lock(&app.panel.state);
        if !matches!(state.phase, Phase::Opening | Phase::Shown) {
            return;
        }
        state.phase = Phase::Leaving;
        state.watch = None;
        state.opened
    };
    let _ = app.emit_to(LABEL, "overlay-leave", ());
    move_stats(app);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(LEAVE);
        let current = {
            let app = app.state::<App>();
            let state = lock(&app.panel.state);
            state.phase == Phase::Leaving && state.opened == opened
        };
        if current {
            hide(&app);
        }
    });
}

/// Takes the panel off the screen at once, and its window away unless a game may want it again.
pub fn hide(app: &AppHandle) {
    let panel = &app.state::<App>().panel;
    {
        let mut state = lock(&panel.state);
        state.phase = Phase::Hidden;
        state.watch = None;
    }
    move_stats(app);
    let Some((window, hwnd)) = window(app) else {
        return;
    };
    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    if panel.keep.load(Ordering::Relaxed) {
        let _ = app.emit_to(LABEL, "overlay-leave", ());
    } else {
        let _ = window.destroy();
    }
}

#[tauri::command(async)]
pub fn close_overlay(app: AppHandle) {
    leave(&app);
}

/// The window is gone, whoever closed it.
pub fn destroyed(app: &AppHandle) {
    *lock(&app.state::<App>().panel.state) = State::default();
}

/// Keeps a window ready for as long as a game is open.
pub fn keep_ready(app: &AppHandle, game_open: bool) {
    let panel = &app.state::<App>().panel;
    if panel.keep.swap(game_open, Ordering::Relaxed) == game_open {
        return;
    }
    let hidden = lock(&panel.state).phase == Phase::Hidden;
    match window(app) {
        None if game_open && hidden => {
            if let Err(e) = create(app) {
                log::warn!("overlay: {e}");
            }
        }
        Some((window, _)) if !game_open && hidden => {
            let _ = window.destroy();
        }
        _ => {}
    }
}
