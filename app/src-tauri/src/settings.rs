use std::path::{Path, PathBuf};

use iterum_engine::RateControl;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub replay_enabled: bool,
    pub replay_seconds: u32,
    pub fps: u32,
    /// Output height in lines, or 0 to record at the monitor's own resolution.
    pub resolution: u32,
    pub quality: Quality,
    /// Used when `quality` is `Custom`.
    pub custom: CustomQuality,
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
    Medium,
    High,
    Ultra,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomQuality {
    /// Most the encoder may spend on the busiest scenes, in megabits per second.
    pub bitrate_mbps: u32,
    /// H.264 quantizer floor: lower keeps more detail in calm scenes and makes bigger files.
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
            fps: 60,
            resolution: 0,
            quality: Quality::High,
            custom: CustomQuality::default(),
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

impl Default for CustomQuality {
    fn default() -> Self {
        Self {
            bitrate_mbps: 35,
            qp: 22,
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
    /// Quantizer floor and bitrate cap of a preset at `width`x`height`. The caps are tuned at
    /// 1440p60 and scale with pixels per second. `None` for `Custom`.
    pub fn preset(self, width: u32, height: u32, fps: u32) -> Option<(u32, u32)> {
        let (qp, mbps_1440p60) = match self {
            Self::Medium => (26, 20),
            Self::High => (22, 35),
            Self::Ultra => (18, 50),
            Self::Custom => return None,
        };
        let scale = (width as f64 * height as f64 * fps as f64) / (2560.0 * 1440.0 * 60.0);
        let mbps = (mbps_1440p60 as f64 * scale.clamp(0.25, 4.0))
            .round()
            .max(1.0) as u32;
        Some((qp, mbps))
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
        self.fps = match self.fps {
            0..=45 => 30,
            46..=90 => 60,
            _ => 120,
        };
        if self.resolution != 0 {
            self.resolution = self.resolution.clamp(360, 4320) & !1;
        }
        self.custom.bitrate_mbps = self.custom.bitrate_mbps.clamp(1, 150);
        self.custom.qp = self.custom.qp.clamp(10, 40);
        self
    }

    /// Output height to ask the engine for.
    pub fn height(&self) -> Option<u32> {
        (self.resolution != 0).then_some(self.resolution)
    }

    /// Quantizer floor and bitrate cap in Mbps for an output of `width`x`height`.
    pub fn quality_at(&self, width: u32, height: u32) -> (u32, u32) {
        self.quality
            .preset(width, height, self.fps)
            .unwrap_or((self.custom.qp, self.custom.bitrate_mbps))
    }

    pub fn rate(&self, width: u32, height: u32) -> RateControl {
        let (qp, mbps) = self.quality_at(width, height);
        RateControl::Quality {
            qp,
            max_bitrate: mbps * 1_000_000,
        }
    }

    /// True when `other` needs the capture session restarted to take effect.
    pub fn capture_differs(&self, other: &Self) -> bool {
        let key = |s: &Self| {
            (
                (s.replay_enabled, s.replay_seconds, s.fps, s.resolution),
                (s.quality, s.custom),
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

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings =
            serde_json::from_str(r#"{"replaySeconds": 30, "quality": "ultra"}"#).unwrap();
        assert_eq!(s.replay_seconds, 30);
        assert_eq!(s.quality, Quality::Ultra);
        assert_eq!(s.hotkeys, Hotkeys::default());
        assert_eq!(s.custom, CustomQuality::default());
        assert!(s.replay_enabled);
    }

    #[test]
    fn sanitize_clamps() {
        let s = Settings {
            replay_seconds: 5,
            fps: 75,
            resolution: 100,
            custom: CustomQuality {
                bitrate_mbps: 9000,
                qp: 2,
            },
            ..Default::default()
        }
        .sanitized();
        assert_eq!((s.replay_seconds, s.fps, s.resolution), (15, 60, 360));
        assert_eq!(
            s.custom,
            CustomQuality {
                bitrate_mbps: 150,
                qp: 10
            }
        );
    }

    #[test]
    fn preset_cap_scales_with_resolution_and_fps() {
        assert_eq!(Quality::High.preset(2560, 1440, 60), Some((22, 35)));
        assert_eq!(Quality::High.preset(2560, 1440, 30), Some((22, 18)));
        assert_eq!(Quality::Ultra.preset(1920, 1080, 60), Some((18, 28)));
        assert_eq!(Quality::Custom.preset(1920, 1080, 60), None);
    }

    #[test]
    fn custom_quality_is_used_as_given() {
        let s = Settings {
            quality: Quality::Custom,
            custom: CustomQuality {
                bitrate_mbps: 12,
                qp: 30,
            },
            ..Default::default()
        };
        assert_eq!(
            s.rate(1280, 720),
            RateControl::Quality {
                qp: 30,
                max_bitrate: 12_000_000
            }
        );
    }

    #[test]
    fn hotkey_change_does_not_restart_capture() {
        let a = Settings::default();
        let mut b = a.clone();
        b.hotkeys.save_replay = "Ctrl+F1".into();
        b.output_dir = "D:/clips".into();
        assert!(!a.capture_differs(&b));
        b.custom.qp = 30;
        assert!(a.capture_differs(&b));
    }
}
