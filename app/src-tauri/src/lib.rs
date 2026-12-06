mod capture;
mod clipboard;
mod media;
mod settings;
mod toast;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

use capture::{Capture, Saved, Status};
use iterum_engine::{Compression, ShareOptions};
use settings::{Quality, Settings, Video};
use toast::{Toast, Tone};

struct App {
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    capture: Mutex<Capture>,
    /// Hotkeys that couldn't be registered, usually because another app owns them.
    hotkey_errors: Mutex<Vec<String>>,
    /// Absent if the toast window couldn't be created; actions still work without it.
    toast: Option<Toast>,
}

#[derive(Clone, Copy)]
enum Action {
    SaveReplay,
    ToggleRecording,
    ToggleMic,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    settings: Settings,
    status: Status,
    quality: QualityInfo,
    hotkey_errors: Vec<String>,
}

/// What each quality choice comes to on this screen, so the UI can show it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct QualityInfo {
    screen_width: u32,
    screen_height: u32,
    low: Video,
    medium: Video,
    high: Video,
    ultra: Video,
    custom: Video,
    /// The one currently selected.
    current: Video,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Clip {
    name: String,
    path: PathBuf,
    bytes: u64,
    /// Milliseconds since the Unix epoch.
    modified: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn snapshot(app: &AppHandle) -> Snapshot {
    let state = app.state::<App>();
    let settings = lock(&state.settings).clone();
    let screen = screen(app);
    let video = |quality: Quality| quality.video(screen, &settings.custom);
    Snapshot {
        quality: QualityInfo {
            screen_width: screen.0,
            screen_height: screen.1,
            low: video(Quality::Low),
            medium: video(Quality::Medium),
            high: video(Quality::High),
            ultra: video(Quality::Ultra),
            custom: video(Quality::Custom),
            current: video(settings.quality),
        },
        settings,
        status: lock(&state.capture).status(),
        hotkey_errors: lock(&state.hotkey_errors).clone(),
    }
}

fn notify(app: &AppHandle) {
    let _ = app.emit("state", snapshot(app));
}

/// Size of the primary monitor in pixels, used to scale the bitrate cap.
fn screen(app: &AppHandle) -> (u32, u32) {
    app.primary_monitor()
        .ok()
        .flatten()
        .map_or((1920, 1080), |m| (m.size().width, m.size().height))
}

/// Runs a hotkey, tray or UI action and confirms it on screen. Blocking: call from a worker
/// thread.
fn perform(app: &AppHandle, action: Action) -> Result<(), String> {
    let state = app.state::<App>();
    let settings = lock(&state.settings).clone();
    let result: Result<(String, Tone, Option<Saved>), String> = match action {
        Action::SaveReplay => lock(&state.capture).save_replay(&settings).map(|saved| {
            (
                format!("Replay saved, {}", clock(saved.seconds)),
                Tone::Info,
                Some(saved),
            )
        }),
        Action::ToggleRecording => lock(&state.capture)
            .toggle_recording(&settings, screen(app))
            .map(|saved| match saved {
                Some(saved) => (
                    format!("Recording saved, {}", clock(saved.seconds)),
                    Tone::Info,
                    Some(saved),
                ),
                None => ("Recording started".to_string(), Tone::Alert, None),
            }),
        Action::ToggleMic => {
            let muted = lock(&state.capture).toggle_mic();
            let text = if muted {
                "Microphone muted"
            } else {
                "Microphone on"
            };
            Ok((text.to_string(), Tone::Info, None))
        }
    };
    notify(app);
    match result {
        Ok((text, tone, saved)) => {
            if let Some(toast) = state.toast {
                toast.show(&text, tone);
            }
            if let Some(saved) = saved {
                let _ = app.emit("saved", saved);
            }
            Ok(())
        }
        Err(message) => {
            if let Some(toast) = state.toast {
                toast.show(&message, Tone::Alert);
            }
            let _ = app.emit("failed", &message);
            Err(message)
        }
    }
}

/// 125.4 -> "2:05"
fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn register_hotkeys(app: &AppHandle) {
    let state = app.state::<App>();
    let hotkeys = lock(&state.settings).hotkeys.clone();
    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister_all();

    let mut errors = Vec::new();
    for (keys, action) in [
        (hotkeys.save_replay, Action::SaveReplay),
        (hotkeys.toggle_recording, Action::ToggleRecording),
        (hotkeys.toggle_mic, Action::ToggleMic),
    ] {
        if keys.trim().is_empty() {
            continue;
        }
        let registered = keys
            .parse::<Shortcut>()
            .map_err(|e| e.to_string())
            .and_then(|shortcut| {
                shortcuts
                    .on_shortcut(shortcut, move |app, _, event| {
                        if event.state == ShortcutState::Pressed {
                            let app = app.clone();
                            tauri::async_runtime::spawn_blocking(move || perform(&app, action));
                        }
                    })
                    .map_err(|e| e.to_string())
            });
        // The plugin only reports failures as text.
        match registered {
            Ok(()) => {}
            Err(e) if e.to_lowercase().contains("already registered") => {
                errors.push(format!("{keys} is already used by another app"))
            }
            Err(_) => errors.push(format!("{keys} can't be used as a shortcut")),
        }
    }
    *lock(&state.hotkey_errors) = errors;
}

/// The action a command line asks for, e.g. from a Stream Deck key running
/// `iterum.exe --save-replay`.
fn cli_action(args: &[String]) -> Option<Action> {
    args.iter().find_map(|arg| match arg.as_str() {
        "--save-replay" => Some(Action::SaveReplay),
        "--toggle-recording" => Some(Action::ToggleRecording),
        "--toggle-mic" => Some(Action::ToggleMic),
        _ => None,
    })
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    } else if let Some(config) = app.config().app.windows.first() {
        // The window is destroyed when closed so the webview costs nothing in the background.
        let _ = WebviewWindowBuilder::from_config(app, config).and_then(|builder| builder.build());
    }
}

