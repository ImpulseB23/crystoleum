use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFSample, IMFVideoSampleAllocatorEx, MF_E_SAMPLEALLOCATOR_EMPTY,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_SUBTYPE,
    MF_SA_D3D11_BINDFLAGS, MFCreateAttributes, MFCreateMediaType, MFCreateVideoSampleAllocatorEx,
    MFMediaType_Video, MFSampleExtension_CleanPoint,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{Error, Interface, Result};

use crate::audio::{self, AudioFormat, AudioInput, AudioSource, AudioTrack};
use crate::capture::ScreenCapture;
use crate::convert::Converter;
use crate::d3d::Gpu;
use crate::encoder::{self, Encoder, EncoderConfig, Event};
use crate::mux;
use crate::priority::{OnTime, Work};
use crate::programs::{Program, Programs, SLOTS, Slots};
use crate::source::{self, CaptureTarget};
use crate::voice::Processing;
use crate::{AudioLayout, CaptureOptions, RecordStats, Runtime, SessionInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Video,
    /// Index into `Formats::audio`.
    Audio(usize),
}

/// One encoded H.264 access unit or AAC packet. Owns its bytes so it can sit in the replay buffer
/// and cross threads without holding on to any Media Foundation objects.
#[derive(Clone)]
pub struct Packet {
    pub track: Track,
    pub data: Arc<[u8]>,
    /// Presentation time in 100 ns units since the session epoch.
    pub time: i64,
    pub duration: i64,
    pub keyframe: bool,
    /// Desktop audio was muted when this was recorded: it's only for recovering muted sound.
    pub muted: bool,
}

#[derive(Clone)]
pub struct VideoFormat {
    pub config: EncoderConfig,
    /// SPS + PPS in Annex B form.
    pub sequence_header: Vec<u8>,
}

/// Everything needed to write a session's packets into a container.
#[derive(Clone)]
pub struct Formats {
    pub video: VideoFormat,
    pub audio: Vec<AudioFormat>,
    /// Audio tracks that have a twin holding the same sound as it would be with nothing muted,
    /// as (track, twin). Twins never go into a clip; they're what muted sound is recovered from.
    pub kept: Vec<(usize, usize)>,
    /// What the first tracks hold, twins left out. The program tracks follow them.
    pub sounds: Vec<Sound>,
    /// Tracks that programs take as they're heard, if each has its own.
    pub slots: Range<usize>,
    /// A packet of silence, for the parts of a program's track in which it isn't heard.
    pub silence: Arc<[u8]>,
}

/// What one sound track of a file holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Everything together. Always the first track, the only one most players play.
    Mix,
    Microphone,
    Program(Program),
}

impl Formats {
    /// The audio tracks every clip has, in order: all but the twins and the programs.
    pub fn clip_tracks(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.slots.start).filter(|index| !self.kept.iter().any(|(_, twin)| twin == index))
    }

    /// For each of a clip's tracks, the track holding its sound with nothing muted: its twin,
    /// or itself if it has none.
    pub fn unmuted_tracks(&self) -> impl Iterator<Item = usize> + '_ {
        self.clip_tracks().map(|index| {
            self.kept
                .iter()
                .find(|(track, _)| *track == index)
                .map_or(index, |(_, twin)| *twin)
        })
    }
}

/// The moment a session starts. Video frames and audio packets are both timestamped against it,
/// which is what keeps them in sync.
#[derive(Clone, Copy)]
pub struct Epoch {
    /// Performance counter reading in 100 ns units, the scale WASAPI stamps audio with.
    qpc: i64,
    instant: Instant,
}

impl Epoch {
    pub fn now() -> Self {
        Self {
            qpc: qpc_now(),
            instant: Instant::now(),
        }
    }

    /// 100 ns units from the epoch to a performance counter reading.
    pub fn since(&self, qpc: i64) -> i64 {
        qpc - self.qpc
    }

    pub fn elapsed(&self) -> i64 {
        self.since(qpc_now())
    }
}

fn qpc_now() -> i64 {
    let (mut count, mut frequency) = (0, 0);
    // Neither call can fail on Windows XP or later.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    (count as i128 * 10_000_000 / frequency as i128) as i64
}

