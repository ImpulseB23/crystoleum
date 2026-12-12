use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crystoleum_engine::{
    AudioInput, AudioLayout, AudioLevels, AudioSource, CaptureOptions, CaptureTarget, Finished,
    MonitorInfo, Processing, Session, Sound, WindowInfo,
};
use serde::Serialize;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::HSTRING;

use crate::games::{Icon, Library, Running};

/// Folder beside the replay buffer that holds the unmuted sound of clips, until it expires.
pub const KEPT_DIR: &str = "kept-audio";
use crate::matches::{Match, MatchKind};
use crate::settings::{AudioMode, MatchRule, Settings, Source, Tracks};

/// Owns the capture session and decides when one needs to exist: while instant replay is on, or
/// for as long as a recording runs.
#[derive(Default)]
pub struct Capture {
    game_open: bool,
    session: Option<Session>,
    /// The session is keeping an instant replay, not only writing a recording.
    replaying: bool,
    /// What the session does to its microphones in the mix.
    mic_processing: Processing,
    /// The replay saved last. One saved soon enough after it starts with all of it.
    last_replay: Option<PathBuf>,
    /// The app's own folder for what it keeps beside the clips, such as muted sound.
    cache_dir: PathBuf,
    /// Name of the monitor or program being captured.
    source: Option<String>,
    /// What the running session is capturing.
    target: Option<CaptureTarget>,
    /// The window being captured, when the source is a window or a game.
    window: Option<isize>,
    /// Size the game being captured is recorded at, when the source is games.
    frame: Option<(u32, u32)>,
    library: Library,
    /// The game being captured: the one whose window is in front on a screen source, or the one
    /// the captured window belongs to.
    game: Option<String>,
    /// The game that was last in front on a screen source, and when. A clip is only filed under
    /// a game that was actually on screen during it, not one sitting open in the background.
    in_front: Option<(String, Instant)>,
    /// When the recording in progress started.
    recording_since: Option<Instant>,
    /// Moments bookmarked in the recording in progress, in seconds from its start.
    marks: Vec<f64>,
    /// When the game being captured closed. Its replay stays for a while so that the last
    /// moments can still be saved.
    closed: Option<Instant>,
    /// The game whose rule started the recording in progress; the recording ends with it.
    auto_recording: Option<String>,
    /// The open game whose rule has already started a recording, so stopping that recording by
    /// hand doesn't start another.
    auto_recorded: Option<String>,
    /// The match being played, as the game last reported it.
    playing: Option<Match>,
    /// The recording in progress was started for the match and ends with it.
    match_recording: bool,
    /// The match being played has had its recording started, so stopping it by hand doesn't
    /// start another.
    match_seen: bool,
    /// Where the recording in progress is being written.
    recording_path: Option<PathBuf>,
    /// Where the unmuted sound of the recording in progress is being written.
    recording_kept: Option<PathBuf>,
    mic_muted: Arc<AtomicBool>,
    desktop_muted: Arc<AtomicBool>,
    levels: Arc<AudioLevels>,
    /// What capture is waiting for before it can start.
    waiting: Option<Missing>,
    /// Why capture isn't running although it should be.
    error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub capturing: bool,
    /// Instant replay is being kept right now.
    pub replaying: bool,
    pub recording: bool,
    /// How long the recording in progress is so far, with pauses left out.
    pub recorded_seconds: Option<f64>,
    pub paused: bool,
    pub mic_muted: bool,
    pub desktop_muted: bool,
    /// How much instant replay currently holds.
    pub buffered_seconds: f64,
    /// Size of the file that saving the replay right now would write.
    pub buffered_bytes: u64,
    /// The disk limit, not the chosen length, is deciding how much replay is kept.
    pub replay_limited: bool,
    /// What's being produced, while capture runs.
    pub video: Option<Video>,
    /// Name of the monitor or program being captured.
    pub source: Option<String>,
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
    /// The replay this one starts with all of, and takes the place of.
    pub replaces: Option<PathBuf>,
    /// Moments bookmarked during a recording, in seconds from its start.
    pub marks: Vec<f64>,
    /// The sound as it would have been without the desktop mute, if that was on during the
    /// clip and muted sound is being kept.
    pub kept: Option<PathBuf>,
    /// What its sound tracks hold, if it has more than one.
    #[serde(skip)]
    pub tracks: Option<Tracks>,
    /// The same for `kept`.
    #[serde(skip)]
    pub kept_tracks: Option<Tracks>,
}