fn quit(app: &AppHandle) {
    lock(&app.state::<App>().capture).stop();
    app.exit(0);
}

#[tauri::command]
fn get_state(app: AppHandle) -> Snapshot {
    snapshot(&app)
}

#[tauri::command(async)]
fn set_settings(
    app: AppHandle,
    state: State<'_, App>,
    settings: Settings,
) -> Result<Snapshot, String> {
    let new = settings.sanitized();
    let old = lock(&state.settings).clone();
    if old.capture_differs(&new) && lock(&state.capture).is_recording() {
        return Err("Stop the recording before changing capture settings".into());
    }
    new.save(&state.settings_path)
        .map_err(|e| format!("Can't save settings: {e}"))?;
    *lock(&state.settings) = new.clone();

    if old.capture_differs(&new) {
        lock(&state.capture).apply(&new, screen(&app));
    } else if old.replay_seconds != new.replay_seconds {
        lock(&state.capture).set_replay_length(&new);
    }
    if old.hotkeys != new.hotkeys {
        register_hotkeys(&app);
    }
    notify(&app);
    Ok(snapshot(&app))
}

#[tauri::command(async)]
fn save_replay(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::SaveReplay)
}

#[tauri::command(async)]
fn toggle_recording(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::ToggleRecording)
}

#[tauri::command(async)]
fn toggle_mic(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::ToggleMic)
}

#[tauri::command(async)]
fn list_clips(state: State<'_, App>) -> Vec<Clip> {
    let dir = lock(&state.settings).output_dir.clone();
    let mut clips: Vec<Clip> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        })
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some(Clip {
                name: entry.path().file_stem()?.to_string_lossy().into_owned(),
                path: entry.path(),
                bytes: meta.len(),
                modified: modified.as_millis() as u64,
            })
        })
        .collect();
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.modified));
    clips
}

/// JPEG bytes of a clip's thumbnail.
#[tauri::command(async)]
fn clip_thumbnail(app: AppHandle, path: PathBuf) -> Result<tauri::ipc::Response, String> {
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("thumbnails");
    media::thumbnail(&path, &cache).map(tauri::ipc::Response::new)
}

#[tauri::command(async)]
fn clip_seconds(path: PathBuf) -> Result<f64, String> {
    media::duration(&path).map_err(|e| e.message())
}

/// What a shared copy of a clip would be.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareInfo {
    width: u32,
    height: u32,
    fps: u32,
    seconds: f64,
    /// Expected size; calm footage comes out smaller.
    bytes: u64,
    /// Nothing is re-encoded.
    copy: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shared {
    path: PathBuf,
    bytes: u64,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    Original,
    High,
    Balanced,
    Small,
    Smallest,
}

fn share_options(level: Level, last_seconds: Option<u32>) -> ShareOptions {
    ShareOptions {
        compression: match level {
            Level::Original => Compression::Original,
            Level::High => Compression::High,
            Level::Balanced => Compression::Balanced,
            Level::Small => Compression::Small,
            Level::Smallest => Compression::Smallest,
        },
        last: last_seconds.map(|s| Duration::from_secs(s as u64)),
    }
}

