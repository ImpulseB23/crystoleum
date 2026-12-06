use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFTransform, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Audio, MFT_CATEGORY_AUDIO_ENCODER,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_OUTPUT_DATA_BUFFER,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
    MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_USER_DATA,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

use crate::encoder;
use crate::mux;
use crate::pipeline::{self, Epoch, Packet, Track};
use crate::Runtime;

const RATE: i64 = 48_000;
const CHANNELS: u16 = 2;
/// Bytes per frame of 16-bit stereo PCM.
const BLOCK: usize = 4;
/// AAC always encodes 1024 frames per packet; feeding exactly that keeps timestamps exact.
const AAC_FRAMES: usize = 1024;
/// 160 kbps, the second highest rate the Windows AAC encoder offers.
const AAC_BYTES_PER_SECOND: u32 = 20_000;
/// AAC-LC, level 2.
const AAC_PROFILE: u32 = 0x29;

const POLL: Duration = Duration::from_millis(10);
const REOPEN: Duration = Duration::from_millis(500);
const DEVICE_BUFFER: i64 = 2_000_000;
/// Timestamp jitter below this is ignored; beyond it the stream is resynced.
const TOLERANCE: i64 = RATE / 20;
/// With no data for this long (nothing playing, device unplugged) silence is written instead.
const IDLE_LAG: i64 = RATE / 5;
/// Idle silence stops this far behind real time so late-arriving real data still fits.
const IDLE_MARGIN: i64 = RATE / 10;

#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// Everything played through the default output device.
    System,
    Microphone,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system audio",
            Self::Microphone => "microphone",
        }
    }
}

/// What a container needs to describe an AAC track.
#[derive(Clone)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
    pub bytes_per_second: u32,
    pub profile: u32,
    /// HEAACWAVEINFO tail + AudioSpecificConfig, as produced by the encoder.
    pub user_data: Vec<u8>,
}

/// One audio source captured and encoded on its own thread. Packets are timestamped on the
/// session clock and arrive through `packets`.
pub struct AudioTrack {
    pub format: AudioFormat,
    pub packets: Receiver<Packet>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<()>>>,
}

impl AudioTrack {
    pub fn start(source: Source, track: Track, epoch: Epoch) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (tx, packets) = mpsc::channel();
        let worker = thread::Builder::new()
            .name(format!("iterum-{}", source.name().replace(' ', "-")))
            .spawn({
                let stop = stop.clone();
                move || {
                    let _runtime = Runtime::start()?;
                    let opened = Device::open(source).and_then(|d| Ok((d, AacEncoder::new()?)));
                    let (device, (encoder, format)) = match opened {
                        Ok(o) => o,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e.clone()));
                            return Err(e);
                        }
                    };
                    let _ = ready_tx.send(Ok(format));
                    capture(source, device, &encoder, track, epoch, &stop, &tx)
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

        match ready_rx.recv() {
            Ok(Ok(format)) => Ok(Self {
                format,
                packets,
                stop,
                worker: Some(worker),
            }),
            // The thread is already on its way out; a missing report means it panicked.
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => {
                let _ = worker.join();
                Err(Error::new(E_FAIL, "audio thread exited during startup"))
            }
        }
    }

    /// Stops capture and waits for the thread. Packets already sent stay readable.
    pub fn finish(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        match self.worker.take() {
            Some(worker) => worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            None => Ok(()),
        }
    }
}

