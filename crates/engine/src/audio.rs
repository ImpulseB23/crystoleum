use crate::priority::{OnTime, Work};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture, eConsole,
    eRender,
};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFTransform, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_MT_USER_DATA, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Audio, MFT_CATEGORY_AUDIO_ENCODER, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_OUTPUT_DATA_BUFFER,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, HRESULT, HSTRING, Interface, Owned, Ref, Result, implement};

use crate::Runtime;
use crate::encoder;
use crate::mux;
use crate::pipeline::{self, Epoch, Packet, Track};
use crate::source;
use crate::voice::{Chain, Processing};

const RATE: i64 = 48_000;
const CHANNELS: u16 = 2;
/// Bytes per frame of 16-bit stereo PCM.
pub(crate) const BLOCK: usize = 4;
/// AAC always encodes 1024 frames per packet; feeding exactly that keeps timestamps exact.
pub(crate) const AAC_FRAMES: usize = 1024;
/// 160 kbps, the second highest rate the Windows AAC encoder offers.
const AAC_BYTES_PER_SECOND: u32 = 20_000;
/// AAC-LC, level 2.
const AAC_PROFILE: u32 = 0x29;

pub(crate) const POLL: Duration = Duration::from_millis(10);
const REOPEN: Duration = Duration::from_millis(500);
/// How often a program source is checked for having been restarted.
const RECHECK: Duration = Duration::from_secs(2);
/// How often to look for programs that have started playing sound.
const NEWCOMERS: Duration = Duration::from_millis(500);
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);
const DEVICE_BUFFER: i64 = 2_000_000;
/// Timestamp jitter below this is ignored; beyond it the stream is resynced.
const TOLERANCE: i64 = RATE / 20;
/// With no data for this long (nothing playing, device unplugged) silence is written instead.
const IDLE_LAG: i64 = RATE / 5;
/// Idle silence stops this far behind real time so late-arriving real data still fits.
const IDLE_MARGIN: i64 = RATE / 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioSource {
    /// Everything played through the default output device.
    System,
    /// Only what one process (and the processes it starts) plays, e.g. a game or a music player.
    App(u32),
    /// The same, for a program named by its file name, e.g. `Spotify.exe`. Follows the program
    /// through restarts and records silence while it isn't running.
    Program(String),
    /// Every program that plays sound except the ones named, by file name. Each of the others
    /// is recorded on its own as it starts playing, so a named program's sound is never picked
    /// up, not even for a moment.
    AllExcept(Vec<String>),
    /// A recording device: the one with this id from `microphones()`, or the default one.
    Microphone(Option<String>),
}

/// A source and how loud it goes into the mix: 1 as it is, 0 silent.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioInput {
    pub source: AudioSource,
    pub volume: f32,
    /// For a microphone: what's done to it as it's recorded.
    pub voice: Processing,
}

impl From<AudioSource> for AudioInput {
    fn from(source: AudioSource) -> Self {
        Self {
            source,
            volume: 1.0,
            voice: Processing::default(),
        }
    }
}

/// How often the list of sound devices is read again.
const DEVICES: Duration = Duration::from_secs(2);

/// Asks which programs play sound, cheaply enough to do it many times a second: the devices are
/// only listed again now and then, and a process is asked its name once.
pub(crate) struct Sessions {
    enumerator: IMMDeviceEnumerator,
    managers: Vec<IAudioSessionManager2>,
    listed: Option<Instant>,
    names: HashMap<u32, Option<String>>,
}