/// Monitor capture -> GPU convert -> hardware encode, plus the audio tracks running alongside.
/// Must be created and run on the same thread.
pub struct Pipeline {
    audio: Vec<AudioTrack>,
    audio_notes: Vec<String>,
    kept: Vec<(usize, usize)>,
    sounds: Vec<Sound>,
    silence: (Arc<[u8]>, AudioFormat),
    programs: Option<Programs>,
    epoch: Epoch,
    /// Taken by the thread that runs it once recording starts.
    ticker: Option<Ticker>,
    encoder: Encoder,
    config: EncoderConfig,
    // Declared last so it's dropped after everything that uses the device.
    _gpu: Gpu,
}

impl Pipeline {
    /// `slots` is told which program has which track.
    pub fn new(opts: &CaptureOptions, slots: Arc<Slots>) -> Result<Self> {
        let gpu = Gpu::new()?;
        let capture = ScreenCapture::new(&gpu.winrt, opts.target, opts.cursor)?;

        // Output size is fixed for the whole session; if a game changes the resolution, the
        // converter scales the new frames to it. A monitor counts at its desktop resolution
        // even if a game has already switched it to another one.
        let own = match opts.target {
            CaptureTarget::Monitor(index) => source::monitor_size(index),
            CaptureTarget::Window(_) => None,
        };
        let size = opts.frame.or(own).unwrap_or_else(|| {
            let size = capture.size();
            (size.Width as u32, size.Height as u32)
        });
        let (width, height) = output_size(size, opts.height);
        let full_chroma = opts.full_chroma && opts.codec.has_full_chroma();
        let config = EncoderConfig {
            codec: opts.codec,
            width,
            height,
            fps: opts.fps,
            rate: opts.rate,
            ten_bit: (opts.ten_bit && opts.codec.has_ten_bit()) || full_chroma,
            full_chroma,
        };
        let converter = Converter::new(
            &gpu,
            (config.width, config.height),
            opts.fps,
            opts.stretch,
            config.full_chroma,
        )?;
        let encoder = Encoder::new(&gpu, &config)?;
        let allocator = sample_allocator(&gpu, &config, queue_depth(config.fps))?;

        let epoch = Epoch::now();
        let mut audio = Vec::new();
        let mut audio_notes = Vec::new();
        let is_mic = |input: &AudioInput| matches!(input.source, AudioSource::Microphone(_));
        let desktop = opts.audio.iter().any(|input| !is_mic(input));
        // A single microphone is all there is to hear: nothing to keep apart.
        let separate =
            opts.audio_layout == AudioLayout::Separate && (desktop || opts.audio.len() > 1);
        // The mix comes first whatever the layout, since most players only play the first track.
        let mut groups: Vec<Vec<AudioInput>> = Vec::new();
        let mut sounds = Vec::new();
        if !opts.audio.is_empty() {
            groups.push(opts.audio.clone());
            sounds.push(Sound::Mix);
        }
        if separate {
            // A microphone's own track is left as it came in, so that what's done to it in the
            // mix can still be undone or redone afterwards. All but the echo, which can only be
            // taken out now, while what the speakers play is at hand.
            for mic in opts.audio.iter().filter(|input| is_mic(input)) {
                groups.push(vec![AudioInput {
                    voice: Processing {
                        echo: mic.voice.echo,
                        ..Default::default()
                    },
                    ..mic.clone()
                }]);
                sounds.push(Sound::Microphone);
            }
        }
        for sources in &groups {
            let track = Track::Audio(audio.len());
            let track = AudioTrack::start(
                sources.clone(),
                track,
                epoch,
                opts.mic_muted.clone(),
                opts.desktop_muted.clone(),
                opts.levels.clone(),
            )?;
            audio_notes.push(track.notes.join(" + "));
            audio.push(track);
        }
        // Every track with desktop sound in it again, deaf to the desktop mute, for recovering
        // muted sound later.
        let mut kept = Vec::new();
        for (index, sources) in groups.iter().enumerate().filter(|_| opts.keep_muted) {
            if sources.iter().all(is_mic) {
                continue;
            }
            let twin = audio.len();
            audio.push(AudioTrack::start(
                sources.clone(),
                Track::Audio(twin),
                epoch,
                opts.mic_muted.clone(),
                Arc::default(),
                Arc::default(),
            )?);
            kept.push((index, twin));
        }
        let programs = (separate && desktop).then(|| {
            Programs::start(
                &opts.audio,
                audio.len(),
                epoch,
                slots,
                opts.desktop_muted.clone(),
                opts.keep_muted,
            )
        });

        Ok(Self {
            audio,
            kept,
            sounds,
            silence: audio::silence()?,
            programs,
            audio_notes,
            epoch,
            ticker: Some(Ticker {
                capture,
                converter,
                allocator,
                still: opts.skip_still.then(Still::default),
                fps: config.fps,
            }),
            encoder,
            config,
            _gpu: gpu,
        })
    }