impl Drop for AudioTrack {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn capture(
    source: Source,
    device: Device,
    encoder: &AacEncoder,
    track: Track,
    epoch: Epoch,
    stop: &AtomicBool,
    tx: &Sender<Packet>,
) -> Result<()> {
    let frame_at = |time: i64| time * RATE / 10_000_000;
    let time_at = |frame: i64| frame * 10_000_000 / RATE;

    let mut device = Some(device);
    let mut last_open = Instant::now();
    let mut timeline = Timeline::new(frame_at(epoch.elapsed()));
    // PCM waiting to fill an AAC packet; it ends at `timeline.pos`.
    let mut pcm: Vec<u8> = Vec::new();

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(POLL);

        match &device {
            Some(d) => {
                let read = d.read(epoch, |time, frames, data| {
                    let (silence, skip) = timeline.place(frame_at(time), frames as i64);
                    pcm.resize(pcm.len() + silence as usize * BLOCK, 0);
                    let keep = (frames as usize - skip as usize) * BLOCK;
                    match data {
                        Some(bytes) => pcm.extend_from_slice(&bytes[skip as usize * BLOCK..]),
                        None => pcm.resize(pcm.len() + keep, 0),
                    }
                });
                // Unplugged or the default device changed: carry on with silence and keep
                // trying to reopen whatever the default is now.
                if read.is_err() {
                    device = None;
                    last_open = Instant::now();
                }
            }
            None if last_open.elapsed() >= REOPEN => {
                device = Device::open(source).ok();
                last_open = Instant::now();
            }
            None => {}
        }

        let silence = timeline.idle(frame_at(epoch.elapsed()));
        pcm.resize(pcm.len() + silence as usize * BLOCK, 0);

        let packet_bytes = AAC_FRAMES * BLOCK;
        let mut used = 0;
        while pcm.len() - used >= packet_bytes {
            let first = timeline.pos - ((pcm.len() - used) / BLOCK) as i64;
            let time = time_at(first);
            let duration = time_at(first + AAC_FRAMES as i64) - time;
            let mut gone = false;
            let block = &pcm[used..used + packet_bytes];
            encoder.encode(track, block, time, duration, |packet| {
                gone |= tx.send(packet).is_err();
            })?;
            if gone {
                return Ok(());
            }
            used += packet_bytes;
        }
        pcm.drain(..used);
    }
    Ok(())
}

/// Places captured audio on a gapless frame grid that starts at the session epoch, so the encoded
/// track stays in step with the video clock even when the device delivers nothing.
struct Timeline {
    /// Index of the next frame to be written.
    pos: i64,
}

impl Timeline {
    fn new(start: i64) -> Self {
        Self { pos: start }
    }

    /// A packet of `frames` captured at frame index `at`. Returns how many frames of silence to
    /// write before it and how many of its leading frames to drop.
    fn place(&mut self, at: i64, frames: i64) -> (i64, i64) {
        let gap = at - self.pos;
        let (silence, skip) = if gap > TOLERANCE {
            (gap, 0)
        } else if gap < -TOLERANCE {
            (0, (-gap).min(frames))
        } else {
            (0, 0)
        };
        self.pos += silence + frames - skip;
        (silence, skip)
    }

    /// Called every poll with the current frame index. Returns silence to write when the source
    /// has gone quiet.
    fn idle(&mut self, now: i64) -> i64 {
        if now - self.pos <= IDLE_LAG {
            return 0;
        }
        let silence = now - IDLE_MARGIN - self.pos;
        self.pos += silence;
        silence
    }
}

/// A WASAPI capture stream delivering 48 kHz 16-bit stereo, whatever the device's own format.
struct Device {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl Device {
    fn open(source: Source) -> Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (flow, loopback) = match source {
                Source::System => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
                Source::Microphone => (eCapture, 0),
            };
            let endpoint = enumerator.GetDefaultAudioEndpoint(flow, eConsole)?;
            let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;

            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: CHANNELS,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: RATE as u32 * BLOCK as u32,
                nBlockAlign: BLOCK as u16,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            // The audio engine converts from the device's mix format for us.
            let flags = loopback
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                DEVICE_BUFFER,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture })
        }
    }

    /// Hands every queued packet to `sink` as (session time in 100 ns, frame count, PCM bytes or
    /// `None` for silence).
    fn read(&self, epoch: Epoch, mut sink: impl FnMut(i64, u32, Option<&[u8]>)) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                let mut qpc = 0u64;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;

                let time = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    epoch.elapsed() - frames as i64 * 10_000_000 / RATE
                } else {
                    epoch.since(qpc as i64)
                };
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let bytes =
                    (!silent).then(|| std::slice::from_raw_parts(data, frames as usize * BLOCK));
                sink(time, frames, bytes);
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// The Windows AAC-LC encoder (a synchronous MFT).
struct AacEncoder {
    activate: IMFActivate,
    mft: IMFTransform,
    output_size: u32,
}

