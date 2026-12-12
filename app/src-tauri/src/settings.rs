use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crystoleum_engine::RateControl;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub source: Source,
    pub codec: Codec,
    /// Ten bits per colour channel, where the codec and the graphics card have it.
    pub ten_bit: bool,
    pub replay_enabled: bool,
    pub replay_seconds: u32,
    /// Output height in lines, or 0 for the screen's own resolution.
    pub resolution: u32,
    pub fps: u32,
    /// The most the encoder may spend, in megabits per second. Scenes that need less take less.
    /// 0 follows what's recommended for the resolution and frame rate.
    pub bitrate_mbps: u32,
    /// Fill the frame when a game runs at a different aspect ratio (stretched res).
    pub stretch: bool,
    pub cursor: bool,
    pub system_audio: bool,
    /// Record every program's sound, or only the chosen ones.
    pub audio_mode: AudioMode,
    /// The programs recorded in `Apps` mode, each with its own volume.
    pub audio_apps: Vec<AppAudio>,
    /// Programs whose sound is never recorded while everything else is, by file name.
    pub audio_blocked: Vec<String>,
    /// How long the sound of a clip made with desktop audio muted can still be recovered, in
    /// hours. 0 keeps nothing.
    pub keep_muted_hours: u32,
    /// Clips whose muted sound is being kept: where, and until when (seconds since 1970).
    pub kept_audio: BTreeMap<PathBuf, KeptAudio>,
    /// How loud desktop audio and the microphones go into the recording, in percent.
    pub desktop_volume: u8,
    pub mic_volume: u8,
    /// Even out the microphone as it's recorded.
    pub mic_compressor: bool,
    /// Take the room out of the microphone as it's recorded.
    pub mic_suppression: bool,
    /// Take what the speakers play out of the microphone as it's recorded.
    pub mic_echo: bool,
    pub microphone: bool,
    /// Recording devices to use, by id. Empty means whichever one is the default.
    pub microphones: Vec<String>,
    /// One audio track per source instead of a single mixed track.
    pub separate_tracks: bool,
    pub output_dir: PathBuf,
    /// Record no frame for a moment in which the picture hasn't changed.
    pub skip_still: bool,
    /// Where instant replay keeps what it's holding. It's written to the whole time, so this
    /// decides which drive that lands on.
    pub buffer_dir: PathBuf,
    /// What happens by itself while a particular game is open, by the game's name.
    pub game_rules: BTreeMap<String, GameRule>,
    /// Clips marked to keep. Automatic clean-up never removes them.
    pub favourites: BTreeSet<PathBuf>,
    /// Moments marked while recording, in seconds from the start of each recording.
    pub bookmarks: BTreeMap<PathBuf, Vec<f64>>,
    /// What the sound tracks of a clip hold, for clips recorded with separate tracks.
    pub tracks: BTreeMap<PathBuf, Tracks>,
    /// Show the small confirmation that appears on screen after an action.
    pub notifications: bool,
    /// Where on the screen it shows.
    pub notification_position: Corner,
    pub stats: Stats,
    /// Draw the overlay inside Vulkan games, where its windows can't always be seen.
    pub vulkan_overlay: bool,
    /// Everything to do with games: finding them, filing clips under them, their rules and
    /// recording only the game. Off for someone who just records their screen.
    pub game_features: bool,
    /// Games the launchers don't list, recognised by their program's file name.
    pub added_games: Vec<AddedGame>,
    /// Most the clips folder may hold, in gigabytes; the oldest clips go first. 0 for no limit.
    pub storage_limit_gb: u32,
    pub hotkeys: Hotkeys,
    /// The first-run notice has been dismissed.
    pub welcomed: bool,
    /// The tour of the window has been seen or skipped.
    pub toured: bool,
    /// The "still running in the tray" notice has been shown once.
    pub tray_notice_shown: bool,
}

/// The numbers shown over the game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stats {
    pub enabled: bool,
    /// Hide them while anything but a game is in front.
    pub only_in_games: bool,
    pub corner: Corner,
    /// Text size in percent.
    pub size: u32,
    /// In percent.
    pub opacity: u32,
    pub items: Vec<Stat>,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            enabled: false,
            only_in_games: true,
            corner: Corner::TopLeft,
            size: 100,
            opacity: 90,
            items: vec![
                Stat::Fps,
                Stat::Low,
                Stat::Gpu,
                Stat::GpuTemperature,
                Stat::Cpu,
            ],
        }
    }
}

