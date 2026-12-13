mod audio;
mod capture;
mod convert;
mod d3d;
mod encoder;
mod faststart;
mod mixdown;
mod mux;
mod pipeline;
mod poster;
mod preview;
mod priority;
mod programs;
mod remux;
mod ring;
mod screenshot;
mod session;
mod share;
mod source;
mod voice;

pub use voice::Processing;

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use windows::Win32::Media::MediaFoundation::{
    MF_VERSION, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::Result;

use mux::Mp4Writer;
use pipeline::{Pipeline, Track};

pub use audio::{AudioInput, AudioLevels, AudioSource, Microphone, audio_programs, microphones};
pub use capture::{delivery_times, source_lost, watch_capture};
pub use encoder::{
    Codec, RateControl, codecs, encoder_inputs, encoder_settings, full_chroma_codecs,
    ten_bit_codecs,
};
pub use mixdown::{TrackMix, audio_tracks, mix_audio, waveform};
pub use pipeline::{Sound, output_size};
pub use poster::{Candidate, poster};
pub use preview::Preview;
pub use programs::Program;
pub use remux::{copy_audio_track, replace_audio};
pub use screenshot::{Image, grab, screenshot};
pub use session::{Finished, Session};
pub use share::{
    Compression, Part, ShareOptions, SharePlan, Tracks, join, join_audio, plan_share, share,
};
pub use source::{
    CaptureTarget, MonitorInfo, WindowInfo, monitor_at, monitors, own_window_in_front, programs,
    window_exists, windows,
};

#[derive(Clone)]
pub struct CaptureOptions {
    pub target: CaptureTarget,
    pub codec: Codec,
    pub fps: u32,
    /// Output height in lines; the width follows the monitor's aspect ratio. `None` or anything
    /// taller than the monitor records at native resolution.
    pub height: Option<u32>,
    /// Size of the picture before it's scaled to `height`, if not the source's own. A game
    /// window that fills its monitor is recorded at the monitor's size, so a game running at a
    /// 4:3 resolution can be stretched across the frame the way it is on screen.
    pub frame: Option<(u32, u32)>,
    pub rate: RateControl,
    /// Record ten bits per colour channel. Ignored for H.264, which graphics cards only encode
    /// in eight.
    pub ten_bit: bool,
    /// Keep colour at full resolution, which also records ten bits. Ignored for codecs graphics
    /// cards only encode with colour at half resolution.
    pub full_chroma: bool,
    /// Fill the output frame instead of letterboxing (stretched-res recording).
    pub stretch: bool,
    pub cursor: bool,
    /// What to record sound from. `System` already contains every app, so combine `App` sources
    /// with each other and the microphone, not with `System`.
    pub audio: Vec<AudioInput>,
    pub audio_layout: AudioLayout,
    /// Live switch: while set, the microphone records silence.
    pub mic_muted: Arc<AtomicBool>,
    /// Live switch: while set, system and app audio record silence.
    pub desktop_muted: Arc<AtomicBool>,
    /// Keep recording desktop sound to a hidden track while it's muted, so that it can be put
    /// back into a clip afterwards.
    pub keep_muted: bool,
    /// Send the encoder no frame for a moment in which the picture hasn't changed. The frame
    /// before it stays up for longer instead, which looks the same and costs nothing.
    pub skip_still: bool,
    /// Where the session reports how loud its audio sources are.
    pub levels: Arc<AudioLevels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioLayout {
    /// All sources mixed into one track, which is the only track most players and sites play.
    Mixed,
    /// The mix, followed by a track for each microphone and for each program as it's heard.
    Separate,
}

/// What a running session is producing.
#[derive(Clone, Debug)]
pub struct SessionInfo {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Debug, Default)]
pub struct RecordStats {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    /// One line per audio track, listing its sources and any that weren't available.
    pub audio: Vec<String>,
    /// Frames sent to the encoder.
    pub frames: u64,
    /// Of those, frames that repeated the previous image because the screen didn't change.
    pub repeated: u64,
    /// Ticks skipped because the pipeline fell behind real time.
    pub dropped: u64,
    /// Ticks no frame was sent for because the screen hadn't changed.
    pub still: u64,
}

/// Records the primary monitor to an MP4 until `stop` is set. Blocks the calling thread.
pub fn record_primary_monitor(
    path: &Path,
    opts: &CaptureOptions,
    stop: &AtomicBool,
) -> Result<RecordStats> {
    let _runtime = Runtime::start()?;
    let pipeline = Pipeline::new(opts, Arc::default())?;
    // The file starts at the first video frame.
    let mut writer: Option<(Mp4Writer, i64)> = None;
    let mut end = 0;
    let stats = pipeline.run(stop, |formats, packet| {
        let (writer, base) = match &mut writer {
            Some(w) => w,
            None if packet.track == Track::Video => {
                let slots: Vec<usize> = formats.slots.clone().collect();
                let file = Mp4Writer::create(path, formats, &slots)?;
                writer.insert((file, packet.time))
            }
            None => return Ok(()),
        };
        if packet.track == Track::Video {
            end = packet.time + packet.duration;
        }
        writer.write(&packet, *base)
    })?;
    if let Some((writer, base)) = writer {
        writer.finish(end, base)?;
    }
    Ok(stats)
}

/// Media Foundation lifetime for one user of the engine (a recording, a replay save).
///
/// COM/WinRT only needs a multithreaded apartment to exist; threads that never call
/// CoInitialize join it implicitly. It's kept for the whole process because windows-rs caches
/// WinRT activation factories in statics, and those can't outlive the apartment.
pub(crate) struct Runtime;

impl Runtime {
    pub(crate) fn start() -> Result<Self> {
        static MTA: OnceLock<Result<()>> = OnceLock::new();
        MTA.get_or_init(|| unsafe { CoIncrementMTAUsage().map(|_| ()) })
            .clone()?;
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}
