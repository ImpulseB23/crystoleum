mod access;
mod canvas;
mod capture;
mod clipboard;
mod clips;
mod frames;
mod games;
mod ingame;
mod keyhook;
mod matches;
mod media;
mod montage;
mod panel;
mod panel_input;
mod remote;
mod settings;
mod snip;
mod stats;
mod toast;
mod uninstall;
mod updates;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crystoleum_engine::{AudioLevels, CaptureTarget, Preview};
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

use capture::{Capture, Saved, Status, Tick};
use settings::{Settings, Video};
use toast::{Toast, Tone};

pub(crate) struct App {
    pub(crate) settings: Mutex<Settings>,
    pub(crate) settings_path: PathBuf,
    capture: Mutex<Capture>,
    /// Kept outside the capture lock so the meters stay live while capture restarts.
    levels: Arc<AudioLevels>,
    /// Hotkeys that couldn't be registered, usually because another app owns them.
    hotkey_errors: Mutex<Vec<HotkeyError>>,
    /// The live picture of the source shown in the window: what it's of, and when it was last
    /// asked for. It's dropped once the window stops asking.
    preview: Mutex<Option<(CaptureTarget, Preview, Instant)>>,
    /// A clip the main window was asked to show, kept until the window picks it up. The
    /// window may still be opening when the request comes.
    pending_clip: Mutex<Option<PathBuf>>,
    panel: panel::Panel,
    /// Absent if its window couldn't be created.
    stats: Option<stats::Stats>,
    /// Tells remote controls that the state changed.
    changes: tokio::sync::watch::Sender<()>,
    /// Absent if the toast window couldn't be created; actions still work without it.
    toast: Option<Toast>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Action {
    SaveReplay,
    ToggleRecording,
    ToggleMic,
    ToggleDesktopAudio,
    Screenshot,
    Bookmark,
    TogglePause,
    ToggleOverlay,
    ToggleStats,
    Snip,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HotkeyError {
    action: Action,
    keys: String,
    message: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    settings: Settings,
    status: Status,
    output: Output,
    hotkey_errors: Vec<HotkeyError>,
    /// Bytes free on the drive clips are saved to.
    disk_free: Option<u64>,
}

/// What the video settings come to for the current source, so the UI can show it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    screen_width: u32,
    screen_height: u32,
    video: Video,
}

/// Monitors and windows that can be picked as the source.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sources {
    monitors: Vec<MonitorChoice>,
    windows: Vec<WindowChoice>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MonitorChoice {
    index: u32,
    /// Model name, or `Screen 1` for a monitor that doesn't report one.
    name: String,
    width: u32,
    height: u32,
    primary: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowChoice {
    exe: String,
    title: String,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn snapshot(app: &AppHandle) -> Snapshot {
    let state = app.state::<App>();
    let settings = lock(&state.settings).clone();
    let screen = lock(&state.capture).source_size(&settings.source);
    Snapshot {
        output: Output {
            screen_width: screen.0,
            screen_height: screen.1,
            video: settings.video(screen),
        },
        status: lock(&state.capture).status(),
        hotkey_errors: lock(&state.hotkey_errors).clone(),
        disk_free: capture::free_space(&settings.output_dir).ok(),
        settings,
    }
}

fn notify(app: &AppHandle) {
    let _ = app.emit("state", snapshot(app));
    app.state::<App>().changes.send_replace(());
}

pub(crate) fn toast(app: &AppHandle, title: &str, detail: &str, tone: Tone) {
    let state = app.state::<App>();
    if !lock(&state.settings).notifications {
        return;
    }
    if let Some(toast) = state.toast {
        toast.show(title, detail, tone);
    }
}

/// What to add to a confirmation when sound that would normally be recorded is muted, so a
/// silent clip never comes as a surprise.
fn muted_note(state: &App, settings: &Settings) -> &'static str {
    let status = lock(&state.capture).status();
    match (
        settings.system_audio && status.desktop_muted,
        settings.microphone && status.mic_muted,
    ) {
        (true, true) => "Audio muted",
        (true, false) => "Desktop audio muted",
        (false, true) => "Microphone muted",
        (false, false) => "",
    }
}

/// Runs a hotkey, tray or UI action and confirms it on screen. Blocking: call from a worker
/// thread.
fn perform(app: &AppHandle, action: Action) -> Result<(), String> {
    let state = app.state::<App>();
    let settings = lock(&state.settings).clone();
    if !settings.welcomed {
        show_window(app);
        return Err("Finish setup first".into());
    }
    // Worked out before the action takes the capture lock.
    let note = muted_note(&state, &settings);
    let plain = |title: &str| (title.to_string(), String::new(), Tone::Info, None);
    let done = |title: &str| (title.to_string(), String::new(), Tone::Done, None);
    let result: Result<(String, String, Tone, Option<Saved>), String> = match action {
        Action::ToggleOverlay => return panel::toggle(app),
        Action::ToggleStats => {
            let mut settings = settings;
            settings.stats.enabled = !settings.stats.enabled;
            return set_settings(app.clone(), state, settings).map(|_| ());
        }
        Action::SaveReplay => lock(&state.capture).save_replay(&settings).map(|saved| {
            let length = clock(saved.seconds);
            let detail = if note.is_empty() {
                length
            } else {
                format!("{length}, {}", note.to_lowercase())
            };
            ("Replay saved".to_string(), detail, Tone::Done, Some(saved))
        }),
        Action::ToggleRecording => lock(&state.capture)
            .toggle_recording(&settings)
            .map(|saved| match saved {
                Some(saved) => (
                    "Recording saved".to_string(),
                    clock(saved.seconds),
                    Tone::Done,
                    Some(saved),
                ),
                None => (
                    "Recording started".to_string(),
                    // Says how to stop, unless there's a muted source to warn about.
                    if note.is_empty() && !settings.hotkeys.toggle_recording.is_empty() {
                        format!("{} to stop", settings.hotkeys.toggle_recording)
                    } else {
                        note.to_string()
                    },
                    Tone::Recording,
                    None,
                ),
            }),
        Action::ToggleMic => {
            let muted = lock(&state.capture).toggle_mic();
            let text = if muted {
                "Microphone muted"
            } else {
                "Microphone on"
            };
            Ok(plain(text))
        }
        Action::Screenshot => {
            // Only finding the target needs the capture lock; taking the picture doesn't.
            let target = lock(&state.capture).screenshot_target(&settings);
            target.and_then(|(target, path)| {
                crystoleum_engine::screenshot(target, settings.cursor, &path)
                    .map_err(|e| e.message())?;
                let _ = app.emit("screenshot", &path);
                Ok(done("Screenshot saved"))
            })
        }
        Action::Snip => match snip(app, &state, &settings) {
            // Dismissed, or one is already open.
            Ok(None) => return Ok(()),
            Ok(Some(size)) => Ok(("Screenshot copied".to_string(), size, Tone::Done, None)),
            Err(e) => Err(e),
        },
        Action::Bookmark => lock(&state.capture)
            .bookmark()
            .map(|()| done("Bookmark added")),
        Action::TogglePause => lock(&state.capture).toggle_pause().map(|paused| {
            let text = if paused {
                "Recording paused"
            } else {
                "Recording resumed"
            };
            plain(text)
        }),
        Action::ToggleDesktopAudio => {
            let muted = lock(&state.capture).toggle_desktop_audio();
            let text = if muted {
                "Desktop audio muted"
            } else {
                "Desktop audio on"
            };
            Ok(plain(text))
        }
    };
    if let Some(toast) = state.toast {
        toast.set_recording(lock(&state.capture).is_recording());
    }
    if result.is_ok() {
        clips::enforce_limit(&settings);
    }
    notify(app);
    if let Err(e) = &result {
        log::warn!("{action:?} failed: {e}");
    }
    match result {
        Ok((title, detail, tone, saved)) => {
            toast(app, &title, &detail, tone);
            if let Some(saved) = saved {
                keep_marks(app, &saved);
                let _ = app.emit("saved", saved);
            }
            Ok(())
        }
        Err(message) => {
            toast(app, &message, "", Tone::Failure);
            let _ = app.emit("failed", &message);
            Err(message)
        }
    }
}

/// Lets a part of the monitor under the pointer be picked, then copies it and saves it with the
/// screenshots. Returns its size for the confirmation, or `None` if the snip was dismissed.
fn snip(app: &AppHandle, state: &App, settings: &Settings) -> Result<Option<String>, String> {
    let mut pointer = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pointer) }
        .map_err(|e| e.message())?;
    let (monitor, bounds) =
        crystoleum_engine::monitor_at(pointer.x, pointer.y).ok_or("No monitor found")?;
    let screen =
        crystoleum_engine::grab(CaptureTarget::Monitor(monitor), false).map_err(|e| e.message())?;
    let Some(part) = snip::select(screen, bounds).map_err(|e| e.message())? else {
        return Ok(None);
    };
    let png = part.png().map_err(|e| e.message())?;
    let path = lock(&state.capture).screenshot_path(settings)?;
    std::fs::write(&path, &png).map_err(|e| e.to_string())?;
    clipboard::copy_image(&part, &png, &path).map_err(|e| e.message())?;
    let _ = app.emit("screenshot", &path);
    Ok(Some(format!("{} \u{00d7} {}", part.width, part.height)))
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
    // The ones Windows accepted are watched for by the keyboard hook too: some games keep
    // Windows from delivering them.
    let mut bound = Vec::new();
    for (keys, action) in [
        (hotkeys.save_replay, Action::SaveReplay),
        (hotkeys.toggle_recording, Action::ToggleRecording),
        (hotkeys.toggle_mic, Action::ToggleMic),
        (hotkeys.screenshot, Action::Screenshot),
        (hotkeys.bookmark, Action::Bookmark),
        (hotkeys.pause, Action::TogglePause),
        (hotkeys.toggle_desktop_audio, Action::ToggleDesktopAudio),
        (hotkeys.overlay, Action::ToggleOverlay),
        (hotkeys.stats, Action::ToggleStats),
        (hotkeys.snip, Action::Snip),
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
                            log::info!("{action:?} by hotkey");
                            let app = app.clone();
                            tauri::async_runtime::spawn_blocking(move || perform(&app, action));
                        }
                    })
                    .map_err(|e| e.to_string())
            });
        // The plugin only reports failures as text.
        let message = match registered {
            Ok(()) => {
                bound.extend(keyhook::Combo::parse(&keys).map(|combo| (combo, action)));
                continue;
            }
            Err(e) if e.to_lowercase().contains("already registered") => "In use by another app",
            Err(_) => "Not a usable shortcut",
        };
        log::warn!("hotkey {keys} for {action:?}: {message}");
        errors.push(HotkeyError {
            action,
            keys,
            message: message.to_string(),
        });
    }
    keyhook::bind(bound);
    *lock(&state.hotkey_errors) = errors;
}

