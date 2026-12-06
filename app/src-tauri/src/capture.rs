use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iterum_engine::{
    AudioLayout, AudioSource, CaptureOptions, CaptureTarget, Session, WindowInfo,
};
use serde::Serialize;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::games::Library;
use crate::settings::{Settings, Source};

/// Owns the capture session and decides when one needs to exist: while instant replay is on, or
/// for as long as a recording runs.
#[derive(Default)]
pub struct Capture {
    session: Option<Session>,
    /// Where instant replay keeps its buffer files.
    buffer_dir: PathBuf,
    /// The window being captured, when the source is a window.
    window: Option<isize>,
    /// The monitor being captured because a game is on it, when the source is games.
    monitor: Option<u32>,
    library: Library,
    /// The game that's open, or the one the captured window belongs to. Clips are filed under it.
    game: Option<String>,
    /// Where the recording in progress is being written.
    recording_path: Option<PathBuf>,
    mic_muted: Arc<AtomicBool>,
    /// What capture is waiting for before it can start.
    waiting: Option<Missing>,
    /// Why capture isn't running although it should be.
    error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub capturing: bool,
    pub recording: bool,
    pub mic_muted: bool,
    /// How much instant replay currently holds.
    pub buffered_seconds: f64,
    /// Size of the file that saving the replay right now would write.
    pub buffered_bytes: u64,
    /// The disk limit, not the chosen length, is deciding how much replay is kept.
    pub replay_limited: bool,
    /// What's being produced, while capture runs.
    pub video: Option<Video>,
    /// The game clips are currently filed under.
    pub game: Option<String>,
    /// What capture is waiting for: a program's name, or "a game".
    pub waiting: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub path: PathBuf,
    pub seconds: f64,
}

/// What a source setting points at right now.
struct Target {
    target: CaptureTarget,
    size: (u32, u32),
    /// Process to take audio from, for a window source.
    pid: Option<u32>,
    game: Option<String>,
}

/// What a source needs to be open before it can be captured.
enum Missing {
    Game,
    Program(String),
}

impl Missing {
    fn label(&self) -> String {
        match self {
            Self::Game => "a game".into(),
            Self::Program(exe) => exe.clone(),
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Game => "No game is running".into(),
            Self::Program(exe) => format!("{exe} isn't running"),
        }
    }
}

/// Index and desktop resolution of a monitor, or of the primary one if that monitor is gone.
fn monitor(index: u32) -> (u32, (u32, u32)) {
    let monitors = iterum_engine::monitors();
    monitors
        .iter()
        .find(|m| m.index == index)
        .or(monitors.first())
        .map_or((0, (1920, 1080)), |m| (m.index, (m.width, m.height)))
}

/// A program can have several windows; the one that was picked is preferred.
fn find_window<'a>(windows: &'a [WindowInfo], exe: &str, title: &str) -> Option<&'a WindowInfo> {
    let mut matches = windows
        .iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(exe) && w.width > 0);
    matches
        .clone()
        .find(|w| w.title == title)
        .or_else(|| matches.next())
}

/// Most disk space instant replay may use: a quarter of what's free on the buffer's drive.
fn replay_disk_limit(dir: &Path) -> windows::core::Result<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None)? };
    Ok(free / 4)
}

impl Capture {
    pub fn new(buffer_dir: PathBuf) -> Self {
        Self {
            buffer_dir,
            ..Default::default()
        }
    }

    /// Size of the picture a source produces: the monitor's, or the window's. Falls back to the
    /// primary monitor while a window or game isn't open.
    pub fn source_size(&self, source: &Source) -> (u32, u32) {
        match source {
            Source::Screen { monitor: index } => monitor(*index).1,
            Source::Games => monitor(self.monitor.unwrap_or(0)).1,
            Source::Window { exe, title } => {
                find_window(&iterum_engine::windows(), exe, title)
                    .map_or_else(|| monitor(0).1, |w| (w.width, w.height))
            }
        }
    }

