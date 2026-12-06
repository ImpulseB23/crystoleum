use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{Interface, Result};
use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, D3D11_BIND_RENDER_TARGET};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFSample, IMFVideoSampleAllocatorEx, MFCreateAttributes, MFCreateMediaType,
    MFCreateVideoSampleAllocatorEx, MFMediaType_Video, MFSampleExtension_CleanPoint,
    MFVideoFormat_NV12, MF_E_SAMPLEALLOCATOR_EMPTY, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_SUBTYPE, MF_SA_D3D11_BINDFLAGS,
};

use crate::capture::MonitorCapture;
use crate::convert::Converter;
use crate::d3d::Gpu;
use crate::encoder::{self, Encoder, EncoderConfig, Event};
use crate::mux;
use crate::{CaptureOptions, RecordStats};

/// One encoded H.264 access unit. Owns its bytes so it can sit in the replay buffer and cross
/// threads without holding on to any Media Foundation objects.
#[derive(Clone)]
pub struct Packet {
    pub data: Arc<[u8]>,
    /// Presentation time in 100 ns units.
    pub time: i64,
    pub duration: i64,
    pub keyframe: bool,
}

/// Everything needed to write packets into a container.
#[derive(Clone)]
pub struct VideoFormat {
    pub config: EncoderConfig,
    /// SPS + PPS in Annex B form.
    pub sequence_header: Vec<u8>,
}

/// Monitor capture -> GPU convert -> hardware encode. Must be created and run on the same thread.
pub struct Pipeline {
    capture: MonitorCapture,
    converter: Converter,
    encoder: Encoder,
    allocator: IMFVideoSampleAllocatorEx,
    config: EncoderConfig,
    // Declared last so it's dropped after everything that uses the device.
    _gpu: Gpu,
}

impl Pipeline {
    pub fn new(opts: &CaptureOptions) -> Result<Self> {
        let gpu = Gpu::new()?;
        let capture = MonitorCapture::primary(&gpu.winrt, opts.cursor, opts.fps)?;

        // Output is fixed at the monitor's native size for the whole session; if a game changes
        // the resolution, the converter scales the new frames back up to it.
        let size = capture.size();
        let config = EncoderConfig {
            width: size.Width as u32 & !1,
            height: size.Height as u32 & !1,
            fps: opts.fps,
            bitrate: opts.bitrate,
        };
        let converter =
            Converter::new(&gpu, (config.width, config.height), opts.fps, opts.stretch)?;
        let encoder = Encoder::new(&gpu, &config)?;
        let allocator = sample_allocator(&gpu, config.width, config.height)?;
        Ok(Self {
            capture,
            converter,
            encoder,
            allocator,
            config,
            _gpu: gpu,
        })
    }

    /// Runs until `stop` is set, handing every encoded packet to `sink`. The encoder is drained
    /// before returning, so the last frames aren't lost.
    pub fn run(
        mut self,
        stop: &AtomicBool,
        mut sink: impl FnMut(&VideoFormat, Packet) -> Result<()>,
    ) -> Result<RecordStats> {
        let mut stats = RecordStats {
            encoder: self.encoder.name.clone(),
            width: self.config.width,
            height: self.config.height,
            ..Default::default()
        };
        let mut format: Option<VideoFormat> = None;
        let mut clock: Option<Clock> = None;
        let mut draining = false;

        loop {
            match self.encoder.next_event()? {
                Some(Event::NeedInput) if !draining => {
                    if stop.load(Ordering::Relaxed) {
                        self.encoder.drain()?;
                        draining = true;
                        continue;
                    }
                    let clock = clock.get_or_insert_with(|| Clock::new(self.config.fps));
                    let sample = self.next_frame(clock, &mut stats)?;
                    self.encoder.push(&sample)?;
                    stats.frames += 1;
                }
                Some(Event::HaveOutput) => {
                    if let Some(sample) = self.encoder.pull()? {
                        let packet = packet(&sample)?;
                        let format = match &format {
                            Some(f) => f,
                            None => format.insert(self.video_format(&packet)?),
                        };
                        sink(format, packet)?;
                    }
                }
                Some(Event::DrainComplete) => break,
                _ => {}
            }
        }
        Ok(stats)
    }

    /// Waits for the next tick and renders the newest screen image (or the previous one again if
    /// nothing changed) into a fresh encoder surface.
    fn next_frame(&mut self, clock: &mut Clock, stats: &mut RecordStats) -> Result<IMFSample> {
        let sample = loop {
            stats.dropped += clock.wait();
            match self.capture.next()? {
                Some(frame) => {
                    let s = frame.size;
                    self.converter
                        .load(&frame.texture, (s.Width as u32, s.Height as u32))?;
                }
                // Nothing to repeat yet: keep waiting for the very first frame.
                None if !self.converter.has_input() => continue,
                None => stats.repeated += 1,
            }
            match unsafe { self.allocator.AllocateSample() } {
                Ok(sample) => break sample,
                // Every surface is still queued in the encoder; skip this tick.
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => stats.dropped += 1,
                Err(e) => return Err(e),
            }
        };
        let (texture, subresource) = sample_texture(&sample)?;
        self.converter.render(&texture, subresource)?;
        let (time, duration) = clock.timestamp();
        unsafe {
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
        }
        Ok(sample)
    }

    /// The encoder's output type carries SPS/PPS on some drivers; otherwise they're taken from
    /// the first packet, which is always a keyframe.
    fn video_format(&self, first: &Packet) -> Result<VideoFormat> {
        let output = self.encoder.output_type()?;
        let sequence_header = match unsafe { output.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) } {
            Ok(len) => {
                let mut header = vec![0; len as usize];
                unsafe { output.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None)? };
                header
            }
            Err(_) => mux::parameter_sets(&first.data),
        };
        Ok(VideoFormat {
            config: self.config.clone(),
            sequence_header,
        })
    }
}

fn packet(sample: &IMFSample) -> Result<Packet> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes: Arc<[u8]> = std::slice::from_raw_parts(data, len as usize).into();
        buffer.Unlock()?;
        Ok(Packet {
            data: bytes,
            time: sample.GetSampleTime()?,
            duration: sample.GetSampleDuration()?,
            keyframe: sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0,
        })
    }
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

fn sample_texture(sample: &IMFSample) -> Result<(ID3D11Texture2D, u32)> {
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
