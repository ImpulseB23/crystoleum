mod audio;
mod capture;
mod convert;
mod d3d;
mod encoder;
mod mux;
mod pipeline;
mod replay;

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::Result;

use mux::Mp4Writer;
use pipeline::{Pipeline, Track};

pub use encoder::RateControl;
pub use replay::Replay;

#[derive(Clone)]
pub struct CaptureOptions {
    pub fps: u32,
    pub rate: RateControl,
    /// Fill the output frame instead of letterboxing (stretched-res recording).
    pub stretch: bool,
    pub cursor: bool,
    /// Record everything played through the default output device, as its own track.
    pub system_audio: bool,
    /// Record the default microphone, as its own track.
    pub microphone: bool,
}

#[derive(Debug, Default)]
pub struct RecordStats {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    /// One line per requested audio track, including ones whose device wasn't available.
    pub audio: Vec<String>,
    /// Frames sent to the encoder.
    pub frames: u64,
    /// Of those, frames that repeated the previous image because the screen didn't change.
    pub repeated: u64,
    /// Ticks skipped because the pipeline fell behind real time.
    pub dropped: u64,
}

/// Records the primary monitor to an MP4 until `stop` is set. Blocks the calling thread.
pub fn record_primary_monitor(path: &Path, opts: &CaptureOptions, stop: &AtomicBool) -> Result<RecordStats> {
    let _runtime = Runtime::start()?;
    let pipeline = Pipeline::new(opts)?;
    // The file starts at the first video frame.
    let mut writer: Option<(Mp4Writer, i64)> = None;
    let stats = pipeline.run(stop, |formats, packet| {
        let (writer, base) = match &writer {
            Some(w) => w,
            None if packet.track == Track::Video => {
                writer.insert((Mp4Writer::create(path, formats)?, packet.time))
            }
            None => return Ok(()),
        };
        writer.write(&packet, *base)
    })?;
    if let Some((w, _)) = writer {
        w.finish()?;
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
        MTA.get_or_init(|| unsafe { CoIncrementMTAUsage().map(|_| ()) }).clone()?;
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}
