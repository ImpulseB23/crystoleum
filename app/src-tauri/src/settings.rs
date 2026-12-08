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
    pub quality: Quality,
    /// Used when `quality` is `Custom`.
    pub custom: Custom,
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
    pub microphone: bool,
    /// Recording devices to use, by id. Empty means whichever one is the default.
    pub microphones: Vec<String>,
    /// One audio track per source instead of a single mixed track.
    pub separate_tracks: bool,
    pub output_dir: PathBuf,
    /// What happens by itself while a particular game is open, by the game's name.
    pub game_rules: BTreeMap<String, GameRule>,
    /// Clips marked to keep. Automatic clean-up never removes them.
    pub favourites: BTreeSet<PathBuf>,
    /// Moments marked while recording, in seconds from the start of each recording.
    pub bookmarks: BTreeMap<PathBuf, Vec<f64>>,
    /// Show the small confirmation that appears on screen after an action.
    pub notifications: bool,
    /// Where on the screen it shows.
    pub notification_position: Corner,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    Medium,
    High,
    Ultra,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Custom {
    /// Output height in lines, or 0 for the screen's own resolution.
    pub resolution: u32,
    pub fps: u32,
    /// Most the encoder may spend on the busiest scenes, in megabits per second.
    pub bitrate_mbps: u32,
}

/// What a quality choice comes to on a given screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Most the encoder may spend, in Mbps. Only Custom sets one: the presets spend whatever
    /// the picture needs.
    pub mbps: Option<u32>,
    /// H.264 quantizer the picture is held to. Not shown to the user.
    #[serde(skip)]
    pub qp: u32,
}

/// The H.264 quantizer a choice records at: how closely the recording follows the screen.
/// The encoder spends whatever bitrate that takes, so a still desktop costs almost nothing and
/// fast play costs a lot.
const QUANTIZER: u32 = 18;

/// Ultra's quantizer. Measured on 1440p60 gameplay against the lossless original, 18 scores
/// VMAF 94.8 and 14 scores 97.7, for about 1.8 times the data.
const ULTRA_QUANTIZER: u32 = 14;

/// Where a preset's bitrate stops whatever is on screen, so that a screen full of noise can't
/// fill the disk.
const CEILING_MBPS: u32 = 400;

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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: Source::default(),
            codec: Codec::default(),
            ten_bit: false,
            replay_enabled: true,
            replay_seconds: 120,
            quality: Quality::High,
            custom: Custom::default(),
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
            microphone: false,
            microphones: Vec::new(),
            separate_tracks: false,
            output_dir: PathBuf::new(),
            game_rules: BTreeMap::new(),
            favourites: BTreeSet::new(),
            bookmarks: BTreeMap::new(),
            notifications: true,
            notification_position: Corner::TopRight,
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

impl Default for Custom {
    fn default() -> Self {
        Self {
            resolution: 0,
            fps: 60,
            bitrate_mbps: 35,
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
        }
    }
}

/// Common output heights. Presets step down this ladder from the screen's own height.
const LADDER: [u32; 5] = [2160, 1440, 1080, 720, 480];

impl Quality {
    /// Resolution and frame rate of this choice on a `screen`-sized monitor.
    ///
    /// Presets are relative to the screen so that each one looks about equally sharp on any
    /// monitor: Ultra records at the screen's resolution, High and Medium one step below it and
    /// Low two steps below. High never goes under 1080p.
    pub fn video(self, screen: (u32, u32), custom: &Custom) -> Video {
        // (steps down the ladder, fps)
        let (steps, fps) = match self {
            Self::Low => (2, 30),
            Self::Medium => (1, 30),
            Self::High => (1, 60),
            Self::Ultra => (0, 60),
            Self::Custom => {
                let lines = (custom.resolution != 0).then_some(custom.resolution);
                let (width, height) = crystoleum_engine::output_size(screen, lines);
                return Video {
                    width,
                    height,
                    fps: custom.fps,
                    mbps: Some(custom.bitrate_mbps),
                    qp: QUANTIZER,
                };
            }
        };
        let mut below = LADDER.iter().filter(|lines| **lines < screen.1);
        // A screen too small to step down that far stays at the lowest step it has.
        let lines = below
            .clone()
            .nth(steps.max(1) - 1)
            .or(below.next_back())
            .filter(|_| steps > 0);
        let mut lines = lines.copied();
        // High is never less than full HD: on a 1080p or smaller screen it records at the
        // screen's resolution. Ultra would then be the same, so there it doubles the frame rate.
        let high_is_native = LADDER
            .iter()
            .find(|lines| **lines < screen.1)
            .is_none_or(|lines| *lines < 1080);
        if self == Self::High && high_is_native {
            lines = None;
        }
        let fps = if self == Self::Ultra && high_is_native {
            120
        } else {
            fps
        };
        let (width, height) = crystoleum_engine::output_size(screen, lines);
        Video {
            width,
            height,
            fps,
            mbps: None,
            qp: if self == Self::Ultra {
                ULTRA_QUANTIZER
            } else {
                QUANTIZER
            },
        }
    }
}

impl Video {
    pub fn rate(&self) -> RateControl {
        RateControl::Quality {
            qp: self.qp,
            max_bitrate: self.mbps.unwrap_or(CEILING_MBPS) * 1_000_000,
        }
    }
}