    pub fn info(&self) -> SessionInfo {
        SessionInfo {
            encoder: self.encoder.name.clone(),
            width: self.config.width,
            height: self.config.height,
            fps: self.config.fps,
        }
    }

    /// Runs until `stop` is set, handing every encoded packet to `sink`. The encoder is drained
    /// before returning, so the last frames aren't lost.
    pub fn run(
        mut self,
        stop: &AtomicBool,
        mut sink: impl FnMut(&Formats, Packet) -> Result<()>,
    ) -> Result<RecordStats> {
        let mut stats = RecordStats {
            encoder: self.encoder.name.clone(),
            width: self.config.width,
            height: self.config.height,
            audio: std::mem::take(&mut self.audio_notes),
            ..Default::default()
        };
        let mut formats: Option<Formats> = None;
        // Audio that arrives before the first video packet has defined the formats.
        let mut early: Vec<Packet> = Vec::new();
        let clock = Clock::new(self.epoch, self.config.fps);
        let ticker = self.ticker.take().expect("a pipeline runs once");
        // Frames are taken on a thread of their own and wait here to be encoded. An encoder held
        // up for a moment, by a game that has the whole graphics card, then costs nothing: the
        // frames of that moment are in the queue, with the times they were taken at.
        let (queue, frames) = mpsc::sync_channel::<Frame>(queue_depth(self.config.fps));

        let taken = thread::scope(|scope| -> Result<Taken> {
            let ticking = thread::Builder::new()
                .name("crystoleum-ticks".into())
                .spawn_scoped(scope, move || ticker.run(clock, stop, queue))
                .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

            let encoded = (|| -> Result<()> {
                let mut draining = false;
                loop {
                    for packet in self.sound() {
                        match &formats {
                            Some(f) => sink(f, packet)?,
                            None => early.push(packet),
                        }
                    }

                    match self.encoder.next_event()? {
                        Some(Event::NeedInput) if !draining => {
                            // The sound that has come in is passed on while waiting, since the
                            // encoder won't say anything until it's given a frame.
                            let frame = loop {
                                match frames.recv_timeout(IDLE) {
                                    Ok(frame) => break Some(frame),
                                    Err(RecvTimeoutError::Timeout) => {
                                        if let Some(f) = &formats {
                                            for packet in self.sound() {
                                                sink(f, packet)?;
                                            }
                                        }
                                    }
                                    // No more are coming: recording was stopped, or failed.
                                    Err(RecvTimeoutError::Disconnected) => break None,
                                }
                            };
                            match frame {
                                Some(frame) => {
                                    if frame.key {
                                        self.encoder.force_keyframe()?;
                                    }
                                    self.encoder.push(&frame.sample)?;
                                }
                                None => {
                                    self.encoder.drain()?;
                                    draining = true;
                                }
                            }
                        }
                        Some(Event::HaveOutput) => {
                            if let Some(sample) = self.encoder.pull()? {
                                let packet = packet(&sample, Track::Video)?;
                                let formats = match &formats {
                                    Some(f) => f,
                                    None => {
                                        let f = formats.insert(self.formats(&packet)?);
                                        for packet in early.drain(..) {
                                            sink(f, packet)?;
                                        }
                                        f
                                    }
                                };
                                sink(formats, packet)?;
                            }
                        }
                        Some(Event::DrainComplete) => return Ok(()),
                        _ => {}
                    }
                }
            })();
            // However encoding ended, nothing takes frames from the queue any more.
            drop(frames);
            let taken = ticking
                .join()
                .unwrap_or_else(|_| Err(Error::new(E_FAIL, "the frame thread panicked")));
            encoded?;
            taken
        })?;
        stats.frames = taken.frames;
        stats.repeated = taken.repeated;
        stats.dropped = taken.dropped;
        stats.still = taken.still;

        // Stop the audio threads, then pass on what they'd already produced.
        for track in &mut self.audio {
            track.finish()?;
        }
        if let Some(programs) = &mut self.programs {
            programs.finish();
        }
        if let Some(f) = &formats {
            for packet in self.sound() {
                sink(f, packet)?;
            }
        }
        Ok(stats)
    }