/// One of the numbers, in the order they're listed on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stat {
    Fps,
    Low,
    FrameTime,
    Gpu,
    GpuTemperature,
    GpuMemory,
    GpuPower,
    Cpu,
    Memory,
    Bitrate,
    Replay,
    Recording,
}

impl Stat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fps => "FPS",
            Self::Low => "1% low",
            Self::FrameTime => "Frame time",
            Self::Gpu => "GPU",
            Self::GpuTemperature => "GPU temp",
            Self::GpuMemory => "VRAM",
            Self::GpuPower => "GPU power",
            Self::Cpu => "CPU",
            Self::Memory => "RAM",
            Self::Bitrate => "Bitrate",
            Self::Replay => "Replay",
            Self::Recording => "Recording",
        }
    }
}

/// A corner of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::TopLeft,
            2 => Self::BottomLeft,
            3 => Self::BottomRight,
            _ => Self::TopRight,
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioMode {
    #[default]
    All,
    Apps,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAudio {
    /// File name of the program, e.g. `Spotify.exe`.
    pub exe: String,
    /// Percent.
    pub volume: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedGame {
    pub name: String,
    /// File name of the game's program, e.g. `javaw.exe`.
    pub exe: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameRule {
    /// Keep instant replay while the game is open, even if instant replay is otherwise off.
    pub replay: bool,
    /// Record from the moment the game opens until it closes.
    pub record: bool,
    /// Record each match as its own file, for the games that can say when one is on.
    pub matches: MatchRule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptAudio {
    pub file: PathBuf,
    pub expires: u64,
    /// What its sound tracks hold, which the clip's are replaced with.
    #[serde(default)]
    pub tracks: Option<Tracks>,
}

/// The sound tracks of a clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedTracks")]
pub struct Tracks {
    /// The first track is the mix of the others, which `names` leaves out.
    pub mixed: bool,
    pub names: Vec<String>,
    /// Which of `names` are microphones.
    pub mics: Vec<usize>,
    /// The microphones were evened out in the mix. Their own tracks never are.
    pub compressed: bool,
    /// The room was taken out of the microphones in the mix.
    pub suppressed: bool,
}

impl Tracks {
    /// What was done to the microphones in the mix.
    pub fn processing(&self) -> crystoleum_engine::Processing {
        crystoleum_engine::Processing {
            echo: false,
            suppress: self.suppressed,
            compress: self.compressed,
        }
    }
}

/// Clips made before there was a mix only have a list of names.
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedTracks {
    Names(Vec<String>),
    Tracks {
        mixed: bool,
        names: Vec<String>,
        #[serde(default)]
        mics: Vec<usize>,
        #[serde(default)]
        compressed: bool,
        #[serde(default)]
        suppressed: bool,
    },
}

impl From<SavedTracks> for Tracks {
    fn from(saved: SavedTracks) -> Self {
        match saved {
            SavedTracks::Names(names) => Self {
                mixed: false,
                names,
                mics: Vec::new(),
                compressed: false,
                suppressed: false,
            },
            SavedTracks::Tracks {
                mixed,
                names,
                mics,
                compressed,
                suppressed,
            } => Self {
                mixed,
                names,
                mics,
                compressed,
                suppressed,
            },
        }
    }
}

/// Which of a game's matches are recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchRule {
    #[default]
    Off,
    All,
    Ranked,
    Normal,
    Aram,
}

/// How recordings are compressed. Newer codecs make smaller files but play in fewer places.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub fn engine(self) -> crystoleum_engine::Codec {
        match self {
            Self::H264 => crystoleum_engine::Codec::H264,
            Self::Hevc => crystoleum_engine::Codec::Hevc,
            Self::Av1 => crystoleum_engine::Codec::Av1,
        }
    }

    pub fn from_engine(codec: crystoleum_engine::Codec) -> Self {
        match codec {
            crystoleum_engine::Codec::H264 => Self::H264,
            crystoleum_engine::Codec::Hevc => Self::Hevc,
            crystoleum_engine::Codec::Av1 => Self::Av1,
        }
    }
}

/// What gets captured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    /// A whole monitor; 0 is the primary one.
    Screen { monitor: u32 },
    /// One program's window, found again by its file name each time capture starts.
    Window { exe: String, title: String },
    /// The monitor a game is on, for as long as one is open.
    Games,
}

