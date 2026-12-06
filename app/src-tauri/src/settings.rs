use std::path::{Path, PathBuf};

use iterum_engine::RateControl;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub replay_enabled: bool,
    pub replay_seconds: u32,
    pub quality: Quality,
    /// Used when `quality` is `Custom`.
    pub custom: Custom,
    /// Fill the frame when a game runs at a different aspect ratio (stretched res).
    pub stretch: bool,
    pub cursor: bool,
    pub system_audio: bool,
    pub microphone: bool,
    /// One audio track per source instead of a single mixed track.
    pub separate_tracks: bool,
    pub output_dir: PathBuf,
    pub hotkeys: Hotkeys,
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
    pub mbps: u32,
    /// H.264 quantizer floor. Not shown to the user; it keeps calm scenes small.
    #[serde(skip)]
    pub qp: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hotkeys {
    pub save_replay: String,
    pub toggle_recording: String,
    pub toggle_mic: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            replay_enabled: true,
            replay_seconds: 120,
            quality: Quality::High,
            custom: Custom::default(),
            stretch: true,
            cursor: true,
            system_audio: true,
            microphone: false,
            separate_tracks: false,
            output_dir: PathBuf::new(),
            hotkeys: Hotkeys::default(),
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
            save_replay: "Alt+F10".into(),
            toggle_recording: "Alt+F9".into(),
            toggle_mic: "Alt+F8".into(),
        }
    }
}

impl Quality {
    /// Resolution, frame rate and bitrate cap of this choice on a `screen`-sized monitor.
    pub fn video(self, screen: (u32, u32), custom: &Custom) -> Video {
        // (lines or 0 for the screen's own, fps, quantizer floor, Mbps at 1440p60)
        let (lines, fps, qp, mbps_1440p60) = match self {
            Self::Low => (720, 30, 26, 20),
            Self::Medium => (1080, 30, 24, 28),
            Self::High => (1080, 60, 22, 35),
            Self::Ultra => (0, 60, 18, 50),
            Self::Custom => (custom.resolution, custom.fps, 20, 0),
        };
        let (width, height) = iterum_engine::output_size(screen, (lines != 0).then_some(lines));
        let mbps = if self == Self::Custom {
            custom.bitrate_mbps
        } else {
            // Preset caps are tuned at 1440p60 and scale with pixels per second.
            let scale = (width as f64 * height as f64 * fps as f64) / (2560.0 * 1440.0 * 60.0);
            (mbps_1440p60 as f64 * scale.clamp(0.25, 4.0))
                .round()
                .max(1.0) as u32
        };
        Video {
            width,
            height,
            fps,
            mbps,
            qp,
        }
    }
}

impl Video {
    pub fn rate(&self) -> RateControl {
        RateControl::Quality {
            qp: self.qp,
            max_bitrate: self.mbps * 1_000_000,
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

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
    }

    /// Clamps values that came from the UI or a hand-edited file to what the engine supports.
    pub fn sanitized(mut self) -> Self {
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
        self
    }

    pub fn video(&self, screen: (u32, u32)) -> Video {
        self.quality.video(screen, &self.custom)
    }

    /// True when `other` needs the capture session restarted to take effect.
    pub fn capture_differs(&self, other: &Self) -> bool {
        let key = |s: &Self| {
            (
                (s.replay_enabled, s.quality),
                // Custom values only matter while Custom is selected.
                (s.quality == Quality::Custom).then_some(s.custom),
                (
                    s.stretch,
                    s.cursor,
                    s.system_audio,
                    s.microphone,
                    s.separate_tracks,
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

    #[test]
    fn presets_on_a_1440p_screen() {
        let custom = Custom::default();
        let v = |q: Quality| {
            let v = q.video(QHD, &custom);
            (v.width, v.height, v.fps, v.mbps)
        };
        assert_eq!(v(Quality::Low), (1280, 720, 30, 5));
        assert_eq!(v(Quality::Medium), (1920, 1080, 30, 8));
        assert_eq!(v(Quality::High), (1920, 1080, 60, 20));
        assert_eq!(v(Quality::Ultra), (2560, 1440, 60, 50));
    }

    #[test]
    fn medium_never_scales_up() {
        let v = Quality::Medium.video((1280, 720), &Custom::default());
        assert_eq!((v.width, v.height), (1280, 720));
    }

    #[test]
    fn custom_is_used_as_given() {
        let custom = Custom {
            resolution: 720,
            fps: 120,
            bitrate_mbps: 12,
        };
        let v = Quality::Custom.video(QHD, &custom);
        assert_eq!((v.width, v.height, v.fps, v.mbps), (1280, 720, 120, 12));
        assert_eq!(
            v.rate(),
            RateControl::Quality {
                qp: 20,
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