/// Ends the running app, or does nothing if there is none: `crystoleum.exe --quit`.
const QUIT: &str = "--quit";

/// The action a command line asks for, e.g. from a Stream Deck key running
/// `crystoleum.exe --save-replay`.
fn cli_action(args: &[String]) -> Option<Action> {
    args.iter().find_map(|arg| match arg.as_str() {
        "--save-replay" => Some(Action::SaveReplay),
        "--toggle-recording" => Some(Action::ToggleRecording),
        "--toggle-mic" => Some(Action::ToggleMic),
        "--screenshot" => Some(Action::Screenshot),
        "--bookmark" => Some(Action::Bookmark),
        "--toggle-pause" => Some(Action::TogglePause),
        "--toggle-desktop-audio" => Some(Action::ToggleDesktopAudio),
        "--overlay" => Some(Action::ToggleOverlay),
        "--stats" => Some(Action::ToggleStats),
        "--snip" => Some(Action::Snip),
        _ => None,
    })
}

/// Opens the main window, on `clip` if one is given.
#[tauri::command(async)]
fn open_main(app: AppHandle, state: State<'_, App>, clip: Option<PathBuf>) {
    let wanted = clip.is_some();
    *lock(&state.pending_clip) = clip;
    show_window(&app);
    if wanted {
        let _ = app.emit("open-clip", ());
    }
}