    /// The sound packets that have arrived since the last call.
    fn sound(&self) -> impl Iterator<Item = Packet> + '_ {
        self.audio
            .iter()
            .map(|track| &track.packets)
            .chain(self.programs.iter().map(|programs| &programs.packets))
            .flat_map(|packets| packets.try_iter())
    }

    /// `first` is the session's first video packet.
    fn formats(&self, first: &Packet) -> Result<Formats> {
        let own = self.audio.len();
        let slots = if self.programs.is_some() { SLOTS } else { 0 };
        let (silence, format) = &self.silence;
        let mut audio: Vec<_> = self.audio.iter().map(|t| t.format.clone()).collect();
        audio.resize(own + slots, format.clone());
        Ok(Formats {
            video: self.video_format(first)?,
            audio,
            kept: self.kept.clone(),
            sounds: self.sounds.clone(),
            slots: own..own + slots,
            silence: silence.clone(),
        })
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
            Err(_) => mux::parameter_sets(self.config.codec, &first.data),
        };
        Ok(VideoFormat {
            config: self.config.clone(),
            sequence_header,
        })
    }
}

/// Monitor size scaled down to `height` lines (never up), with even dimensions as H.264 needs.
pub fn output_size(monitor: (u32, u32), height: Option<u32>) -> (u32, u32) {
    let (w, h) = monitor;
    match height {
        Some(target) if target < h => {
            let scaled = (w as u64 * target as u64 + h as u64 / 2) / h as u64;
            (scaled as u32 & !1, target & !1)
        }
        _ => (w & !1, h & !1),
    }
}

pub fn packet(sample: &IMFSample, track: Track) -> Result<Packet> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes: Arc<[u8]> = std::slice::from_raw_parts(data, len as usize).into();
        buffer.Unlock()?;
        Ok(Packet {
            track,
            data: bytes,
            time: sample.GetSampleTime()?,
            duration: sample.GetSampleDuration()?,
            keyframe: sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0,
            muted: false,
        })
    }
}

/// How long frames may wait to be encoded before new ones are turned away, in seconds.
const QUEUE: f64 = 0.125;
/// How long the encoding thread waits for a frame before it looks at the sound again.
const IDLE: Duration = Duration::from_millis(4);

/// How many frames fit in the queue between taking and encoding them.
fn queue_depth(fps: u32) -> usize {
    ((fps as f64 * QUEUE).ceil() as usize).max(4)
}

/// A frame on its way to the encoder.
struct Frame {
    sample: IMFSample,
    /// Make it one a clip can start on.
    key: bool,
}

// SAFETY: a Media Foundation sample is free-threaded, and the texture in it belongs to a device
// whose context is protected for use from several threads (see `Gpu::new`).
unsafe impl Send for Frame {}

/// What became of the ticks of a recording.
#[derive(Default)]
struct Taken {
    frames: u64,
    repeated: u64,
    dropped: u64,
    still: u64,
}

/// Takes the screen's picture at every tick and readies it for the encoder.
struct Ticker {
    capture: ScreenCapture,
    converter: Converter,
    allocator: IMFVideoSampleAllocatorEx,
    /// What's needed to leave out frames of a picture that hasn't changed, if that's wanted.
    still: Option<Still>,
    fps: u32,
}

// SAFETY: its parts may be used from any one thread at a time. Windows' capture objects are
// created free-threaded, Media Foundation's allocator is free-threaded, and the converter draws
// through a D3D11 context that's protected for use from several threads (see `Gpu::new`).
unsafe impl Send for Ticker {}

impl Ticker {
    /// Runs until `stop` is set or nothing takes the frames any more.
    fn run(
        mut self,
        mut clock: Clock,
        stop: &AtomicBool,
        queue: SyncSender<Frame>,
    ) -> Result<Taken> {
        let _on_time = OnTime::enter(Work::Video);
        let _runtime = Runtime::start()?;
        let mut taken = Taken::default();
        while !stop.load(Ordering::Relaxed) {
            let Some(frame) = self.next_frame(&mut clock, &mut taken)? else {
                continue;
            };
            match queue.try_send(frame) {
                Ok(()) => taken.frames += 1,
                // The encoder is further behind than the queue is long.
                Err(TrySendError::Full(_)) => taken.dropped += 1,
                Err(TrySendError::Disconnected(_)) => break,
            }
        }
        Ok(taken)
    }