/// What a periodic check did by itself, for the caller to show.
#[derive(Default)]
pub struct Tick {
    pub changed: bool,
    /// A game's rule started a recording.
    pub recording_started: bool,
    /// A recording that started with a game ended with it.
    pub saved: Option<Saved>,
    pub failed: Option<String>,
}

/// What a source setting points at right now.
struct Target {
    target: CaptureTarget,
    name: String,
    size: (u32, u32),
    /// Process to take audio from, for a window source.
    pid: Option<u32>,
    game: Option<String>,
    /// Size to record at, if not the source's own.
    frame: Option<(u32, u32)>,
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

/// The monitor at `index`, or the primary one if that monitor is gone.
fn monitor(index: u32) -> MonitorInfo {
    let mut monitors = crystoleum_engine::monitors();
    let at = monitors.iter().position(|m| m.index == index).unwrap_or(0);
    if monitors.is_empty() {
        return MonitorInfo {
            index: 0,
            name: None,
            width: 1920,
            height: 1080,
            primary: true,
        };
    }
    monitors.swap_remove(at)
}

/// The size a game is recorded at: its monitor's when it fills the monitor, so that a game
/// running at a stretched resolution is recorded the way it looks, and the window's otherwise.
fn game_frame(game: &Running) -> (u32, u32) {
    if game.fullscreen || game.size.0 == 0 {
        let monitor = monitor(game.monitor);
        (monitor.width, monitor.height)
    } else {
        game.size
    }
}

/// A monitor's model name, or its number if it doesn't report one.
pub fn monitor_name(monitor: &MonitorInfo) -> String {
    monitor
        .name
        .clone()
        .unwrap_or_else(|| format!("Screen {}", monitor.index + 1))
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

/// Bytes free on the drive `dir` is on. The folder itself doesn't have to exist yet.
pub fn free_space(dir: &Path) -> windows::core::Result<u64> {
    let existing = dir.ancestors().find(|path| path.is_dir()).unwrap_or(dir);
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(existing), Some(&mut free), None, None)? };
    Ok(free)
}

/// Most disk space instant replay may use: a quarter of what's free on the buffer's drive.
fn replay_disk_limit(dir: &Path) -> windows::core::Result<u64> {
    Ok(free_space(dir)? / 4)
}

impl Capture {
    pub fn new(cache_dir: PathBuf, levels: Arc<AudioLevels>) -> Self {
        Self {
            game_open: false,
            cache_dir,
            levels,
            ..Default::default()
        }
    }

    /// Size of the picture a source produces: the monitor's, or the window's. Falls back to the
    /// primary monitor while a window or game isn't open.
    pub fn source_size(&self, source: &Source) -> (u32, u32) {
        let size = |m: MonitorInfo| (m.width, m.height);
        match source {
            Source::Screen { monitor: index } => size(monitor(*index)),
            Source::Games => self.frame.unwrap_or_else(|| size(monitor(0))),
            Source::Window { exe, title } => find_window(&crystoleum_engine::windows(), exe, title)
                .map_or_else(|| size(monitor(0)), |w| (w.width, w.height)),
        }
    }