/// Opens the folder with the log file, for sending it along with a problem.
#[tauri::command]
fn open_logs(app: AppHandle) -> Result<(), String> {
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Whether the frame rate can be read, which takes a permission from Windows.
#[tauri::command(async)]
fn frame_access() -> access::Access {
    access::access()
}

#[tauri::command(async)]
fn request_frame_access() -> Result<access::Access, String> {
    access::request()
}

#[tauri::command]
fn get_stream_deck_plugin(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url("https://crystoleum.app/download/streamdeck", None::<&str>)
        .map_err(|e| e.to_string())
}

/// Hands over to the installer's uninstaller and quits, so it can remove the files.
#[tauri::command]
fn uninstall_app(app: AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = uninstall::uninstaller(&exe).ok_or(
        "This copy wasn't installed with the installer. Remove it in Windows Settings, under Apps.",
    )?;
    uninstall::start(&path).map_err(|e| e.to_string())?;
    quit(&app);
    Ok(())
}

#[tauri::command]
fn open_changelog(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(
            "https://github.com/ImpulseB23/crystoleum/blob/main/CHANGELOG.md",
            None::<&str>,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn take_pending_clip(state: State<'_, App>) -> Option<PathBuf> {
    lock(&state.pending_clip).take()
}

fn show_window(app: &AppHandle) {
    panel::leave(app);
    if let Some(window) = app.get_webview_window("main") {
        let shown = window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus());
        if let Err(e) = shown {
            log::warn!("show window: {e}");
        }
    } else if let Some(config) = app.config().app.windows.first() {
        // The window is destroyed when closed so the webview costs nothing in the background.
        if let Err(e) =
            WebviewWindowBuilder::from_config(app, config).and_then(|builder| builder.build())
        {
            log::warn!("open window: {e}");
        }
    }
}

/// The first time the window is closed, says that the app is still there.
fn window_closed(app: &AppHandle) {
    let state = app.state::<App>();
    let mut settings = lock(&state.settings);
    if settings.tray_notice_shown {
        return;
    }
    settings.tray_notice_shown = true;
    let _ = settings.save(&state.settings_path);
    drop(settings);
    toast(
        app,
        "Crystoleum is still running",
        "Open it from the tray",
        Tone::Info,
    );
}

fn quit(app: &AppHandle) {
    lock(&app.state::<App>().capture).stop();
    app.exit(0);
}

// Off the main thread: the capture lock is held for as long as a session takes to start or stop,
// and the window must stay responsive meanwhile.
#[tauri::command(async)]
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
    if old.output_dir != new.output_dir {
        allow_playback(&app, &new.output_dir);
    }
    *lock(&state.settings) = new.clone();

    if old.capture_differs(&new) {
        let tick = lock(&state.capture).apply(&new);
        report(&app, tick);
    } else {
        if old.replay_seconds != new.replay_seconds {
            lock(&state.capture).set_replay_length(new.replay_seconds);
        }
        if old.game_rules != new.game_rules {
            let tick = lock(&state.capture).tick(&new);
            report(&app, tick);
        }
    }
    if old.stats != new.stats
        && let Some(stats) = state.stats
    {
        stats.refresh();
    }
    if old.vulkan_overlay != new.vulkan_overlay {
        ingame::set(&app, new.vulkan_overlay)?;
    }
    if old.hotkeys != new.hotkeys {
        register_hotkeys(&app);
    }
    if let Some(toast) = state.toast {
        toast.set_corner(new.notification_position);
    }
    notify(&app);
    Ok(snapshot(&app))
}

#[tauri::command(async)]
fn reset_settings(app: AppHandle, state: State<'_, App>) -> Result<Snapshot, String> {
    let default_output = app
        .path()
        .video_dir()
        .map_err(|e| e.to_string())?
        .join("Crystoleum");
    let default_buffer = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("buffer");
    let settings = lock(&state.settings).reset(default_output, default_buffer);
    set_settings(app, state, settings)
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
fn toggle_pause(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::TogglePause)
}

#[tauri::command(async)]
fn take_screenshot(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::Screenshot)
}