impl Settings {
    /// Reads the settings file, falling back to defaults for a missing file or missing fields.
    pub fn load(path: &Path, default_output: PathBuf) -> Self {
        let mut settings: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if settings.output_dir.as_os_str().is_empty() {
            settings.output_dir = default_output;
        }
        settings.sanitized()
    }

    /// Every choice back to how it comes, keeping what belongs to the clips and the setup
    /// already done.
    pub fn reset(&self, default_output: PathBuf) -> Self {
        Self {
            output_dir: default_output,
            favourites: self.favourites.clone(),
            bookmarks: self.bookmarks.clone(),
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
        self.custom.fps = match self.custom.fps {
            0..=45 => 30,
            46..=90 => 60,
            _ => 120,
        };
        if self.custom.resolution != 0 {
            self.custom.resolution = self.custom.resolution.clamp(360, 4320) & !1;
        }
        self.custom.bitrate_mbps = self.custom.bitrate_mbps.clamp(1, 150);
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
        self.quality.video(screen, &self.custom)
    }

    /// True when `other` needs the capture session restarted to take effect.
    pub fn capture_differs(&self, other: &Self) -> bool {
        let key = |s: &Self| {
            (
                (
                    s.replay_enabled,
                    s.quality,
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
                ),
                // Custom values only matter while Custom is selected.
                (s.quality == Quality::Custom).then_some(s.custom),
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

    const QHD: (u32, u32) = (2560, 1440);

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings =
            serde_json::from_str(r#"{"replaySeconds": 30, "quality": "ultra"}"#).unwrap();
        assert_eq!(s.replay_seconds, 30);
        assert_eq!(s.quality, Quality::Ultra);
        assert_eq!(s.hotkeys, Hotkeys::default());
        assert_eq!(s.custom, Custom::default());
        assert!(s.replay_enabled);
    }

    #[test]
    fn sanitize_clamps() {
        let s = Settings {
            replay_seconds: 5,
            custom: Custom {
                resolution: 100,
                fps: 75,
                bitrate_mbps: 9000,
            },
            ..Default::default()
        }
        .sanitized();
        assert_eq!(s.replay_seconds, 15);
        assert_eq!(
            s.custom,
            Custom {
                resolution: 360,
                fps: 60,
                bitrate_mbps: 150
            }
        );
    }

    fn spec(quality: Quality, screen: (u32, u32)) -> (u32, u32) {
        let v = quality.video(screen, &Custom::default());
        assert_eq!(v.mbps, None);
        (v.height, v.fps)
    }

    #[test]
    fn presets_on_a_1440p_screen() {
        assert_eq!(spec(Quality::Low, QHD), (720, 30));
        assert_eq!(spec(Quality::Medium, QHD), (1080, 30));
        assert_eq!(spec(Quality::High, QHD), (1080, 60));
        assert_eq!(spec(Quality::Ultra, QHD), (1440, 60));
    }

    #[test]
    fn presets_step_down_from_a_1080p_screen() {
        let screen = (1920, 1080);
        assert_eq!(spec(Quality::Low, screen), (480, 30));
        assert_eq!(spec(Quality::Medium, screen), (720, 30));
        assert_eq!(spec(Quality::High, screen), (1080, 60));
        assert_eq!(spec(Quality::Ultra, screen), (1080, 120));
    }

    #[test]
    fn presets_on_4k_and_tiny_screens() {
        assert_eq!(spec(Quality::Low, (3840, 2160)).0, 1080);
        assert_eq!(spec(Quality::High, (3840, 2160)).0, 1440);
        assert_eq!(spec(Quality::Ultra, (3840, 2160)).0, 2160);
        // Nothing on the ladder below 480 lines: every preset records at the screen's size.
        assert_eq!(spec(Quality::Low, (640, 480)).0, 480);
        // Only one step below 720 lines, so Low stops there.
        assert_eq!(spec(Quality::Low, (1280, 720)).0, 480);
        assert_eq!(spec(Quality::Medium, (1280, 720)).0, 480);
    }

    #[test]
    fn ultra_follows_the_screen_more_closely() {
        let custom = Custom::default();
        assert_eq!(Quality::Ultra.video(QHD, &custom).qp, 14);
        for q in [Quality::Low, Quality::Medium, Quality::High] {
            assert_eq!(q.video(QHD, &custom).qp, 18);
        }
    }

    #[test]
    fn custom_is_used_as_given() {
        let custom = Custom {
            resolution: 720,
            fps: 120,
            bitrate_mbps: 12,
        };
        let v = Quality::Custom.video(QHD, &custom);
        assert_eq!(
            (v.width, v.height, v.fps, v.mbps),
            (1280, 720, 120, Some(12))
        );
        assert_eq!(
            v.rate(),
            RateControl::Quality {
                qp: 18,
                max_bitrate: 12_000_000
            }
        );
    }

    #[test]
    fn only_relevant_changes_restart_capture() {
        let a = Settings::default();
        let mut b = a.clone();
        b.hotkeys.save_replay = "Ctrl+F1".into();
        b.output_dir = "D:/clips".into();
        // Custom values don't matter while a preset is selected.
        b.custom.bitrate_mbps = 80;
        // The replay length is applied to the running session.
        b.replay_seconds = 600;
        assert!(!a.capture_differs(&b));
        b.quality = Quality::Custom;
        assert!(a.capture_differs(&b));
    }
}