    /// Finds the monitor or window a source names.
    fn resolve(&mut self, source: &Source) -> Result<Target, Missing> {
        let windows = iterum_engine::windows();
        self.library.refresh(&windows);
        match source {
            Source::Screen { monitor: index } => {
                let (index, size) = monitor(*index);
                Ok(Target {
                    target: CaptureTarget::Monitor(index),
                    size,
                    pid: None,
                    game: self.library.running(&windows).map(|game| game.name),
                })
            }
            Source::Games => {
                let game = self.library.running(&windows).ok_or(Missing::Game)?;
                let (index, size) = monitor(game.monitor);
                Ok(Target {
                    target: CaptureTarget::Monitor(index),
                    size,
                    pid: None,
                    game: Some(game.name),
                })
            }
            Source::Window { exe, title } => {
                let window = find_window(&windows, exe, title)
                    .ok_or_else(|| Missing::Program(exe.clone()))?;
                Ok(Target {
                    target: CaptureTarget::Window(window.hwnd),
                    size: (window.width, window.height),
                    pid: Some(window.pid),
                    game: self.library.game_of(&window.path).map(str::to_string),
                })
            }
        }
    }

    pub fn status(&self) -> Status {
        let buffered = self
            .session
            .as_ref()
            .map(Session::buffered)
            .unwrap_or_default();
        Status {
            capturing: self.session.is_some(),
            recording: self.is_recording(),
            mic_muted: self.mic_muted.load(Ordering::Relaxed),
            buffered_seconds: buffered.0.as_secs_f64(),
            buffered_bytes: buffered.1,
            replay_limited: self.session.as_ref().is_some_and(Session::replay_limited),
            video: self.session.as_ref().map(|s| {
                let info = s.info();
                Video {
                    encoder: info.encoder.clone(),
                    width: info.width,
                    height: info.height,
                    fps: info.fps,
                }
            }),
            game: self.game.clone(),
            waiting: self.waiting.as_ref().map(Missing::label),
            error: self.error.clone(),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_recording)
    }

    /// Brings the session in line with `settings`: running if instant replay is on, restarted if
    /// it was already running (capture settings only apply at start).
    pub fn apply(&mut self, settings: &Settings) {
        self.stop();
        self.error = None;
        self.waiting = None;
        if settings.replay_enabled {
            self.start_replay(settings);
        }
    }

    /// Called every couple of seconds: notices a capture that failed, a captured window that
    /// closed, a window being waited for that opened, and games starting and stopping. Returns
    /// true if anything changed.
    pub fn tick(&mut self, settings: &Settings) -> bool {
        if self.session.as_ref().is_some_and(|s| !s.is_running()) {
            let session = self.session.take().expect("session was just checked");
            self.stop();
            self.error = session.stop().err().map(|e| e.message());
            return true;
        }
        match &settings.source {
            Source::Window { exe, .. } => {
                if self
                    .window
                    .is_some_and(|hwnd| !iterum_engine::window_exists(hwnd))
                {
                    self.stop();
                    self.waiting = Some(Missing::Program(exe.clone()));
                    return true;
                }
                if self.waiting.is_some() && self.session.is_none() && settings.replay_enabled {
                    self.start_replay(settings);
                    return self.session.is_some();
                }
                false
            }
            Source::Screen { .. } | Source::Games => self.follow_game(settings),
        }
    }

    /// Keeps track of the game that's open. With games as the source, capture also starts and
    /// stops with it and follows it to another monitor. A recording is never interrupted.
    fn follow_game(&mut self, settings: &Settings) -> bool {
        let windows = iterum_engine::windows();
        self.library.refresh(&windows);
        let running = self.library.running(&windows);
        let name = running.as_ref().map(|game| game.name.clone());

        if settings.source == Source::Games && !self.is_recording() {
            match (self.session.is_some(), &running) {
                (true, None) => {
                    self.stop();
                    self.waiting = Some(Missing::Game);
                    return true;
                }
                (true, Some(game)) if self.monitor != Some(game.monitor) => {
                    self.apply(settings);
                    return true;
                }
                (false, Some(_)) if settings.replay_enabled => {
                    self.start_replay(settings);
                    return self.session.is_some();
                }
                _ => {}
            }
        }
        std::mem::replace(&mut self.game, name) != self.game
    }

    /// Applies a new replay length to the running session, keeping what's already buffered.
    pub fn set_replay_length(&self, settings: &Settings) {
        if let Some(session) = self.session.as_ref().filter(|_| settings.replay_enabled) {
            session.set_replay_length(Duration::from_secs(settings.replay_seconds as u64));
        }
    }

    pub fn save_replay(&self, settings: &Settings) -> Result<Saved, String> {
        let session = self.session.as_ref().ok_or_else(|| match &self.waiting {
            Some(missing) => missing.message(),
            None => "Instant replay is off".to_string(),
        })?;
        let path = output_path(&settings.output_dir, self.game.as_deref(), "Replay")?;
        let length = session.save_replay(&path).map_err(|e| e.message())?;
        Ok(Saved {
            path,
            seconds: length.as_secs_f64(),
        })
    }