impl Sessions {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            enumerator: unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? },
            managers: Vec::new(),
            listed: None,
            names: HashMap::new(),
        })
    }

    /// File names of the programs with a sound session on any output, sorted.
    pub(crate) fn programs(&mut self) -> Result<Vec<String>> {
        unsafe {
            if self.listed.is_none_or(|at| at.elapsed() >= DEVICES) {
                let devices = self
                    .enumerator
                    .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                // One that's just been unplugged has no sessions to list.
                self.managers = (0..devices.GetCount()?)
                    .filter_map(|i| {
                        devices
                            .Item(i)
                            .and_then(|device| {
                                device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                            })
                            .ok()
                    })
                    .collect();
                self.listed = Some(Instant::now());
            }
            let mut pids = Vec::new();
            for manager in &self.managers {
                let Ok(sessions) = manager.GetSessionEnumerator() else {
                    continue;
                };
                pids.extend((0..sessions.GetCount()?).filter_map(|i| {
                    let session = sessions.GetSession(i).ok()?;
                    session
                        .cast::<IAudioSessionControl2>()
                        .ok()?
                        .GetProcessId()
                        .ok()
                }));
            }
            pids.sort_unstable();
            pids.dedup();
            // A process id is given out again once its process has gone.
            self.names.retain(|pid, _| pids.binary_search(pid).is_ok());
            let mut names: Vec<String> = pids
                .into_iter()
                .filter_map(|pid| {
                    self.names
                        .entry(pid)
                        .or_insert_with(|| source::program_name(pid))
                        .clone()
                })
                .collect();
            names.sort_by_key(|name| name.to_lowercase());
            names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
            Ok(names)
        }
    }
}

/// File names of the programs that have played sound since they started, whichever output
/// device they use.
pub fn audio_programs() -> Result<Vec<String>> {
    let _runtime = Runtime::start()?;
    Sessions::new()?.programs()
}

/// The programs that play sound right now, and how they relate to ones that mustn't be recorded.
pub(crate) struct Playing {
    processes: source::Processes,
    except: Vec<String>,
    excepted: Vec<u32>,
    programs: Vec<String>,
}

impl Playing {
    pub(crate) fn now(programs: Vec<String>, except: &[String]) -> Self {
        let processes = source::Processes::snapshot();
        Self {
            excepted: except
                .iter()
                .flat_map(|name| processes.named(name))
                .collect(),
            except: except.to_vec(),
            processes,
            programs,
        }
    }

    pub(crate) fn root(&self, exe: &str) -> Option<u32> {
        self.processes.root(exe)
    }

    pub(crate) fn within(&self, pid: u32, root: u32) -> bool {
        self.processes.within(pid, root)
    }

    /// Whether a program started one of the excepted ones. A program is recorded together with
    /// everything it started, so recording it would let in what mustn't be.
    pub(crate) fn carries_excepted(&self, root: u32) -> bool {
        self.excepted.iter().any(|&pid| self.within(pid, root))
    }

    /// The programs to start recording, with their processes, given the ones that already are.
    pub(crate) fn newcomers(&self, mut recorded: Vec<(String, Option<u32>)>) -> Vec<(String, u32)> {
        let mut new = Vec::new();
        for program in &self.programs {
            let same = |name: &String| name.eq_ignore_ascii_case(program);
            if self.except.iter().any(same) || recorded.iter().any(|(name, _)| same(name)) {
                continue;
            }
            let Some(root) = self.root(program) else {
                continue;
            };
            // One started by a program already recorded, or that started one, is in it already:
            // adding it would record the same sound twice.
            let doubled = recorded
                .iter()
                .filter_map(|(_, pid)| *pid)
                .any(|pid| self.within(root, pid) || self.within(pid, root));
            if self.carries_excepted(root) || doubled {
                continue;
            }
            recorded.push((program.clone(), Some(root)));
            new.push((program.clone(), root));
        }
        new
    }
}

/// A recording device that's plugged in and enabled.
#[derive(Clone, Debug)]
pub struct Microphone {
    pub id: String,
    pub name: String,
    /// The one Windows uses unless told otherwise.
    pub default: bool,
}