impl Default for Source {
    fn default() -> Self {
        Self::Screen { monitor: 0 }
    }
}

/// What the video settings come to on a given screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub mbps: u32,
    /// The bitrate suggested for this resolution and frame rate.
    pub recommended: u32,
}

/// The H.264 quantizer the encoder may not go below. At 10 a recording is close to the screen,
/// so in busy scenes it is the bitrate that decides the quality.
const QUANTIZER: u32 = 10;

pub const MIN_MBPS: u32 = 2;
pub const MAX_MBPS: u32 = 400;

/// A bitrate at which fast gameplay stays crisp: half a bit per pixel per frame. On 1440p60
/// that is 110 Mbps, where a recording measured VMAF 97.7 against a lossless original. At
/// 0.36, a 1440p120 recording of a shooter sat at its ceiling through a quarter of the clip,
/// all of it the action.
pub fn recommended_mbps(width: u32, height: u32, fps: u32) -> u32 {
    let mbps = width as u64 * height as u64 * fps as u64 / 2 / 1_000_000;
    ((mbps as u32 + 2) / 5 * 5).clamp(5, MAX_MBPS)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hotkeys {
    pub save_replay: String,
    pub toggle_recording: String,
    pub toggle_mic: String,
    pub screenshot: String,
    pub bookmark: String,
    pub pause: String,
    pub toggle_desktop_audio: String,
    pub overlay: String,
    pub stats: String,
    /// Picking part of the screen and copying it, like Snipping Tool.
    pub snip: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: Source::default(),
            codec: Codec::default(),
            ten_bit: false,
            replay_enabled: true,
            replay_seconds: 120,
            resolution: 0,
            fps: 60,
            bitrate_mbps: 0,
            stretch: true,
            cursor: true,
            system_audio: true,
            audio_mode: AudioMode::All,
            audio_apps: Vec::new(),
            audio_blocked: Vec::new(),
            keep_muted_hours: 0,
            kept_audio: BTreeMap::new(),
            desktop_volume: 100,
            mic_volume: 100,
            mic_compressor: true,
            mic_suppression: true,
            mic_echo: false,
            microphone: false,
            microphones: Vec::new(),
            separate_tracks: false,
            output_dir: PathBuf::new(),
            buffer_dir: PathBuf::new(),
            skip_still: false,
            game_rules: BTreeMap::new(),
            favourites: BTreeSet::new(),
            bookmarks: BTreeMap::new(),
            tracks: BTreeMap::new(),
            notifications: true,
            notification_position: Corner::TopRight,
            stats: Stats::default(),
            vulkan_overlay: false,
            game_features: true,
            added_games: Vec::new(),
            storage_limit_gb: 0,
            hotkeys: Hotkeys::default(),
            welcomed: false,
            toured: false,
            tray_notice_shown: false,
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            save_replay: "Ctrl+Alt+F10".into(),
            toggle_recording: "Ctrl+Alt+F9".into(),
            toggle_mic: "Ctrl+Alt+F8".into(),
            screenshot: "Ctrl+Alt+F7".into(),
            bookmark: "Ctrl+Alt+F6".into(),
            pause: "Ctrl+Alt+F5".into(),
            toggle_desktop_audio: String::new(),
            overlay: "Ctrl+Alt+Z".into(),
            stats: "Ctrl+Alt+F11".into(),
            // Windows keeps Win+Shift+S for its own Snipping Tool.
            snip: "Ctrl+Alt+S".into(),
        }
    }
}

impl Video {
    pub fn rate(&self) -> RateControl {
        RateControl::Quality {
            qp: QUANTIZER,
            max_bitrate: self.mbps * 1_000_000,
        }
    }
}

/// Settings files written before the presets were replaced chose a preset by name, or the
/// values in a `custom` block. The custom values carry over; a preset keeps its frame rate.
fn migrate(mut file: serde_json::Value) -> serde_json::Value {
    let Some(map) = file.as_object_mut() else {
        return file;
    };
    let Some(quality) = map.remove("quality") else {
        return file;
    };
    let custom = map.remove("custom");
    match (quality.as_str(), custom) {
        (Some("custom"), Some(serde_json::Value::Object(custom))) => {
            for key in ["resolution", "fps", "bitrateMbps"] {
                if let Some(value) = custom.get(key) {
                    map.insert(key.into(), value.clone());
                }
            }
        }
        (Some("low" | "medium"), _) => {
            map.insert("fps".into(), 30.into());
        }
        _ => {}
    }
    file
}