    /// Finds the monitor or window a source names.
    fn resolve(&mut self, source: &Source) -> Result<Target, Missing> {
        let windows = crystoleum_engine::windows();
        self.library.refresh(&windows);
        let screen = |index: u32, game: Option<String>| {
            let monitor = monitor(index);
            Target {
                target: CaptureTarget::Monitor(monitor.index),
                name: monitor_name(&monitor),
                size: (monitor.width, monitor.height),
                pid: None,
                game,
                frame: None,
            }
        };
        match source {
            Source::Screen { monitor: index } => {
                let game = self.library.in_front(&windows).map(str::to_string);
                Ok(screen(*index, game))
            }
            Source::Games => {
                let game = self
                    .library
                    .running(&windows, self.window)
                    .ok_or(Missing::Game)?;
                let frame = game_frame(&game);
                Ok(Target {
                    target: CaptureTarget::Window(game.hwnd),
                    name: game.program,
                    size: frame,
                    // Voice chat and music belong in a game clip too.
                    pid: None,
                    game: Some(game.name),
                    frame: Some(frame),
                })
            }
            Source::Window { exe, title } => {
                let window = find_window(&windows, exe, title)
                    .ok_or_else(|| Missing::Program(exe.clone()))?;
                Ok(Target {
                    target: CaptureTarget::Window(window.hwnd),
                    name: window.exe.clone(),
                    size: (window.width, window.height),
                    pid: Some(window.pid),
                    game: self.library.game_of(window.pid).map(str::to_string),
                    frame: None,
                })
            }
        }
    }

    /// See [`Library::icon_source`].
    pub fn icon_source(&self, game: &str) -> Option<Icon> {
        self.library.icon_source(game)
    }

    pub fn status(&self) -> Status {
        let buffered = self
            .session
            .as_ref()
            .filter(|_| self.replaying)
            .map(Session::buffered)
            .unwrap_or_default();
        let recorded = self.session.as_ref().and_then(Session::recorded);
        Status {
            capturing: self.session.is_some(),
            replaying: self.replaying,
            recording: self.is_recording(),
            recorded_seconds: recorded.map(|(length, _)| length.as_secs_f64()),
            paused: recorded.is_some_and(|(_, paused)| paused),
            mic_muted: self.mic_muted.load(Ordering::Relaxed),
            desktop_muted: self.desktop_muted.load(Ordering::Relaxed),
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
            source: self.source.clone(),
            game: self.game.clone(),
            waiting: self.waiting.as_ref().map(Missing::label),
            error: self.error.clone(),
        }
    }

    /// A game has a window open, in front or not.
    pub fn game_open(&self) -> bool {
        self.game_open
    }

    /// Whether a program is one of the games, going by what had a window open at the last check.
    pub fn is_game(&self, process: u32) -> bool {
        self.library.game_of(process).is_some()
    }

    /// Bytes encoded since capture last started, while it runs.
    pub fn encoded_bytes(&self) -> Option<u64> {
        self.session.as_ref().map(Session::encoded_bytes)
    }

    /// What's being captured right now, if anything.
    pub fn target(&self) -> Option<CaptureTarget> {
        self.target
    }