pub fn microphones() -> Result<Vec<Microphone>> {
    let _runtime = Runtime::start()?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let default = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .and_then(|device| device_id(&device))
            .ok();
        let devices = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        (0..devices.GetCount()?)
            .map(|i| {
                let device = devices.Item(i)?;
                let id = device_id(&device)?;
                let name = device
                    .OpenPropertyStore(STGM_READ)?
                    .GetValue(&PKEY_Device_FriendlyName)?;
                Ok(Microphone {
                    default: default.as_deref() == Some(id.as_str()),
                    id,
                    name: name.to_string(),
                })
            })
            .collect()
    }
}

unsafe fn device_id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let id = device.GetId()?;
        let text = String::from_utf16_lossy(id.as_wide());
        CoTaskMemFree(Some(id.0.cast()));
        Ok(text)
    }
}

impl AudioSource {
    fn program_pid(&self) -> Option<u32> {
        match self {
            Self::Program(exe) => source::program_root(exe),
            _ => None,
        }
    }

    fn name(&self) -> String {
        match self {
            Self::System => "system audio".into(),
            Self::App(pid) => format!("app {pid}"),
            Self::Program(exe) => exe.clone(),
            Self::AllExcept(_) => "desktop audio".into(),
            Self::Microphone(_) => "microphone".into(),
        }
    }
}

/// How loud each kind of source has been lately, for a level meter. The capture threads raise
/// these as audio comes in; reading them starts the next measurement.
#[derive(Default)]
pub struct AudioLevels {
    desktop: AtomicU32,
    microphone: AtomicU32,
}

impl AudioLevels {
    /// Loudest sample since the last call, from 0 for silence to 1 for full scale, as (desktop or
    /// app audio, microphones).
    pub fn take(&self) -> (f32, f32) {
        let read = |peak: &AtomicU32| peak.swap(0, Ordering::Relaxed) as f32 / 32768.0;
        (read(&self.desktop), read(&self.microphone))
    }

    fn raise(&self, source: &AudioSource, pcm: &[u8]) {
        let peak = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample).unsigned_abs() as u32)
            .max()
            .unwrap_or(0);
        let meter = match source {
            AudioSource::Microphone(_) => &self.microphone,
            AudioSource::System
            | AudioSource::App(_)
            | AudioSource::Program(_)
            | AudioSource::AllExcept(_) => &self.desktop,
        };
        meter.fetch_max(peak, Ordering::Relaxed);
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

/// One output audio track: its sources are captured, mixed and encoded on a single thread.
/// Packets are timestamped on the session clock and arrive through `packets`.
pub struct AudioTrack {
    pub format: AudioFormat,
    /// One line per source, noting any that couldn't be opened yet.
    pub notes: Vec<String>,
    pub packets: Receiver<Packet>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<()>>>,
}