    /// Starts a recording, or stops the one in progress and returns the finished file.
    pub fn toggle_recording(&mut self, settings: &Settings) -> Result<Option<Saved>, String> {
        if let Some(path) = self.recording_path.take() {
            let session = self
                .session
                .as_ref()
                .ok_or("Capture stopped during the recording")?;
            let length = session.stop_recording().map_err(|e| e.message())?;
            if !settings.replay_enabled {
                self.stop();
            }
            return Ok(length.map(|l| Saved {
                path,
                seconds: l.as_secs_f64(),
            }));
        }

        if self.session.is_none() {
            self.start(settings, Duration::ZERO).map_err(|e| match e {
                StartError::Waiting(missing) => missing.message(),
                StartError::Failed(message) => message,
            })?;
        }
        let session = self.session.as_ref().expect("session was just started");
        let path = output_path(&settings.output_dir, self.game.as_deref(), "Recording")?;
        // A session that just started needs a moment to produce its first frame.
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match session.start_recording(&path) {
                Ok(()) => break,
                Err(e) if Instant::now() >= deadline => {
                    if !settings.replay_enabled {
                        self.stop();
                    }
                    return Err(e.message());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        self.recording_path = Some(path);
        Ok(None)
    }

    /// Flips the microphone mute and returns whether it's now muted.
    pub fn toggle_mic(&self) -> bool {
        !self.mic_muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Stops capture, finishing any recording in progress.
    pub fn stop(&mut self) {
        self.recording_path = None;
        self.window = None;
        self.monitor = None;
        self.game = None;
        if let Some(session) = self.session.take() {
            let _ = session.stop();
        }
    }

    fn start_replay(&mut self, settings: &Settings) {
        let replay = Duration::from_secs(settings.replay_seconds as u64);
        match self.start(settings, replay) {
            Ok(()) => (self.waiting, self.error) = (None, None),
            Err(StartError::Waiting(missing)) => self.waiting = Some(missing),
            Err(StartError::Failed(message)) => self.error = Some(message),
        }
    }

    fn start(&mut self, settings: &Settings, replay: Duration) -> Result<(), StartError> {
        let found = self
            .resolve(&settings.source)
            .map_err(StartError::Waiting)?;
        let video = settings.video(found.size);

        let mut audio = Vec::new();
        if settings.system_audio {
            // With a window as the source, only that program's sound belongs in the clip.
            audio.push(found.pid.map_or(AudioSource::System, AudioSource::App));
        }
        if settings.microphone {
            audio.push(AudioSource::Microphone);
        }
        let opts = CaptureOptions {
            target: found.target,
            fps: video.fps,
            height: Some(video.height),
            rate: video.rate(),
            stretch: settings.stretch,
            cursor: settings.cursor,
            audio,
            audio_layout: if settings.separate_tracks {
                AudioLayout::Separate
            } else {
                AudioLayout::Mixed
            },
            mic_muted: self.mic_muted.clone(),
        };
        let failed = |e: windows::core::Error| StartError::Failed(e.message());
        std::fs::create_dir_all(&self.buffer_dir).map_err(|e| failed(e.into()))?;
        let limit = replay_disk_limit(&self.buffer_dir).map_err(failed)?;
        let session = Session::start(opts, replay, &self.buffer_dir, limit).map_err(failed)?;
        self.session = Some(session);
        self.game = found.game;
        (self.window, self.monitor) = match (found.target, &settings.source) {
            (CaptureTarget::Window(hwnd), _) => (Some(hwnd), None),
            (CaptureTarget::Monitor(index), Source::Games) => (None, Some(index)),
            (CaptureTarget::Monitor(_), _) => (None, None),
        };
        Ok(())
    }
}

enum StartError {
    /// The source isn't open yet.
    Waiting(Missing),
    Failed(String),
}

/// `<dir>/Iterum <kind> 2026-12-06 14.03.22.mp4`, or `<dir>/<game>/<game> <kind> ...` for a clip
/// of a game. Creates the folder if needed.
fn output_path(dir: &Path, game: Option<&str>, kind: &str) -> Result<PathBuf, String> {
    let dir = game.map_or_else(|| dir.to_owned(), |game| dir.join(game));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let t = unsafe { GetLocalTime() };
    let stem = format!(
        "{} {kind} {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        game.unwrap_or("Iterum"),
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond
    );
    // Two saves within the same second get a numeric suffix instead of overwriting.
    let mut path = dir.join(format!("{stem}.mp4"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).mp4"));
        n += 1;
    }
    Ok(path)
}