impl AacEncoder {
    fn new() -> Result<(Self, AudioFormat)> {
        let activate = encoder::enumerate(
            MFT_CATEGORY_AUDIO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            (MFMediaType_Audio, MFAudioFormat_AAC),
        )?
        .into_iter()
        .next()
        .ok_or_else(|| Error::new(E_FAIL, "no AAC encoder"))?;

        unsafe {
            let mft: IMFTransform = activate.ActivateObject()?;
            let mut this = Self {
                activate,
                mft,
                output_size: 0,
            };

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, BLOCK as u32)?;
            input.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                RATE as u32 * BLOCK as u32,
            )?;
            this.mft.SetInputType(0, &input, 0)?;

            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
            output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
            output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BYTES_PER_SECOND)?;
            // Raw AAC packets, which is what MP4 stores.
            output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            output.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, AAC_PROFILE)?;
            this.mft.SetOutputType(0, &output, 0)?;

            // The encoder fills in the decoder config once the type is set.
            let current = this.mft.GetOutputCurrentType(0)?;
            let mut user_data = vec![0; current.GetBlobSize(&MF_MT_USER_DATA)? as usize];
            current.GetBlob(&MF_MT_USER_DATA, &mut user_data, None)?;
            let format = AudioFormat {
                sample_rate: RATE as u32,
                channels: CHANNELS as u32,
                bytes_per_second: AAC_BYTES_PER_SECOND,
                profile: AAC_PROFILE,
                user_data,
            };

            this.output_size = this.mft.GetOutputStreamInfo(0)?.cbSize;
            Ok((this, format))
        }
    }

    /// Feeds one block of PCM and hands back whatever packets the encoder has ready.
    fn encode(
        &self,
        track: Track,
        pcm: &[u8],
        time: i64,
        duration: i64,
        mut emit: impl FnMut(Packet),
    ) -> Result<()> {
        unsafe {
            self.mft
                .ProcessInput(0, &mux::memory_sample(pcm, time, duration)?, 0)?;
            loop {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(self.output_size)?)?;
                let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(Some(sample)),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0;
                let result = self.mft.ProcessOutput(0, &mut buffers, &mut status);
                let sample = ManuallyDrop::take(&mut buffers[0].pSample);
                drop(ManuallyDrop::take(&mut buffers[0].pEvents));
                match result {
                    Ok(()) => {
                        let sample = sample.expect("ProcessOutput keeps the caller's sample");
                        emit(Packet {
                            // Every AAC packet decodes on its own.
                            keyframe: true,
                            ..pipeline::packet(&sample, track)?
                        });
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) => return Err(e),
                }
            }
        }
    }
}

impl Drop for AacEncoder {
    fn drop(&mut self) {
        let _ = unsafe { self.activate.ShutdownObject() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contiguous_packets_pass_through() {
        let mut t = Timeline::new(0);
        assert_eq!(t.place(0, 480), (0, 0));
        // 3 ms of timestamp jitter is not a gap.
        assert_eq!(t.place(480 + 144, 480), (0, 0));
        assert_eq!(t.pos, 960);
    }

    #[test]
    fn gap_is_filled_with_silence() {
        let mut t = Timeline::new(0);
        t.place(0, 480);
        assert_eq!(t.place(48_480, 480), (48_000, 0));
        assert_eq!(t.pos, 48_960);
    }

    #[test]
    fn overlap_drops_leading_frames() {
        let mut t = Timeline::new(48_000);
        assert_eq!(t.place(48_000 - 4_800, 9_600), (0, 4_800));
        assert_eq!(t.pos, 48_000 + 4_800);
        // A packet entirely in the past is dropped whole.
        assert_eq!(t.place(0, 480), (0, 480));
    }

    #[test]
    fn idle_source_gets_silence_behind_real_time() {
        let mut t = Timeline::new(0);
        assert_eq!(t.idle(IDLE_LAG), 0);
        assert_eq!(t.idle(48_000), 48_000 - IDLE_MARGIN);
        // Real audio stamped "now" still lands after the silence.
        assert_eq!(t.place(48_000, 480), (IDLE_MARGIN, 0));
    }
}