#[tauri::command(async)]
fn toggle_desktop_audio(app: AppHandle) -> Result<(), String> {
    perform(&app, Action::ToggleDesktopAudio)
}

#[tauri::command(async)]
fn list_sources() -> Sources {
    let mut windows: Vec<WindowChoice> = crystoleum_engine::windows()
        .into_iter()
        .map(|w| WindowChoice {
            exe: w.exe,
            title: w.title,
        })
        .collect();
    windows.sort_by_key(|w| w.exe.to_lowercase());
    Sources {
        monitors: crystoleum_engine::monitors()
            .into_iter()
            .map(|m| MonitorChoice {
                name: capture::monitor_name(&m),
                index: m.index,
                width: m.width,
                height: m.height,
                primary: m.primary,
            })
            .collect(),
        windows,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MicrophoneChoice {
    id: String,
    name: String,
    default: bool,
}

#[tauri::command(async)]
fn list_microphones() -> Result<Vec<MicrophoneChoice>, String> {
    let devices = crystoleum_engine::microphones().map_err(|e| e.message())?;
    Ok(devices
        .into_iter()
        .map(|m| MicrophoneChoice {
            id: m.id,
            name: m.name,
            default: m.default,
        })
        .collect())
}

/// JPEG of what's being captured right now. Empty until the first frame has arrived.
#[tauri::command(async)]
fn preview_frame(state: State<'_, App>) -> Result<tauri::ipc::Response, String> {
    let target = lock(&state.capture)
        .target()
        .ok_or("Nothing is being captured")?;
    let mut slot = lock(&state.preview);
    if slot.as_ref().is_none_or(|(of, _, _)| *of != target) {
        let preview = Preview::new(target, 480).map_err(|e| e.message())?;
        *slot = Some((target, preview, Instant::now()));
    }
    let (_, preview, used) = slot.as_mut().expect("the preview was just set");
    *used = Instant::now();
    let frame = preview.frame().map_err(|e| e.message())?;
    Ok(tauri::ipc::Response::new(
        frame.unwrap_or_default().to_vec(),
    ))
}

/// Loudest the desktop audio and the microphones have been since the last call, 0 to 1.
#[tauri::command]
fn audio_levels(state: State<'_, App>) -> (f32, f32) {
    state.levels.take()
}

/// The codecs this computer's graphics card can record in.
#[tauri::command(async)]
fn list_codecs() -> Vec<settings::Codec> {
    crystoleum_engine::codecs()
        .into_iter()
        .map(settings::Codec::from_engine)
        .collect()
}

/// The codecs among them that it can record with ten bits per colour channel.
#[tauri::command(async)]
fn list_ten_bit_codecs() -> Vec<settings::Codec> {
    crystoleum_engine::ten_bit_codecs()
        .into_iter()
        .map(settings::Codec::from_engine)
        .collect()
}

/// Programs that have sound right now or had it earlier, for choosing which ones to record.
#[tauri::command(async)]
fn list_audio_programs() -> Result<Vec<String>, String> {
    crystoleum_engine::audio_programs().map_err(|e| e.message())
}

#[tauri::command(async)]
fn list_games() -> Vec<String> {
    games::installed()
}

/// PNG of a game's icon: its own program's once the game has been seen running, until then
/// the one its launcher registered. Made once, then read from the cache.
#[tauri::command(async)]
fn game_icon(
    app: AppHandle,
    state: State<'_, App>,
    name: String,
) -> Result<tauri::ipc::Response, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("icons");
    let stem = games::folder_name(&name);
    let own = dir.join(format!("{stem}.program.png"));
    let read = |path: &std::path::Path| {
        std::fs::read(path)
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    };
    if own.is_file() {
        return read(&own);
    }
    let (source, cached) = match lock(&state.capture).icon_source(&name).ok_or("No icon")? {
        games::Icon::Program(program) => (program, own),
        games::Icon::File(file) => (file, dir.join(format!("{stem}.png"))),
        games::Icon::Picture(picture) => return read(&picture),
    };
    if !cached.is_file() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        media::icon(&source, &cached).map_err(|e| e.message())?;
    }
    read(&cached)
}

