mod capture;
mod convert;
mod d3d;
mod encoder;
mod mux;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::core::{Interface, Result};
use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, D3D11_BIND_RENDER_TARGET};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFVideoSampleAllocatorEx, MFCreateAttributes, MFCreateMediaType,
    MFCreateVideoSampleAllocatorEx, MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_NV12,
    MFSTARTUP_NOSOCKET, MF_E_SAMPLEALLOCATOR_EMPTY, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_SA_D3D11_BINDFLAGS, MF_VERSION,
};
use windows::Win32::System::Com::CoIncrementMTAUsage;

use capture::MonitorCapture;
use convert::Converter;
use d3d::Gpu;
use encoder::{Encoder, EncoderConfig, Event};
use mux::Mp4Writer;

pub struct RecordOptions {
    pub fps: u32,
    pub bitrate: u32,
    /// Fill the output frame instead of letterboxing (stretched-res recording).
    pub stretch: bool,
    pub cursor: bool,
}

#[derive(Debug, Default)]
pub struct RecordStats {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    /// Frames sent to the encoder.
    pub frames: u64,
    /// Of those, frames that repeated the previous image because the screen didn't change.
    pub repeated: u64,
    /// Ticks skipped because the pipeline fell behind real time.
    pub dropped: u64,
}

/// Records the primary monitor to an MP4 until `stop` is set. Blocks the calling thread.
pub fn record_primary_monitor(
    path: &Path,
    opts: &RecordOptions,
    stop: &AtomicBool,
) -> Result<RecordStats> {
    let _runtime = Runtime::start()?;
    let gpu = Gpu::new()?;
    let mut capture = MonitorCapture::primary(&gpu.winrt, opts.cursor, opts.fps)?;

    // Output is fixed at the monitor's native size for the whole recording; if a game changes
    // the resolution, the converter scales the new frames back up to it.
    let size = capture.size();
    let (width, height) = (size.Width as u32 & !1, size.Height as u32 & !1);
    let mut converter = Converter::new(&gpu, (width, height), opts.fps, opts.stretch)?;
    let encoder = Encoder::new(
        &gpu,
        &EncoderConfig {
            width,
            height,
            fps: opts.fps,
            bitrate: opts.bitrate,
        },
    )?;
    let allocator = sample_allocator(&gpu, width, height)?;

    let mut stats = RecordStats {
        encoder: encoder.name.clone(),
        width,
        height,
        ..Default::default()
    };
    let mut writer: Option<Mp4Writer> = None;
    let mut clock: Option<Clock> = None;
    let mut draining = false;

    loop {
        match encoder.next_event()? {
            Some(Event::NeedInput) if !draining => {
                if stop.load(Ordering::Relaxed) {
                    encoder.drain()?;
                    draining = true;
                    continue;
                }
                let clock = clock.get_or_insert_with(|| Clock::new(opts.fps));
                let sample = loop {
                    stats.dropped += clock.wait();
                    match capture.next()? {
                        Some(frame) => {
                            let s = frame.size;
                            converter.load(&frame.texture, (s.Width as u32, s.Height as u32))?;
                        }
                        // Nothing to repeat yet: keep waiting for the very first frame.
                        None if !converter.has_input() => continue,
                        None => stats.repeated += 1,
                    }
                    match unsafe { allocator.AllocateSample() } {
                        Ok(sample) => break sample,
                        // Every surface is still queued in the encoder; skip this tick.
                        Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => stats.dropped += 1,
                        Err(e) => return Err(e),
                    }
                };
                let (texture, subresource) = sample_texture(&sample)?;
                converter.render(&texture, subresource)?;
                let (time, duration) = clock.timestamp();
                unsafe {
                    sample.SetSampleTime(time)?;
                    sample.SetSampleDuration(duration)?;
                }
                encoder.push(&sample)?;
                stats.frames += 1;
            }
            Some(Event::HaveOutput) => {
                if let Some(sample) = encoder.pull()? {
                    match &writer {
                        Some(w) => w.write(&sample)?,
                        None => {
                            let w = Mp4Writer::create(path, &encoder.output_type()?, &sample)?;
                            w.write(&sample)?;
                            writer = Some(w);
                        }
                    }
                }
            }
            Some(Event::DrainComplete) => break,
            _ => {}
        }
    }

    if let Some(w) = writer {
        w.finish()?;
    }
    Ok(stats)
}

/// Fixed-rate frame clock. Timestamps come from the tick index so the output is constant frame
/// rate no matter how irregularly the screen updates.
struct Clock {
    start: Instant,
    fps: u64,
    next: u64,
    current: u64,
    origin: Option<u64>,
}

impl Clock {
    fn new(fps: u32) -> Self {
        Self {
            start: Instant::now(),
            fps: fps as u64,
            next: 0,
            current: 0,
            origin: None,
        }
    }

    /// Waits for the next tick and makes it current. If we're running late, jumps straight to the
    /// latest due tick and returns how many were skipped.
    fn wait(&mut self) -> u64 {
        let now = Instant::now();
        let due = ((now - self.start).as_nanos() * self.fps as u128 / 1_000_000_000) as u64;
        let skipped = due.saturating_sub(self.next);
        if self.next > due {
            let deadline = self.start + Duration::from_nanos(self.next * 1_000_000_000 / self.fps);
            std::thread::sleep(deadline.saturating_duration_since(now));
        }
        self.current = self.next.max(due);
        self.next = self.current + 1;
        skipped
    }

    /// Time and duration of the current tick in 100 ns units, counted from the first frame sent.
    fn timestamp(&mut self) -> (i64, i64) {
        let origin = *self.origin.get_or_insert(self.current);
        let at = |tick: u64| ((tick - origin) * 10_000_000 / self.fps) as i64;
        (at(self.current), at(self.current + 1) - at(self.current))
    }
}

/// Pool of NV12 GPU surfaces handed to the encoder; surfaces return to the pool once the
/// encoder releases them, so the converter never overwrites a frame that's still being encoded.
fn sample_allocator(gpu: &Gpu, width: u32, height: u32) -> Result<IMFVideoSampleAllocatorEx> {
    unsafe {
        let mut raw = std::ptr::null_mut();
        MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
        let allocator = IMFVideoSampleAllocatorEx::from_raw(raw);
        allocator.SetDirectXManager(&gpu.manager)?;

        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.expect("MFCreateAttributes succeeded without attributes");
        attrs.SetUINT32(&MF_SA_D3D11_BINDFLAGS, D3D11_BIND_RENDER_TARGET.0 as u32)?;

        let media_type = MFCreateMediaType()?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        media_type.SetUINT64(&MF_MT_FRAME_SIZE, encoder::pack(width, height))?;

        allocator.InitializeSampleAllocatorEx(2, 8, &attrs, &media_type)?;
        Ok(allocator)
    }
}

fn sample_texture(
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
) -> Result<(ID3D11Texture2D, u32)> {
    unsafe {
        let buffer = sample.GetBufferByIndex(0)?.cast::<IMFDXGIBuffer>()?;
        let mut raw = std::ptr::null_mut();
        buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
        Ok((
            ID3D11Texture2D::from_raw(raw),
            buffer.GetSubresourceIndex()?,
        ))
    }
}

/// Media Foundation lifetime for one recording.
///
/// COM/WinRT only needs a multithreaded apartment to exist; threads that never call
/// CoInitialize join it implicitly. It's kept for the whole process because windows-rs caches
/// WinRT activation factories in statics, and those can't outlive the apartment.
struct Runtime;

impl Runtime {
    fn start() -> Result<Self> {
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