    /// Waits for the next tick and renders the screen image that was up at it into a fresh
    /// encoder surface, or the one before it again if nothing changed. Gives nothing back for a
    /// tick that gets no frame.
    fn next_frame(&mut self, clock: &mut Clock, stats: &mut Taken) -> Result<Option<Frame>> {
        stats.dropped += clock.wait();
        let (time, duration) = clock.timestamp();
        match self.capture.next_until(clock.due())? {
            Some(frame) => {
                let s = frame.size;
                self.converter
                    .load(&frame.texture, (s.Width as u32, s.Height as u32))?;
            }
            // Nothing to repeat yet: keep waiting for the very first frame.
            None if !self.converter.has_input() => return Ok(None),
            None => {
                if self
                    .still
                    .as_ref()
                    .is_some_and(|still| time - still.sent < STILL_EVERY)
                {
                    stats.still += 1;
                    return Ok(None);
                }
                stats.repeated += 1;
            }
        }
        let sample = match unsafe { self.allocator.AllocateSample() } {
            Ok(sample) => sample,
            // Every surface is still queued in the encoder; skip this tick.
            Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => {
                stats.dropped += 1;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let (texture, subresource) = sample_texture(&sample)?;
        self.converter.render(&texture, subresource)?;
        unsafe {
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
        }
        let mut key = false;
        if let Some(still) = &mut self.still {
            // The encoder starts a clip-able frame every so many frames, which with frames
            // left out is no longer every second. It's asked for one when a second has passed.
            still.frames += 1;
            if still.frames >= self.fps || still.keyed.is_none() {
                (still.frames, still.keyed) = (0, Some(time));
            } else if still.keyed.is_some_and(|keyed| time - keyed >= SECOND) {
                key = true;
                (still.frames, still.keyed) = (0, Some(time));
            }
            still.sent = time;
        }
        Ok(Some(Frame { sample, key }))
    }
}

/// A second on the session clock, in 100 ns units.
const SECOND: i64 = 10_000_000;
/// How often a frame is sent of a picture that isn't changing, so that a clip saved in the
/// middle of it ends no more than this short of the moment it was saved.
const STILL_EVERY: i64 = SECOND / 4;

/// Where leaving out frames of a still picture stands.
#[derive(Default)]
struct Still {
    /// When the last frame was sent.
    sent: i64,
    /// When the last frame a clip can start on was sent, and how many frames ago.
    keyed: Option<i64>,
    frames: u32,
}

/// Fixed-rate frame clock. Timestamps come from the tick index so the output is constant frame
/// rate no matter how irregularly the screen updates.
struct Clock {
    start: Instant,
    /// The epoch on the performance counter, the scale captured frames are stamped with.
    origin: i64,
    fps: u64,
    next: u64,
    current: u64,
}

impl Clock {
    fn new(epoch: Epoch, fps: u32) -> Self {
        let start = epoch.instant;
        let fps = fps as u64;
        // Encoder setup happens after the epoch; start at the tick that's due now.
        let next = (start.elapsed().as_nanos() * fps as u128 / 1_000_000_000) as u64 + 1;
        Self {
            start,
            origin: epoch.qpc,
            fps,
            next,
            current: next,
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

    /// When the current tick was due, on the performance counter in 100 ns units.
    fn due(&self) -> i64 {
        self.origin + self.timestamp().0
    }

    /// Time and duration of the current tick in 100 ns units since the epoch.
    fn timestamp(&self) -> (i64, i64) {
        let at = |tick: u64| (tick * 10_000_000 / self.fps) as i64;
        (at(self.current), at(self.current + 1) - at(self.current))
    }
}

/// Pool of GPU surfaces in the encoder's pixel format; surfaces return to the pool once the
/// encoder releases them, so the converter never overwrites a frame that's still being encoded.
fn sample_allocator(
    gpu: &Gpu,
    config: &EncoderConfig,
    queued: usize,
) -> Result<IMFVideoSampleAllocatorEx> {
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
        media_type.SetGUID(&MF_MT_SUBTYPE, &config.pixel_format())?;
        media_type.SetUINT64(
            &MF_MT_FRAME_SIZE,
            encoder::pack(config.width, config.height),
        )?;

        // As many as can wait to be encoded, and the few the encoder holds at a time. They're
        // only made as they're needed.
        allocator.InitializeSampleAllocatorEx(2, (queued + 8) as u32, &attrs, &media_type)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_size_scales_down_only() {
        assert_eq!(output_size((2560, 1440), None), (2560, 1440));
        assert_eq!(output_size((2560, 1440), Some(1080)), (1920, 1080));
        assert_eq!(output_size((2560, 1440), Some(2160)), (2560, 1440));
        assert_eq!(output_size((3440, 1440), Some(720)), (1720, 720));
        assert_eq!(output_size((1366, 768), None), (1366, 768));
    }
}