impl Settings {
    /// Reads the settings file, falling back to defaults for a missing file or missing fields.
    pub fn load(path: &Path, default_output: PathBuf, default_buffer: PathBuf) -> Self {
        let mut settings: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .and_then(|file| serde_json::from_value(migrate(file)).ok())
            .unwrap_or_default();
        if settings.output_dir.as_os_str().is_empty() {
            settings.output_dir = default_output;
        }
        if settings.buffer_dir.as_os_str().is_empty() {
            settings.buffer_dir = default_buffer;
        }
        settings.sanitized()
    }

    /// Every choice back to how it comes, keeping what belongs to the clips and the setup
    /// already done.
    pub fn reset(&self, default_output: PathBuf, default_buffer: PathBuf) -> Self {
        Self {
            output_dir: default_output,
            buffer_dir: default_buffer,
            favourites: self.favourites.clone(),
            bookmarks: self.bookmarks.clone(),
            tracks: self.tracks.clone(),
            kept_audio: self.kept_audio.clone(),
            welcomed: self.welcomed,
            toured: self.toured,
            tray_notice_shown: self.tray_notice_shown,
            ..Self::default()
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
    }

    /// Clamps values that came from the UI or a hand-edited file to what the engine supports.
    pub fn sanitized(mut self) -> Self {
        if !self.game_features && self.source == Source::Games {
            self.source = Source::default();
        }
        self.replay_seconds = self.replay_seconds.clamp(15, 1200);
        self.fps = match self.fps {
            0..=45 => 30,
            46..=90 => 60,
            _ => 120,
        };
        if self.resolution != 0 {
            self.resolution = self.resolution.clamp(360, 4320) & !1;
        }
        if self.bitrate_mbps != 0 {
            self.bitrate_mbps = self.bitrate_mbps.clamp(MIN_MBPS, MAX_MBPS);
        }
        self.stats.size = self.stats.size.clamp(75, 200);
        self.stats.opacity = self.stats.opacity.clamp(20, 100);
        self.stats.items.sort();
        self.stats.items.dedup();
        self.desktop_volume = self.desktop_volume.min(200);
        self.mic_volume = self.mic_volume.min(200);
        for app in &mut self.audio_apps {
            app.volume = app.volume.min(200);
        }
        self.audio_apps
            .dedup_by(|a, b| a.exe.eq_ignore_ascii_case(&b.exe));
        self.microphones.sort();
        self.microphones.dedup();
        self.game_rules
            .retain(|_, rule| *rule != GameRule::default());
        for game in &mut self.added_games {
            game.name = crate::games::folder_name(&game.name);
        }
        self.added_games
            .retain(|game| !game.name.is_empty() && !game.exe.is_empty());
        self.added_games
            .dedup_by(|a, b| a.exe.eq_ignore_ascii_case(&b.exe));
        self
    }

    /// The rule for the game that's open, or one that does nothing.
    pub fn rule(&self, game: Option<&str>) -> GameRule {
        game.filter(|_| self.game_features)
            .and_then(|name| self.game_rules.get(name))
            .copied()
            .unwrap_or_default()
    }

    pub fn video(&self, screen: (u32, u32)) -> Video {
        let lines = (self.resolution != 0).then_some(self.resolution);
        let (width, height) = crystoleum_engine::output_size(screen, lines);
        let recommended = recommended_mbps(width, height, self.fps);
        Video {
            width,
            height,
            fps: self.fps,
            mbps: if self.bitrate_mbps == 0 {
                recommended
            } else {
                self.bitrate_mbps
            },
            recommended,
        }
    }

    /// True when `other` needs the capture session restarted to take effect.
    pub fn capture_differs(&self, other: &Self) -> bool {
        let key = |s: &Self| {
            (
                (
                    s.replay_enabled,
                    s.buffer_dir.clone(),
                    s.skip_still,
                    (s.resolution, s.fps, s.bitrate_mbps),
                    s.source.clone(),
                    s.codec,
                    s.ten_bit,
                ),
                s.microphones.clone(),
                (
                    s.audio_mode,
                    s.audio_apps.clone(),
                    s.audio_blocked.clone(),
                    s.keep_muted_hours > 0,
                    s.desktop_volume,
                    s.mic_volume,
                    s.mic_compressor,
                    s.mic_suppression,
                    s.mic_echo,
                ),
                (
                    s.stretch,
                    s.cursor,
                    s.system_audio,
                    s.microphone,
                    s.separate_tracks,
                    s.welcomed,
                ),
            )
        };
        key(self) != key(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_kinds_of_track_lists() {
        let read = |json| serde_json::from_str::<Tracks>(json).unwrap();
        let old = read(r#"["Desktop","Microphone"]"#);
        assert!(!old.mixed && old.names.len() == 2);
        let new = read(r#"{"mixed":true,"names":["Discord"]}"#);
        assert!(new.mixed && new.names == ["Discord"]);
        let written = serde_json::to_string(&new).unwrap();
        assert_eq!(read(&written), new);
    }

    const QHD: (u32, u32) = (2560, 1440);

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"replaySeconds": 30, "fps": 30}"#).unwrap();
        assert_eq!(s.replay_seconds, 30);
        assert_eq!(s.fps, 30);
        assert_eq!(s.hotkeys, Hotkeys::default());
        assert_eq!((s.resolution, s.bitrate_mbps), (0, 0));
        assert!(s.replay_enabled);
    }

    #[test]
    fn sanitize_clamps() {
        let s = Settings {
            replay_seconds: 5,
            resolution: 100,
            fps: 75,
            bitrate_mbps: 9000,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(s.replay_seconds, 15);
        assert_eq!((s.resolution, s.fps, s.bitrate_mbps), (360, 60, MAX_MBPS));
        // 0 stays 0: it means "follow the recommendation", not a bitrate.
        assert_eq!(Settings::default().sanitized().bitrate_mbps, 0);
    }

    #[test]
    fn recommended_bitrate_follows_resolution_and_frame_rate() {
        assert_eq!(recommended_mbps(2560, 1440, 60), 110);
        assert_eq!(recommended_mbps(2560, 1440, 120), 220);
        assert_eq!(recommended_mbps(1920, 1080, 60), 60);
        assert_eq!(recommended_mbps(1280, 720, 30), 15);
        assert_eq!(recommended_mbps(854, 480, 30), 5);
        assert_eq!(recommended_mbps(3840, 2160, 60), 250);
        assert_eq!(recommended_mbps(7680, 4320, 120), MAX_MBPS);
    }

    #[test]
    fn video_uses_the_recommendation_until_a_bitrate_is_set() {
        let mut s = Settings::default();
        let v = s.video(QHD);
        assert_eq!((v.width, v.height, v.fps, v.mbps), (2560, 1440, 60, 110));
        s.resolution = 1080;
        assert_eq!(s.video(QHD).mbps, 60);
        s.bitrate_mbps = 12;
        let v = s.video(QHD);
        assert_eq!(
            (v.width, v.height, v.mbps, v.recommended),
            (1920, 1080, 12, 60)
        );
        assert_eq!(
            v.rate(),
            RateControl::Quality {
                qp: 10,
                max_bitrate: 12_000_000
            }
        );
    }

    #[test]
    fn older_settings_files_carry_over() {
        let load = |json: &str| -> Settings {
            serde_json::from_value(migrate(serde_json::from_str(json).unwrap())).unwrap()
        };
        let s = load(
            r#"{"quality": "custom", "custom": {"resolution": 720, "fps": 120, "bitrateMbps": 40}}"#,
        );
        assert_eq!((s.resolution, s.fps, s.bitrate_mbps), (720, 120, 40));
        let s = load(
            r#"{"quality": "medium", "custom": {"resolution": 720, "fps": 120, "bitrateMbps": 40}}"#,
        );
        assert_eq!((s.resolution, s.fps, s.bitrate_mbps), (0, 30, 0));
        let s = load(r#"{"quality": "ultra"}"#);
        assert_eq!((s.resolution, s.fps, s.bitrate_mbps), (0, 60, 0));
    }

    #[test]
    fn only_relevant_changes_restart_capture() {
        let a = Settings::default();
        let mut b = a.clone();
        b.hotkeys.save_replay = "Ctrl+F1".into();
        b.output_dir = "D:/clips".into();
        // The replay length is applied to the running session.
        b.replay_seconds = 600;
        assert!(!a.capture_differs(&b));
        b.bitrate_mbps = 80;
        assert!(a.capture_differs(&b));
    }
}