#[tauri::command(async)]
fn share_plan(path: PathBuf, level: Level, last_seconds: Option<u32>) -> Result<ShareInfo, String> {
    let plan = iterum_engine::plan_share(&path, &share_options(level, last_seconds)).map_err(|e| e.message())?;
    Ok(ShareInfo {
        width: plan.width,
        height: plan.height,
        fps: plan.fps,
        seconds: plan.seconds,
        bytes: plan.bytes,
        copy: plan.copy,
    })
}

/// Writes a compressed copy of the clip and puts that file on the clipboard.
#[tauri::command(async)]
fn share_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    level: Level,
    last_seconds: Option<u32>,
) -> Result<Shared, String> {
    let dir = lock(&state.settings).output_dir.join("Shared");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let cut = last_seconds.map_or(String::new(), |s| format!(", last {s}s"));
    let name = match level {
        Level::Original => "original",
        Level::High => "high",
        Level::Balanced => "balanced",
        Level::Small => "small",
        Level::Smallest => "smallest",
    };
    let target = dir.join(format!("{stem} ({name}{cut}).mp4"));

    let mut last_percent = -1;
    let progress = |fraction: f64| {
        // One event per percent is plenty for a progress bar.
        let percent = (fraction * 100.0) as i32;
        if percent != last_percent {
            last_percent = percent;
            let _ = app.emit("share-progress", fraction);
        }
    };
    let (_, bytes) = iterum_engine::share(&path, &target, &share_options(level, last_seconds), progress)
        .map_err(|e| e.message())?;
    clipboard::copy_file(&target).map_err(|e| format!("Saved, but couldn't copy it: {}", e.message()))?;
    Ok(Shared { path: target, bytes })
}

#[tauri::command]
fn open_clip(app: AppHandle, path: PathBuf) -> Result<(), String> {
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_folder(app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    let dir = lock(&state.settings).output_dir.clone();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_clip(app: AppHandle, path: PathBuf) -> Result<(), String> {
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| e.to_string())
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let settings_path = app.path().app_config_dir()?.join("settings.json");
    let settings = Settings::load(&settings_path, app.path().video_dir()?.join("Iterum"));
    app.manage(App {
        settings: Mutex::new(settings.clone()),
        settings_path,
        capture: Mutex::new(Capture::default()),
        hotkey_errors: Mutex::new(Vec::new()),
        toast: Toast::start().ok(),
    });
    register_hotkeys(&handle);

    let args: Vec<String> = std::env::args().collect();
    let startup_action = cli_action(&args);

    // Starting capture takes a few hundred milliseconds; don't hold up the window for it.
    let screen = screen(&handle);
    tauri::async_runtime::spawn_blocking({
        let handle = handle.clone();
        move || {
            lock(&handle.state::<App>().capture).apply(&settings, screen);
            notify(&handle);
            if let Some(action) = startup_action {
                let _ = perform(&handle, action);
            }
        }
    });

    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Iterum", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "save", "Save replay", true, None::<&str>)?,
            &MenuItem::with_id(app, "record", "Toggle recording", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().ok_or("missing app icon")?.clone())
        .tooltip("Iterum")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let action = match event.id().as_ref() {
                "open" => return show_window(app),
                "quit" => return quit(app),
                "save" => Action::SaveReplay,
                "record" => Action::ToggleRecording,
                _ => return,
            };
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || perform(&app, action));
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;

    if startup_action.is_none() && !args.iter().any(|arg| arg == "--hidden") {
        show_window(&handle);
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            // A second launch either carries an action for the running app or just opens it.
            match cli_action(&args) {
                Some(action) => {
                    let app = app.clone();
                    tauri::async_runtime::spawn_blocking(move || perform(&app, action));
                }
                None => show_window(app),
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_settings,
            save_replay,
            toggle_recording,
            toggle_mic,
            list_clips,
            clip_thumbnail,
            clip_seconds,
            share_plan,
            share_clip,
            open_clip,
            reveal_clip,
            open_folder,
        ])
        .setup(setup)
        .build(tauri::generate_context!())
        .expect("failed to start Iterum")
        .run(|app, event| {
            // Closing the last window leaves the app in the tray; only Quit ends it.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            } else if let RunEvent::Exit = event {
                lock(&app.state::<App>().capture).stop();
            }
        });
}