/// The games whose matches can be recorded one by one.
#[tauri::command]
fn list_match_games() -> Vec<&'static str> {
    matches::SUPPORTED.to_vec()
}

/// Lets the window play the clips in `dir`. The window can only load files from folders it has
/// been given this way.
fn allow_playback(app: &AppHandle, dir: &std::path::Path) {
    let _ = app.asset_protocol_scope().allow_directory(dir, true);
}

/// Remembers what belongs to a clip that was just saved: the moments bookmarked in it, and
/// where its muted sound is kept and until when.
fn keep_marks(app: &AppHandle, saved: &Saved) {
    if let Some(earlier) = &saved.replaces {
        clips::supersede(&app.state::<App>(), earlier, &saved.path);
    }
    if saved.marks.is_empty() && saved.kept.is_none() && saved.tracks.is_none() {
        return;
    }
    let state = app.state::<App>();
    let mut settings = lock(&state.settings);
    if !saved.marks.is_empty() {
        settings
            .bookmarks
            .insert(saved.path.clone(), saved.marks.clone());
    }
    if let Some(tracks) = &saved.tracks {
        settings.tracks.insert(saved.path.clone(), tracks.clone());
    }
    if let Some(file) = &saved.kept {
        let expires = clips::now() + settings.keep_muted_hours as u64 * 3600;
        settings.kept_audio.insert(
            saved.path.clone(),
            settings::KeptAudio {
                file: file.clone(),
                expires,
                tracks: saved.kept_tracks.clone(),
            },
        );
    }
    let _ = settings.save(&state.settings_path);
}