impl AudioTrack {
    pub fn start(
        sources: Vec<AudioInput>,
        track: Track,
        epoch: Epoch,
        mic_muted: Arc<AtomicBool>,
        desktop_muted: Arc<AtomicBool>,
        levels: Arc<AudioLevels>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (tx, packets) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("crystoleum-audio".into())
            .spawn({
                let stop = stop.clone();
                move || {
                    let _on_time = OnTime::enter(Work::Sound);
                    let _runtime = Runtime::start()?;
                    let (encoder, format) = match AacEncoder::new() {
                        Ok(e) => e,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e.clone()));
                            return Err(e);
                        }
                    };
                    let start = aligned_frame(epoch);
                    let inputs: Vec<Input> =
                        sources.into_iter().map(|s| Input::new(s, start)).collect();
                    let notes = inputs.iter().map(Input::note).collect();
                    let _ = ready_tx.send(Ok((format, notes)));
                    let mixer = Mixer {
                        inputs,
                        encoder,
                        track,
                        epoch,
                        mixed: start,
                    };
                    mixer.run(&stop, (&mic_muted, &desktop_muted), &levels, &tx)
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;

        match ready_rx.recv() {
            Ok(Ok((format, notes))) => Ok(Self {
                format,
                notes,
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

/// One source feeding a track. A source that can't be opened (no mic plugged in, app not
/// running) contributes silence and is retried, so the track layout never changes mid-session.
pub(crate) struct Input {
    source: AudioSource,
    volume: f32,
    /// The process a program source is being recorded from, to notice when it restarts.
    pub(crate) pid: Option<u32>,
    last_check: Instant,
    device: std::result::Result<Device, Error>,
    last_open: Instant,
    timeline: Timeline,
    /// PCM not yet mixed. Every input's buffer starts at the same frame and ends at its
    /// `timeline.pos`.
    pub(crate) pcm: Vec<u8>,
    voice: Option<Chain>,
    /// For a microphone that what the speakers play is taken out of: what they play, and
    /// what the microphone has picked up that the speakers' side hasn't reached yet.
    speakers: Option<Box<Input>>,
    waiting: Vec<u8>,
}

impl Input {
    pub(crate) fn new(input: AudioInput, start: i64) -> Self {
        let AudioInput {
            source,
            volume,
            voice,
        } = input;
        let microphone = matches!(source, AudioSource::Microphone(_));
        let speakers = (voice.echo && microphone)
            .then(|| Box::new(Self::new(AudioSource::System.into(), start)));
        Self {
            voice: Chain::new(voice).filter(|_| microphone),
            speakers,
            waiting: Vec::new(),
            device: Device::open(&source),
            pid: source.program_pid(),
            last_check: Instant::now(),
            volume,
            source,
            last_open: Instant::now(),
            timeline: Timeline::new(start),
            pcm: Vec::new(),
        }
    }

    fn note(&self) -> String {
        match &self.device {
            Ok(_) => self.source.name(),
            Err(_) if matches!(self.source, AudioSource::AllExcept(_)) => self.source.name(),
            Err(e) => format!("{} unavailable: {}", self.source.name(), e.message()),
        }
    }

    /// Waits until there's sound to collect with `poll`, for `limit` at most.
    pub(crate) fn wait(&self, limit: Duration) {
        match &self.device {
            Ok(device) => device.wait(limit),
            Err(_) => thread::sleep(limit),
        }
    }

    pub(crate) fn poll(&mut self, epoch: Epoch, muted: bool, levels: &AudioLevels) {
        // A program that was closed and opened again is a new process to record from.
        if self.last_check.elapsed() >= RECHECK {
            self.last_check = Instant::now();
            // Finding it means going through every process, so only once its own has gone.
            if !self.pid.is_some_and(source::running) {
                let pid = self.source.program_pid();
                if pid != self.pid {
                    self.pid = pid;
                    self.device = Device::open(&self.source);
                    self.last_open = Instant::now();
                }
            }
        }
        let volume = self.volume;
        // With an echo to take out, what's captured waits for the speakers' side first.
        let direct = self.speakers.is_none();
        let (timeline, voice) = (&mut self.timeline, &mut self.voice);
        let pcm = if direct {
            &mut self.pcm
        } else {
            &mut self.waiting
        };
        match &self.device {
            Ok(device) => {
                let read = device.read(epoch, |time, frames, data| {
                    let (silence, skip) = timeline.place(frame_at(time), frames as i64);
                    pcm.resize(pcm.len() + silence as usize * BLOCK, 0);
                    let keep = (frames as usize - skip as usize) * BLOCK;
                    match data.filter(|_| !muted) {
                        Some(bytes) => {
                            let from = pcm.len();
                            pcm.extend_from_slice(&bytes[skip as usize * BLOCK..]);
                            if matches!(self.source, AudioSource::Microphone(_)) {
                                center(&mut pcm[from..]);
                            }
                            if direct {
                                if let Some(voice) = voice {
                                    voice.process(&mut pcm[from..], None);
                                }
                                scale(&mut pcm[from..], volume);
                                levels.raise(&self.source, &pcm[from..]);
                            }
                        }
                        None => pcm.resize(pcm.len() + keep, 0),
                    }
                });
                // Unplugged or the default device changed: carry on with silence and keep
                // trying to reopen whatever the default is now.
                if let Err(e) = read {
                    log::warn!("{} lost: {}", self.source.name(), e.message());
                    self.device = Err(e);
                    self.last_open = Instant::now();
                }
            }
            Err(_) if self.last_open.elapsed() >= REOPEN => {
                self.device = Device::open(&self.source);
                if self.device.is_ok() {
                    log::info!("{} back", self.source.name());
                }
                self.last_open = Instant::now();
            }
            Err(_) => {}
        }
        let silence = timeline.idle(frame_at(epoch.elapsed()));
        pcm.resize(pcm.len() + silence as usize * BLOCK, 0);

        let Some(speakers) = &mut self.speakers else {
            return;
        };
        // Its level isn't the desktop's to show, and it's heard whatever is muted.
        speakers.poll(epoch, false, &AudioLevels::default());
        let ready = self.waiting.len().min(speakers.pcm.len());
        let from = self.pcm.len();
        self.pcm.extend(self.waiting.drain(..ready));
        if let Some(voice) = &mut self.voice {
            voice.process(&mut self.pcm[from..], Some(&speakers.pcm[..ready]));
        }
        speakers.pcm.drain(..ready);
        scale(&mut self.pcm[from..], volume);
        levels.raise(&self.source, &self.pcm[from..]);
    }
}

/// Mixes a track's inputs and encodes the result.
struct Mixer {
    inputs: Vec<Input>,
    encoder: AacEncoder,
    track: Track,
    epoch: Epoch,
    /// First frame that hasn't been encoded yet.
    mixed: i64,
}

impl Mixer {
    /// With an `AllExcept` source in the mix: starts recording any program that has begun to
    /// play sound and isn't one of the excepted ones, and drops any that has started one since:
    /// nothing an excepted program plays may reach the mix by way of another.
    fn add_newcomers(&mut self, sessions: &mut Sessions) {
        let Some((except, volume)) = self.inputs.iter().find_map(|input| match &input.source {
            AudioSource::AllExcept(except) => Some((except.clone(), input.volume)),
            _ => None,
        }) else {
            return;
        };
        let Ok(programs) = sessions.programs() else {
            return;
        };
        let playing = Playing::now(programs, &except);
        self.inputs.retain(|input| {
            !matches!(input.source, AudioSource::Program(_))
                || !input.pid.is_some_and(|pid| playing.carries_excepted(pid))
        });
        let recorded = self
            .inputs
            .iter()
            .filter_map(|input| match &input.source {
                AudioSource::Program(name) => Some((name.clone(), input.pid)),
                _ => None,
            })
            .collect();
        for (program, _) in playing.newcomers(recorded) {
            let input = AudioInput {
                source: AudioSource::Program(program),
                volume,
                voice: Processing::default(),
            };
            // Every input's buffer starts at the first frame not mixed yet.
            self.inputs.push(Input::new(input, self.mixed));
        }
    }

    fn run(
        mut self,
        stop: &AtomicBool,
        (mic_muted, desktop_muted): (&AtomicBool, &AtomicBool),
        levels: &AudioLevels,
        tx: &Sender<Packet>,
    ) -> Result<()> {
        let packet_bytes = AAC_FRAMES * BLOCK;
        let mut block = vec![0u8; packet_bytes];

        let mut sessions = Sessions::new()?;
        let mut looked = Instant::now() - NEWCOMERS;
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(POLL);
            if looked.elapsed() >= NEWCOMERS {
                looked = Instant::now();
                self.add_newcomers(&mut sessions);
            }
            let mic_muted = mic_muted.load(Ordering::Relaxed);
            let desktop_muted = desktop_muted.load(Ordering::Relaxed);
            for input in &mut self.inputs {
                let muted = match input.source {
                    AudioSource::Microphone(_) => mic_muted,
                    AudioSource::System
                    | AudioSource::App(_)
                    | AudioSource::Program(_)
                    | AudioSource::AllExcept(_) => desktop_muted,
                };
                input.poll(self.epoch, muted, levels);
            }

            // Only frames every input has reached can be mixed.
            let ready = self.inputs.iter().map(|i| i.pcm.len()).min().unwrap_or(0) / packet_bytes;
            for n in 0..ready {
                let range = n * packet_bytes..(n + 1) * packet_bytes;
                mix(
                    self.inputs.iter().map(|i| &i.pcm[range.clone()]),
                    &mut block,
                );
                let time = time_at(self.mixed);
                let duration = time_at(self.mixed + AAC_FRAMES as i64) - time;
                let mut gone = false;
                self.encoder
                    .encode(self.track, &block, time, duration, |packet| {
                        gone |= tx.send(packet).is_err();
                    })?;
                if gone {
                    return Ok(());
                }
                self.mixed += AAC_FRAMES as i64;
            }
            for input in &mut self.inputs {
                input.pcm.drain(..ready * packet_bytes);
            }
        }
        Ok(())
    }
}

/// Time of a frame in 100 ns units since the epoch.
pub(crate) fn time_at(frame: i64) -> i64 {
    frame * 10_000_000 / RATE
}

/// The frame that plays at `time`, the inverse of `time_at`.
pub(crate) fn frame_at(time: i64) -> i64 {
    (time * RATE + 5_000_000).div_euclid(10_000_000)
}

/// The frame a track starting now begins at. All tracks start on a multiple of the packet
/// length, so their packets line up with each other.
pub(crate) fn aligned_frame(epoch: Epoch) -> i64 {
    frame_at(epoch.elapsed()) / AAC_FRAMES as i64 * AAC_FRAMES as i64
}

/// One AAC packet of silence, for the stretches of a track in which nothing plays, and the
/// format it's in.
pub(crate) fn silence() -> Result<(Arc<[u8]>, AudioFormat)> {
    let (encoder, format) = AacEncoder::new()?;
    let pcm = vec![0; AAC_FRAMES * BLOCK];
    let mut last = None;
    // The first packets also hold the encoder settling in.
    for n in 0..8 {
        let time = time_at(n * AAC_FRAMES as i64);
        let duration = time_at((n + 1) * AAC_FRAMES as i64) - time;
        encoder.encode(Track::Audio(0), &pcm, time, duration, |packet| {
            last = Some(packet.data);
        })?;
    }
    last.map(|packet| (packet, format))
        .ok_or_else(|| Error::new(E_FAIL, "the AAC encoder returned nothing"))
}

/// Puts a voice in the middle. An audio interface hands over a microphone on one side of a
/// stereo pair, and it would be heard in one ear only.
fn center(pcm: &mut [u8]) {
    for frame in pcm.as_chunks_mut::<BLOCK>().0 {
        let left = i16::from_le_bytes([frame[0], frame[1]]) as i32;
        let right = i16::from_le_bytes([frame[2], frame[3]]) as i32;
        let both = (((left + right) / 2) as i16).to_le_bytes();
        frame[..2].copy_from_slice(&both);
        frame[2..].copy_from_slice(&both);
    }
}

/// Changes how loud 16-bit samples are, clipping what no longer fits.
fn scale(pcm: &mut [u8], volume: f32) {
    if volume == 1.0 {
        return;
    }
    for sample in pcm.as_chunks_mut::<2>().0 {
        let scaled = i16::from_le_bytes(*sample) as f32 * volume;
        *sample = (scaled.clamp(i16::MIN as f32, i16::MAX as f32) as i16).to_le_bytes();
    }
}

/// Sums 16-bit little-endian PCM streams of equal length into `out`, clipping at full scale.
fn mix<'a>(inputs: impl Iterator<Item = &'a [u8]>, out: &mut [u8]) {
    out.fill(0);
    for input in inputs {
        let (out, input) = (out.as_chunks_mut::<2>().0, input.as_chunks::<2>().0);
        for (o, i) in out.iter_mut().zip(input) {
            *o = i16::from_le_bytes(*o)
                .saturating_add(i16::from_le_bytes(*i))
                .to_le_bytes();
        }
    }
}

/// Places captured audio on a gapless frame grid that starts at the session epoch, so the encoded
/// track stays in step with the video clock even when the device delivers nothing.
struct Timeline {
    /// Index of the next frame to be written.
    pos: i64,
    /// The last thing written was sound, so a small gap to the next is only jitter.
    running: bool,
}

impl Timeline {
    fn new(start: i64) -> Self {
        Self {
            pos: start,
            running: false,
        }
    }

    /// A packet of `frames` captured at frame index `at`. Returns how many frames of silence to
    /// write before it and how many of its leading frames to drop.
    fn place(&mut self, at: i64, frames: i64) -> (i64, i64) {
        let gap = at - self.pos;
        // After silence the sound goes exactly where it belongs.
        let tolerance = if self.running { TOLERANCE } else { 0 };
        let (silence, skip) = if gap > tolerance {
            (gap, 0)
        } else if gap < -tolerance {
            (0, (-gap).min(frames))
        } else {
            (0, 0)
        };
        self.running = true;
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
        self.running = false;
        silence
    }
}

/// A WASAPI capture stream delivering 48 kHz 16-bit stereo, whatever the device's own format.
struct Device {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    /// Set whenever a program's stream has sound to collect. It holds too little to be left
    /// waiting, and says nothing while the program is quiet.
    ready: Option<Owned<HANDLE>>,
}

impl Device {
    fn open(source: &AudioSource) -> Result<Self> {
        unsafe {
            let (client, loopback) = match source {
                AudioSource::System => (endpoint_client(eRender)?, AUDCLNT_STREAMFLAGS_LOOPBACK),
                AudioSource::App(pid) => (process_client(*pid)?, AUDCLNT_STREAMFLAGS_LOOPBACK),
                AudioSource::Program(exe) => {
                    let pid = source::program_root(exe)
                        .ok_or_else(|| Error::new(E_FAIL, "the program isn't running"))?;
                    (process_client(pid)?, AUDCLNT_STREAMFLAGS_LOOPBACK)
                }
                // Has no stream of its own: the programs it stands for are added to the mix one
                // by one, and this input keeps the track going while none of them plays.
                AudioSource::AllExcept(_) => {
                    return Err(Error::new(E_FAIL, "recorded program by program"));
                }
                AudioSource::Microphone(None) => (endpoint_client(eCapture)?, 0),
                AudioSource::Microphone(Some(id)) => (device_client(id)?, 0),
            };
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: CHANNELS,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: RATE as u32 * BLOCK as u32,
                nBlockAlign: BLOCK as u16,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let ready = match source {
                AudioSource::App(_) | AudioSource::Program(_) => {
                    Some(Owned::new(CreateEventW(None, false, false, None)?))
                }
                _ => None,
            };
            let signalled = if ready.is_some() {
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            } else {
                0
            };
            // The audio engine converts from the device's mix format for us.
            let flags = loopback
                | signalled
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
            if let Some(ready) = &ready {
                client.SetEventHandle(**ready)?;
            }
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                ready,
            })
        }
    }

    /// Waits for sound to collect, for `limit` at most.
    fn wait(&self, limit: Duration) {
        match &self.ready {
            Some(ready) => unsafe {
                WaitForSingleObject(**ready, limit.as_millis() as u32);
            },
            None => thread::sleep(limit.min(POLL)),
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

                // Process loopback streams don't always stamp their packets.
                let unstamped =
                    flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || qpc == 0;
                let time = if unstamped {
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

unsafe fn endpoint_client(flow: windows::Win32::Media::Audio::EDataFlow) -> Result<IAudioClient> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)?
            .Activate(CLSCTX_ALL, None)
    }
}

unsafe fn device_client(id: &str) -> Result<IAudioClient> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        enumerator
            .GetDevice(&HSTRING::from(id))?
            .Activate(CLSCTX_ALL, None)
    }
}