    pub fn is_recording(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_recording)
    }

    /// Restarts capture so that changed settings take effect.
    pub fn apply(&mut self, settings: &Settings) -> Tick {
        self.stop();
        self.error = None;
        self.waiting = None;
        Tick {
            changed: true,
            ..self.tick(settings)
        }
    }

    /// Tells capture which match is being played, if any, for the next check to act on.
    pub fn set_playing(&mut self, playing: Option<Match>) {
        self.playing = playing;
    }

    /// Brings capture in line with the settings and with what's open. Called every couple of
    /// seconds: notices a capture that failed, a captured window that closed or one being waited
    /// for that opened, and games starting and stopping.
    pub fn tick(&mut self, settings: &Settings) -> Tick {
        // Nothing is captured before the first-run setup is done.
        if !settings.welcomed {
            return Tick::default();
        }
        let added: Vec<(String, String)> = settings
            .added_games
            .iter()
            .map(|game| (game.name.clone(), game.exe.clone()))
            .collect();
        self.library.set_added(&added);
        if self.session.as_ref().is_some_and(|s| !s.is_running()) {
            let recording = self.is_recording();
            let session = self.session.take().expect("session was just checked");
            self.stop();
            let ended = session.stop().err();
            // A source that went away (the displays were rearranged) is no fault: with no error
            // set, capture starts again on the next tick.
            let lost = ended.as_ref().is_some_and(crystoleum_engine::source_lost);
            if let Some(e) = &ended {
                log::warn!("capture ended: {}", e.message());
            }
            self.error = ended.filter(|_| !lost).map(|e| e.message());
            return Tick {
                changed: true,
                failed: (lost && recording).then(|| "Recording stopped, display changed".into()),
                ..Default::default()
            };
        }
        match &settings.source {
            Source::Window { exe, .. } => Tick {
                changed: self.follow_window(settings, exe),
                ..Default::default()
            },
            Source::Screen { .. } | Source::Games => self.follow_game(settings),
        }
    }

    fn follow_window(&mut self, settings: &Settings, exe: &str) -> bool {
        if self
            .window
            .is_some_and(|hwnd| !crystoleum_engine::window_exists(hwnd))
        {
            self.stop();
            self.waiting = Some(Missing::Program(exe.to_string()));
            return true;
        }
        if self.session.is_none() && settings.replay_enabled && self.error.is_none() {
            self.start_replay(settings);
            return self.session.is_some();
        }
        false
    }

    /// Keeps track of the game that's open and applies its rule: instant replay for as long as
    /// it's open, and a recording that starts and ends with it. With games as the source,
    /// capture also follows the game to another window or size. A recording is never
    /// interrupted.
    fn follow_game(&mut self, settings: &Settings) -> Tick {
        let windows = crystoleum_engine::windows();
        self.library.refresh(&windows);
        let running = self.library.running(&windows, self.window);
        let name = running.as_ref().map(|game| game.name.clone());
        self.game_open = settings.game_features && running.is_some();
        let rule = settings.rule(name.as_deref());
        let games_only = settings.source == Source::Games;
        // On a screen source the game shown, and the one clips go under, is the one in front.
        let shown = if !settings.game_features {
            None
        } else if games_only {
            name.clone()
        } else if crystoleum_engine::own_window_in_front() {
            // Our own overlay or window in front takes nothing away from the game behind it:
            // it's still the one being played for as long as it's open.
            self.game.clone().filter(|game| {
                windows
                    .iter()
                    .any(|w| self.library.game_of(w.pid) == Some(game.as_str()))
            })
        } else {
            self.library.in_front(&windows).map(str::to_string)
        };
        if let Some(game) = &shown {
            self.in_front = Some((game.clone(), Instant::now()));
        }
        let mut tick = Tick {
            changed: self.game != shown,
            ..Default::default()
        };

        if self.auto_recording.is_some() && self.auto_recording != name {
            self.auto_recording = None;
            if self.is_recording() {
                match self.toggle(settings, None) {
                    Ok(saved) => tick.saved = saved,
                    Err(e) => tick.failed = Some(e),
                }
                tick.changed = true;
            }
        }

        if !self.is_recording() {
            let wanted =
                (!games_only || running.is_some()) && (settings.replay_enabled || rule.replay);
            // A minimized game has no size to compare; it keeps the one it had.
            let moved = games_only
                && running.as_ref().is_some_and(|game| {
                    self.window != Some(game.hwnd)
                        || (game.size.0 > 0 && self.frame != Some(game_frame(game)))
                });
            // The captured window is gone: its game closed, whatever else is still open.
            let closed = games_only
                && self
                    .window
                    .is_some_and(|hwnd| !crystoleum_engine::window_exists(hwnd));
            let lingering = self.linger(closed);
            if self.session.is_some() && (!wanted || moved) && !lingering {
                self.stop();
                tick.changed = true;
            }
            if self.session.is_none() && wanted && self.error.is_none() {
                self.start_replay(settings);
                tick.changed |= self.session.is_some();
            }
            let waiting = self.session.is_none() && games_only && settings.replay_enabled;
            tick.changed |= waiting != self.waiting.is_some();
            self.waiting = waiting.then_some(Missing::Game);
            // A replay kept after its game closed still belongs to that game.
            if !lingering {
                self.game = shown;
            }
        } else {
            self.game = shown;
        }

        if name.is_none() {
            self.auto_recorded = None;
        } else if rule.record && self.auto_recorded != name {
            self.auto_recorded = name.clone();
            if !self.is_recording() {
                match self.toggle(settings, name.clone()) {
                    Ok(_) => {
                        self.auto_recording = name.clone();
                        tick.recording_started = true;
                        tick.changed = true;
                    }
                    Err(e) => tick.failed = Some(e),
                }
            }
        }

        // A match counts once its own program has a window, and with games as the source once
        // that window is the one being captured: the recording must not start on the launcher.
        let playing = self.playing.as_ref().is_some_and(|played| {
            let wanted = match rule.matches {
                MatchRule::Off => false,
                MatchRule::All => true,
                MatchRule::Ranked => played.kind == MatchKind::Ranked,
                MatchRule::Normal => played.kind == MatchKind::Normal,
                MatchRule::Aram => played.kind == MatchKind::Aram,
            };
            let captured = running
                .as_ref()
                .is_some_and(|game| game.program.eq_ignore_ascii_case(played.program));
            wanted
                && name.as_deref() == Some(played.game)
                && windows
                    .iter()
                    .any(|w| w.exe.eq_ignore_ascii_case(played.program))
                && (!games_only || captured)
        });
        if !playing {
            self.match_seen = false;
            if std::mem::take(&mut self.match_recording) && self.is_recording() {
                match self.toggle(settings, None) {
                    Ok(saved) => tick.saved = saved,
                    Err(e) => tick.failed = Some(e),
                }
                tick.changed = true;
            }
        } else if !self.match_seen {
            self.match_seen = true;
            if !self.is_recording() {
                match self.toggle(settings, name) {
                    Ok(_) => {
                        self.match_recording = true;
                        tick.recording_started = true;
                        tick.changed = true;
                    }
                    Err(e) => tick.failed = Some(e),
                }
            }
        }
        tick
    }

    /// True for the minute after the captured game closes, while its replay is being kept.
    fn linger(&mut self, game_closed: bool) -> bool {
        const KEPT_FOR: Duration = Duration::from_secs(60);
        if !game_closed || !self.replaying {
            self.closed = None;
            return false;
        }
        self.closed.get_or_insert_with(Instant::now).elapsed() < KEPT_FOR
    }

    /// Applies a new replay length to the running session, keeping what's already buffered.
    pub fn set_replay_length(&self, seconds: u32) {
        if let Some(session) = self.session.as_ref().filter(|_| self.replaying) {
            session.set_replay_length(Duration::from_secs(seconds as u64));
        }
    }

    pub fn save_replay(&mut self, settings: &Settings) -> Result<Saved, String> {
        let held = self
            .session
            .as_ref()
            .map_or(Duration::ZERO, |s| s.buffered().0);
        let game = self.filed_under(settings, held);
        let session = self
            .session
            .as_ref()
            .filter(|_| self.replaying)
            .ok_or_else(|| match &self.waiting {
                Some(missing) => missing.message(),
                None => "Instant replay is off".to_string(),
            })?;
        let path = output_path(&settings.output_dir, game.as_deref(), "Replay", "mp4")?;
        let kept = self.kept_file(settings);
        let finished = session
            .save_replay(&path, kept.as_deref())
            .map_err(|e| e.message())?;
        let earlier = self.last_replay.replace(path.clone());
        let replaces = earlier.filter(|_| finished.joined);
        let mut saved = self.saved(path, kept, Vec::new(), finished);
        saved.replaces = replaces;
        Ok(saved)
    }

    fn saved(
        &self,
        path: PathBuf,
        kept: Option<PathBuf>,
        marks: Vec<f64>,
        finished: Finished,
    ) -> Saved {
        Saved {
            path,
            seconds: finished.length.as_secs_f64(),
            replaces: None,
            marks,
            kept: kept.filter(|_| finished.kept.is_some()),
            tracks: self.tracks(&finished.tracks),
            kept_tracks: finished.kept.and_then(|sounds| self.tracks(&sounds)),
        }
    }

    /// What to call the sound tracks of a file: a game by its name, another program by what it
    /// calls itself, and microphones numbered when there are several.
    fn tracks(&self, sounds: &[Sound]) -> Option<Tracks> {
        if sounds.len() < 2 {
            return None;
        }
        let mics = sounds.iter().filter(|s| **s == Sound::Microphone).count();
        let mut mic = 0;
        let named = sounds.iter().filter(|s| **s != Sound::Mix);
        let microphones = named
            .enumerate()
            .filter(|(_, s)| **s == Sound::Microphone)
            .map(|(index, _)| index)
            .collect();
        let names = sounds
            .iter()
            .filter_map(|sound| match sound {
                Sound::Mix => None,
                Sound::Microphone => {
                    mic += 1;
                    Some(if mics > 1 {
                        format!("Microphone {mic}")
                    } else {
                        "Microphone".to_string()
                    })
                }
                Sound::Program(program) => Some(match self.library.game_of(program.pid) {
                    Some(game) => game.to_string(),
                    None => program.name(),
                }),
            })
            .collect();
        Some(Tracks {
            mixed: true,
            names,
            mics: microphones,
            compressed: self.mic_processing.compress,
            suppressed: self.mic_processing.suppress,
        })
    }

    /// Starts a recording, or stops the one in progress and returns the finished file. For the
    /// user's own action: a recording they started or stopped is no longer tied to a game.
    pub fn toggle_recording(&mut self, settings: &Settings) -> Result<Option<Saved>, String> {
        self.auto_recording = None;
        self.match_recording = false;
        self.toggle(settings, None)
    }

    /// The game a clip covering the last `span` belongs under. On a screen source that's the
    /// game that was in front at some point in it; otherwise the game being captured.
    fn filed_under(&mut self, settings: &Settings, span: Duration) -> Option<String> {
        if !matches!(settings.source, Source::Screen { .. }) {
            return self.game.clone();
        }
        let windows = crystoleum_engine::windows();
        self.library.refresh(&windows);
        if let Some(game) = self.library.in_front(&windows) {
            self.in_front = Some((game.to_string(), Instant::now()));
        }
        // Clicking a button in this app takes the game out of front for a moment.
        let span = span.max(Duration::from_secs(10));
        self.in_front
            .as_ref()
            .filter(|(_, at)| at.elapsed() <= span)
            .map(|(game, _)| game.clone())
    }

    /// `game` files the recording under a game from the start; otherwise it goes under whichever
    /// game was on screen.
    fn toggle(
        &mut self,
        settings: &Settings,
        game: Option<String>,
    ) -> Result<Option<Saved>, String> {
        if let Some(mut path) = self.recording_path.take() {
            let session = self
                .session
                .as_ref()
                .ok_or("Capture stopped during the recording")?;
            let stopped = session.stop_recording().map_err(|e| e.message())?;
            let kept = self.recording_kept.take();
            // A game that came to the front after the recording started still gets the file.
            let since = self
                .recording_since
                .take()
                .map_or(Duration::ZERO, |at| at.elapsed());
            if let Some(game) = self.filed_under(settings, since)
                && path.parent() != Some(settings.output_dir.join(&game).as_path())
                && let Ok(target) =
                    output_path(&settings.output_dir, Some(&game), "Recording", "mp4")
                && std::fs::rename(&path, &target).is_ok()
            {
                path = target;
            }
            if !self.replaying {
                self.stop();
            }
            let marks = std::mem::take(&mut self.marks);
            return Ok(stopped.map(|finished| self.saved(path, kept, marks, finished)));
        }

        let own_session = self.session.is_none();
        if own_session {
            self.start(settings, Duration::ZERO).map_err(|e| match e {
                StartError::Waiting(missing) => missing.message(),
                StartError::Failed(message) => message,
            })?;
        }
        let game = match game {
            Some(game) => Some(game),
            None => self.filed_under(settings, Duration::ZERO),
        };
        let path = output_path(&settings.output_dir, game.as_deref(), "Recording", "mp4")?;
        let kept = self.kept_file(settings);
        let session = self.session.as_ref().expect("session was just started");
        // A session that just started needs a moment to produce its first frame.
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match session.start_recording(&path, kept.as_deref()) {
                Ok(()) => break,
                Err(e) if Instant::now() >= deadline => {
                    if own_session {
                        self.stop();
                    }
                    return Err(e.message());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        self.recording_path = Some(path);
        self.recording_kept = kept;
        self.recording_since = Some(Instant::now());
        self.marks.clear();
        Ok(None)
    }

    /// A new file for a clip's unmuted sound, if muted sound is being kept. It lives in the
    /// app's own folder, away from the clips, so that sharing a clip never shares it.
    fn kept_file(&self, settings: &Settings) -> Option<PathBuf> {
        if settings.keep_muted_hours == 0 {
            return None;
        }
        let dir = self.cache_dir.join(KEPT_DIR);
        std::fs::create_dir_all(&dir).ok()?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis();
        Some(dir.join(format!("{stamp}.mp4")))
    }

    /// What a screenshot should show and where it goes: the source's monitor or window at this
    /// moment, filed under the game that's open.
    pub fn screenshot_target(
        &mut self,
        settings: &Settings,
    ) -> Result<(CaptureTarget, PathBuf), String> {
        let found = self
            .resolve(&settings.source)
            .map_err(|missing| missing.message())?;
        Ok((found.target, self.screenshot_path(settings)?))
    }

    /// Where a new screenshot goes: with the game being captured, if there is one.
    pub fn screenshot_path(&mut self, settings: &Settings) -> Result<PathBuf, String> {
        let game = self.filed_under(settings, Duration::ZERO);
        output_path(&settings.output_dir, game.as_deref(), "Screenshot", "png")
    }

    /// Marks this moment of the recording in progress, to find it again later.
    pub fn bookmark(&mut self) -> Result<(), String> {
        let (length, _) = self
            .session
            .as_ref()
            .and_then(Session::recorded)
            .ok_or("Bookmarks are for recordings")?;
        self.marks.push(length.as_secs_f64());
        Ok(())
    }

    /// Pauses the recording in progress, or carries it on. Returns whether it's now paused.
    pub fn toggle_pause(&self) -> Result<bool, String> {
        let session = self.session.as_ref().ok_or("Nothing is being recorded")?;
        let (_, paused) = session.recorded().ok_or("Nothing is being recorded")?;
        if paused {
            session.resume_recording();
        } else {
            session.pause_recording();
        }
        Ok(!paused)
    }

    /// Flips the microphone mute and returns whether it's now muted.
    pub fn toggle_mic(&self) -> bool {
        !self.mic_muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Flips the desktop audio mute and returns whether it's now muted.
    pub fn toggle_desktop_audio(&self) -> bool {
        !self.desktop_muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Stops capture, finishing any recording in progress.
    pub fn stop(&mut self) {
        self.recording_path = None;
        self.recording_kept = None;
        self.recording_since = None;
        self.replaying = false;
        self.source = None;
        self.target = None;
        self.window = None;
        self.frame = None;
        self.game = None;
        if let Some(session) = self.session.take() {
            let _ = session.stop();
        }
    }

    fn start_replay(&mut self, settings: &Settings) {
        let replay = Duration::from_secs(settings.replay_seconds as u64);
        match self.start(settings, replay) {
            Ok(()) => {
                self.replaying = true;
                (self.waiting, self.error) = (None, None);
            }
            Err(StartError::Waiting(missing)) => self.waiting = Some(missing),
            Err(StartError::Failed(message)) => {
                log::error!("replay didn't start: {message}");
                self.error = Some(message);
            }
        }
    }

    fn start(&mut self, settings: &Settings, replay: Duration) -> Result<(), StartError> {
        let found = self
            .resolve(&settings.source)
            .map_err(StartError::Waiting)?;
        let video = settings.video(found.size);

        let input = |source, percent: u8| AudioInput {
            voice: Processing {
                echo: settings.mic_echo,
                suppress: settings.mic_suppression,
                compress: settings.mic_compressor,
            },
            source,
            volume: percent as f32 / 100.0,
        };
        let mut audio = Vec::new();
        if settings.system_audio {
            // With a window as the source, only that program's sound belongs in the clip, unless
            // every program gets a track that can be muted afterwards.
            match (
                found.pid.filter(|_| !settings.separate_tracks),
                settings.audio_mode,
            ) {
                (Some(pid), _) => audio.push(input(AudioSource::App(pid), settings.desktop_volume)),
                (None, AudioMode::All) if settings.audio_blocked.is_empty() => {
                    audio.push(input(AudioSource::System, settings.desktop_volume));
                }
                (None, AudioMode::All) => audio.push(input(
                    AudioSource::AllExcept(settings.audio_blocked.clone()),
                    settings.desktop_volume,
                )),
                (None, AudioMode::Apps) => audio.extend(
                    settings
                        .audio_apps
                        .iter()
                        .map(|app| input(AudioSource::Program(app.exe.clone()), app.volume)),
                ),
            }
        }
        if settings.microphone {
            if settings.microphones.is_empty() {
                audio.push(input(AudioSource::Microphone(None), settings.mic_volume));
            }
            let chosen = settings.microphones.iter().cloned();
            audio.extend(
                chosen.map(|id| input(AudioSource::Microphone(Some(id)), settings.mic_volume)),
            );
        }
        // A setting carried over from another computer may name a codec this one can't encode.
        let codec = Some(settings.codec.engine())
            .filter(|codec| crystoleum_engine::codecs().contains(codec))
            .unwrap_or(crystoleum_engine::Codec::H264);
        let opts = CaptureOptions {
            target: found.target,
            codec,
            keep_muted: settings.keep_muted_hours > 0,
            skip_still: settings.skip_still,
            ten_bit: settings.ten_bit,
            full_chroma: false,
            fps: video.fps,
            height: Some(video.height),
            frame: found.frame,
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
            desktop_muted: self.desktop_muted.clone(),
            levels: self.levels.clone(),
        };
        let sources = opts.audio.len();
        let failed = |e: windows::core::Error| StartError::Failed(e.message());
        let buffer = &settings.buffer_dir;
        std::fs::create_dir_all(buffer).map_err(|e| failed(e.into()))?;
        let limit = replay_disk_limit(buffer).map_err(failed)?;
        let session = Session::start(opts, replay, buffer, limit).map_err(failed)?;
        log::info!(
            "capturing {} at {}x{} {} fps, {codec:?}, {:?}, {sources} audio sources",
            found.name,
            video.width,
            video.height,
            video.fps,
            video.rate(),
        );
        self.session = Some(session);
        self.mic_processing = Processing {
            echo: settings.mic_echo,
            suppress: settings.mic_suppression,
            compress: settings.mic_compressor,
        };
        self.source = Some(found.name);
        self.target = Some(found.target);
        self.game = found.game;
        self.frame = found.frame;
        self.window = match found.target {
            CaptureTarget::Window(hwnd) => Some(hwnd),
            CaptureTarget::Monitor(_) => None,
        };
        Ok(())
    }
}

enum StartError {
    /// The source isn't open yet.
    Waiting(Missing),
    Failed(String),
}

/// `<dir>/Crystoleum <kind> 2026-12-06 14.03.22.mp4`, or `<dir>/<game>/<game> <kind> ...` for a clip
/// of a game. Creates the folder if needed.
fn output_path(
    dir: &Path,
    game: Option<&str>,
    kind: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let dir = game.map_or_else(|| dir.to_owned(), |game| dir.join(game));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let t = unsafe { GetLocalTime() };
    let stem = format!(
        "{} {kind} {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        game.unwrap_or("Crystoleum"),
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond
    );
    // Two saves within the same second get a numeric suffix instead of overwriting.
    let mut path = dir.join(format!("{stem}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).{extension}"));
        n += 1;
    }
    Ok(path)
}