/// Shows what a capture check did by itself, such as a recording that started or ended with
/// its game.
fn report(app: &AppHandle, tick: Tick) {
    if !tick.changed && tick.failed.is_none() {
        return;
    }
    let state = app.state::<App>();
    if let Some(toast) = state.toast {
        toast.set_recording(lock(&state.capture).is_recording());
    }
    notify(app);
    if tick.recording_started {
        toast(app, "Recording started", "", Tone::Recording);
    }
    if let Some(saved) = tick.saved {
        keep_marks(app, &saved);
        clips::enforce_limit(&lock(&state.settings).clone());
        toast(app, "Recording saved", &clock(saved.seconds), Tone::Done);
        let _ = app.emit("saved", saved);
    }
    if let Some(message) = tick.failed {
        log::warn!("{message}");
        toast(app, &message, "", Tone::Failure);
        let _ = app.emit("failed", &message);
    }
}

/// Keeps capture in line with what's open: windows closing and reopening, games starting and
/// stopping.
fn watch_source(app: AppHandle) {
    std::thread::Builder::new()
        .name("crystoleum-watch".into())
        .spawn(move || {
            let mut matches = matches::Matches::new();
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let state = app.state::<App>();
                let settings = lock(&state.settings).clone();
                // Asked before the lock is taken: it's a request to the game, which can be slow.
                let playing = matches.playing(&settings);
                let tick = {
                    let mut capture = lock(&state.capture);
                    capture.set_playing(playing);
                    capture.tick(&settings)
                };
                report(&app, tick);
                let game_open = lock(&state.capture).game_open();
                panel::keep_ready(&app, game_open);
                clips::expire_kept(&state);
                // Nobody is looking at the preview any more: stop capturing for it.
                let mut preview = lock(&state.preview);
                if preview
                    .as_ref()
                    .is_some_and(|(_, _, used)| used.elapsed() > Duration::from_secs(5))
                {
                    *preview = None;
                }
            }
        })
        .expect("spawn watch thread");
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // Reaching here means no other copy took the command line: there is nothing to quit.
    if std::env::args().any(|arg| arg == QUIT) {
        std::process::exit(0);
    }
    log::info!(
        "crystoleum {} on {}, encoders {:?}",
        app.package_info().version,
        windows_version(),
        crystoleum_engine::codecs()
    );
    let handle = app.handle().clone();
    let settings_path = app.path().app_config_dir()?.join("settings.json");
    let cache_dir = app.path().app_cache_dir()?;
    let settings = Settings::load(
        &settings_path,
        app.path().video_dir()?.join("Crystoleum"),
        cache_dir.join("buffer"),
    );
    let levels = Arc::new(AudioLevels::default());
    app.manage(updates::Updates::default());
    app.manage(App {
        settings: Mutex::new(settings.clone()),
        settings_path,
        capture: Mutex::new(Capture::new(cache_dir, levels.clone())),
        levels,
        hotkey_errors: Mutex::new(Vec::new()),
        preview: Mutex::new(None),
        pending_clip: Mutex::new(None),
        panel: panel::Panel::default(),
        stats: stats::Stats::start(handle.clone()).ok(),
        changes: tokio::sync::watch::Sender::new(()),
        toast: Toast::start(settings.notification_position).ok(),
    });
    keyhook::start({
        let app = handle.clone();
        move |action| {
            log::info!("{action:?} by keyboard hook");
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || perform(&app, action));
        }
    });
    register_hotkeys(&handle);
    allow_playback(&handle, &settings.output_dir);
    remote::serve(handle.clone());
    // Again at every start: the app may have been moved or updated since.
    if let Err(e) = ingame::set(&handle, settings.vulkan_overlay) {
        log::warn!("vulkan overlay: {e}");
    }
    if let Some(stats) = handle.state::<App>().stats {
        stats.refresh();
    }

    let args: Vec<String> = std::env::args().collect();
    let startup_action = cli_action(&args);

    // Starting capture takes a few hundred milliseconds; don't hold up the window for it.
    tauri::async_runtime::spawn_blocking({
        let handle = handle.clone();
        move || {
            let tick = lock(&handle.state::<App>().capture).apply(&settings);
            report(&handle, tick);
            if let Some(action) = startup_action {
                let _ = perform(&handle, action);
            }
            watch_source(handle);
        }
    });

    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Crystoleum", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "save", "Save replay", true, None::<&str>)?,
            &MenuItem::with_id(app, "record", "Toggle recording", true, None::<&str>)?,
            &MenuItem::with_id(app, "screenshot", "Take screenshot", true, None::<&str>)?,
            &MenuItem::with_id(app, "snip", "Snip", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().ok_or("missing app icon")?.clone())
        .tooltip("Crystoleum")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let action = match event.id().as_ref() {
                "open" => return show_window(app),
                "quit" => return quit(app),
                "save" => Action::SaveReplay,
                "record" => Action::ToggleRecording,
                "screenshot" => Action::Screenshot,
                "snip" => Action::Snip,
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
    updates::start(app.handle());
    Ok(())
}