/// A loopback client for one process tree (Windows 10 2004 and later).
unsafe fn process_client(pid: u32) -> Result<IAudioClient> {
    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Completed(Sender<()>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Completed_Impl {
        fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
            let _ = self.0.send(());
            Ok(())
        }
    }

    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // PROPVARIANT's Drop frees a blob with CoTaskMemFree, but this one borrows `params` from the
    // stack, so it must never be dropped.
    let mut prop = ManuallyDrop::new(PROPVARIANT::default());
    unsafe {
        let inner = &mut *prop.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: (&raw mut params).cast(),
        };
    }

    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Completed(tx).into();
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*prop),
            &handler,
        )?;
        rx.recv_timeout(ACTIVATION_TIMEOUT)
            .map_err(|_| Error::new(E_FAIL, "audio activation timed out"))?;

        let mut status = HRESULT(0);
        let mut client = None;
        operation.GetActivateResult(&mut status, &mut client)?;
        status.ok()?;
        client
            .ok_or_else(|| Error::new(E_FAIL, "audio activation returned nothing"))?
            .cast()
    }
}

/// The Windows AAC-LC encoder (a synchronous MFT).
pub(crate) struct AacEncoder {
    activate: IMFActivate,
    mft: IMFTransform,
    output_size: u32,
}

