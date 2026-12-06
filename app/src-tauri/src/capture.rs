use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iterum_engine::{AudioLayout, AudioSource, CaptureOptions, Session};
use serde::Serialize;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::settings::Settings;

/// Owns the capture session and decides when one needs to exist: while instant replay is on, or
/// for as long as a recording runs.
#[derive(Default)]
pub struct Capture {
    session: Option<Session>,
    /// Where the recording in progress is being written.
    recording_path: Option<PathBuf>,
    mic_muted: Arc<AtomicBool>,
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
    /// What's being produced, while capture runs.
    pub video: Option<Video>,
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

impl Capture {
    pub fn status(&self) -> Status {
        let buffered = self
            .session
            .as_ref()
            .map(Session::buffered)
            .unwrap_or_default();
        Status {
            capturing: self.session.is_some(),
            recording: self.session.as_ref().is_some_and(Session::is_recording),
            mic_muted: self.mic_muted.load(Ordering::Relaxed),
            buffered_seconds: buffered.0.as_secs_f64(),
            buffered_bytes: buffered.1,
            video: self.session.as_ref().map(|s| {
                let info = s.info();
                Video {
                    encoder: info.encoder.clone(),
                    width: info.width,
                    height: info.height,
                    fps: info.fps,
                }
            }),
            error: self.error.clone(),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_recording)
    }

    /// Brings the session in line with `settings`: running if instant replay is on, restarted if
    /// it was already running (capture settings only apply at start).
    pub fn apply(&mut self, settings: &Settings, screen: (u32, u32)) {
        self.stop();
        self.error = None;
        if settings.replay_enabled {
            let replay = Duration::from_secs(settings.replay_seconds as u64);
            if let Err(e) = self.start(settings, screen, replay) {
                self.error = Some(e);
            }
        }
    }

    /// Applies a new replay length to the running session, keeping what's already buffered.
    pub fn set_replay_length(&self, settings: &Settings) {
        if let Some(session) = self.session.as_ref().filter(|_| settings.replay_enabled) {
            session.set_replay_length(Duration::from_secs(settings.replay_seconds as u64));
        }
    }

    pub fn save_replay(&self, settings: &Settings) -> Result<Saved, String> {
        let session = self.session.as_ref().ok_or("Instant replay is off")?;
        let path = output_path(&settings.output_dir, "Replay")?;
        let length = session.save_replay(&path).map_err(|e| e.message())?;
        Ok(Saved {
            path,
            seconds: length.as_secs_f64(),
        })
    }

    /// Starts a recording, or stops the one in progress and returns the finished file.
    pub fn toggle_recording(
        &mut self,
        settings: &Settings,
        screen: (u32, u32),
    ) -> Result<Option<Saved>, String> {
        if let Some(path) = self.recording_path.take() {
            let session = self
                .session
                .as_ref()
                .ok_or("capture stopped during the recording")?;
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
            self.start(settings, screen, Duration::ZERO)?;
        }
        let session = self.session.as_ref().expect("session was just started");
        let path = output_path(&settings.output_dir, "Recording")?;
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

    pub fn toggle_mic(&self) -> bool {
        !self.mic_muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Stops capture, finishing any recording in progress.
    pub fn stop(&mut self) {
        self.recording_path = None;
        if let Some(session) = self.session.take() {
            let _ = session.stop();
        }
    }

    fn start(
        &mut self,
        settings: &Settings,
        screen: (u32, u32),
        replay: Duration,
    ) -> Result<(), String> {
        let mut audio = Vec::new();
        if settings.system_audio {
            audio.push(AudioSource::System);
        }
        if settings.microphone {
            audio.push(AudioSource::Microphone);
        }
        let video = settings.video(screen);
        let opts = CaptureOptions {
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
        self.session = Some(Session::start(opts, replay).map_err(|e| e.message())?);
        Ok(())
    }
}

/// `<dir>/Iterum <kind> 2026-12-06 14.03.22.mp4`, creating the folder if needed.
fn output_path(dir: &Path, kind: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let t = unsafe { GetLocalTime() };
    let stem = format!(
        "Iterum {kind} {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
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