/// Name, release and build of Windows, as Settings > System > About shows them.
fn windows_version() -> String {
    let Ok(key) =
        windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
    else {
        return "unknown Windows".into();
    };
    let value = |name| key.get_string(name).unwrap_or_default();
    let build = value("CurrentBuild");
    // `ProductName` still says Windows 10 on 11, which starts at build 22000.
    let name = if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        "Windows 11"
    } else {
        "Windows 10"
    };
    format!("{name} {} build {build}", value("DisplayVersion"))
}

/// Writes panics to the log before the default handler runs, so a crash on someone else's PC
/// leaves its reason behind.
fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        default(info);
    }));
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, account] = &args[..]
        && flag == access::FLAG
    {
        std::process::exit(access::grant(account) as i32);
    }
    log_panics();
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("crystoleum".into()),
                    },
                ))
                .level(log::LevelFilter::Info)
                .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
                .max_file_size(2_000_000)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(3))
                .build(),
        )
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|arg| arg == QUIT) {
                return quit(app);
            }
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
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Started with Windows, it goes straight to the tray.
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_settings,
            reset_settings,
            save_replay,
            toggle_recording,
            toggle_mic,
            toggle_desktop_audio,
            take_screenshot,
            toggle_pause,
            panel::overlay_ready,
            open_main,
            take_pending_clip,
            panel::close_overlay,
            list_sources,
            list_microphones,
            list_games,
            list_match_games,
            game_icon,
            list_audio_programs,
            list_codecs,
            list_ten_bit_codecs,
            audio_levels,
            preview_frame,
            clips::list_clips,
            clips::clip_thumbnail,
            clips::clip_seconds,
            clips::share_plan,
            clips::export_clip,
            montage::montage_clip,
            clips::drag_clips,
            clips::edit_clip,
            clips::open_clip,
            clips::reveal_clip,
            updates::update_status,
            updates::check_for_update,
            updates::install_update,
            clips::export_clips,
            clips::open_folder,
            open_logs,
            get_stream_deck_plugin,
            open_changelog,
            uninstall_app,
            frame_access,
            request_frame_access,
            clips::delete_clip,
            clips::clip_tracks,
            clips::mix_clip,
            clips::compress_clip,
            clips::recover_audio,
            clips::join_clips,
            clips::rename_clip,
            clips::set_favourite,
            clips::copy_clips,
        ])
        .setup(setup)
        .build(tauri::generate_context!())
        .expect("failed to start Crystoleum")
        .run(|app, event| match event {
            // Closing the last window leaves the app in the tray; only Quit ends it.
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::WindowEvent {
                label,
                event: WindowEvent::Destroyed,
                ..
            } if label == "main" => window_closed(app),
            RunEvent::WindowEvent {
                label,
                event: WindowEvent::Destroyed,
                ..
            } if label == panel::LABEL => panel::destroyed(app),
            RunEvent::Exit => lock(&app.state::<App>().capture).stop(),
            _ => {}
        });
}