impl AacEncoder {
    pub(crate) fn new() -> Result<(Self, AudioFormat)> {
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
    pub(crate) fn encode(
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

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn mix_sums_and_clips() {
        let a = pcm(&[100, -200, 30_000, -30_000]);
        let b = pcm(&[50, 50, 10_000, -10_000]);
        let mut out = vec![0xff; a.len()];
        mix([a.as_slice(), b.as_slice()].into_iter(), &mut out);
        assert_eq!(out, pcm(&[150, -150, i16::MAX, i16::MIN]));
    }

    #[test]
    fn a_microphone_on_one_side_is_heard_on_both() {
        let mut samples = pcm(&[1000, 0, -600, -200]);
        center(&mut samples);
        assert_eq!(samples, pcm(&[500, 500, -400, -400]));
    }

    #[test]
    fn scale_changes_loudness_and_clips() {
        let mut samples = pcm(&[1000, -1000, 30000]);
        scale(&mut samples, 0.5);
        assert_eq!(samples, pcm(&[500, -500, 15000]));
        scale(&mut samples, 4.0);
        assert_eq!(samples, pcm(&[2000, -2000, i16::MAX]));
    }

    #[test]
    fn mix_of_nothing_is_silence() {
        let mut out = vec![0xff; 8];
        mix(std::iter::empty(), &mut out);
        assert_eq!(out, vec![0; 8]);
    }

    #[test]
    fn contiguous_packets_pass_through() {
        let mut t = Timeline::new(0);
        assert_eq!(t.place(0, 480), (0, 0));
        // 3 ms of timestamp jitter is not a gap.
        assert_eq!(t.place(480 + 144, 480), (0, 0));
        assert_eq!(t.pos, 960);
    }

    #[test]
    fn sound_after_silence_starts_where_it_belongs() {
        let mut t = Timeline::new(0);
        assert_eq!(t.place(1_000, 480), (1_000, 0));
        let silence = t.idle(48_000);
        let at = 1_480 + silence + 700;
        assert_eq!(t.place(at, 480), (700, 0));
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

    #[test]
    fn frames_and_times_convert_both_ways() {
        for n in [0, 1, 7, 1000, 123_456] {
            let frame = n * AAC_FRAMES as i64;
            assert_eq!(frame_at(time_at(frame)), frame);
        }
    }
}
