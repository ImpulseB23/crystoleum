//! Frame rate of the program in front, from the events Windows itself emits whenever a program
//! hands over a finished frame. It's where PresentMon gets its numbers, and nothing is loaded
//! into the game.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, ENABLE_TRACE_PARAMETERS,
    ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR,
    EVENT_FILTER_EVENT_ID, EVENT_FILTER_TYPE_EVENT_ID, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, ProcessTrace,
    StartTraceW, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::core::{Error, GUID, PCWSTR, PWSTR, Result, w};

use crate::lock;

const SESSION: PCWSTR = w!("CrystoleumFrames");
const SECOND: i64 = 10_000_000;
/// How far back the 1% low looks.
const HISTORY: i64 = 30 * SECOND;
/// Windows hands events over about once a second, so the newest one is always a little old.
const STALE: i64 = 3 * SECOND;
/// Fewer frames than this say nothing about the slowest 1%.
const ENOUGH: usize = 100;

/// Where a frame was reported from. A DirectX game is reported by DirectX and by the graphics
/// kernel; Vulkan and OpenGL only by the kernel.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Dxgi,
    D3d9,
    Kernel,
}

struct Provider {
    source: Source,
    id: GUID,
    keyword: u64,
    /// The events sent when a frame is handed over.
    events: &'static [u16],
}

const PROVIDERS: [Provider; 3] = [
    Provider {
        source: Source::Dxgi,
        id: GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9),
        keyword: 0x2,
        // Present and PresentMultiplaneOverlay.
        events: &[42, 55],
    },
    Provider {
        source: Source::D3d9,
        id: GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9),
        keyword: 0x2,
        events: &[1],
    },
    Provider {
        source: Source::Kernel,
        id: GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d),
        keyword: 0x8000000,
        events: &[184],
    },
];

/// Set on frames a program only checked it could show, without showing them.
const DXGI_PRESENT_TEST: u32 = 1;

#[derive(Debug, PartialEq)]
pub struct Rate {
    pub fps: f64,
    /// Average frame rate of the slowest 1% of frames.
    pub low: Option<f64>,
    pub frame_ms: f64,
}

#[derive(Default)]
struct Log {
    process: u32,
    /// When each frame was handed over, by where it was reported and the swap chain it's from.
    chains: HashMap<(Source, u64), VecDeque<i64>>,
}

impl Log {
    fn add(&mut self, source: Source, chain: u64, time: i64) {
        let times = self.chains.entry((source, chain)).or_default();
        times.push_back(time);
        while times.front().is_some_and(|&first| time - first > HISTORY) {
            times.pop_front();
        }
    }

    fn rate(&mut self, now: i64) -> Option<Rate> {
        self.chains
            .retain(|_, times| times.back().is_some_and(|&last| now - last < STALE));
        let source = [Source::Dxgi, Source::D3d9, Source::Kernel]
            .into_iter()
            .find(|source| self.chains.keys().any(|(s, _)| s == source))?;
        // A program can have several pictures on screen; the busiest one is the game.
        let recent = |times: &VecDeque<i64>| {
            let end = times.back().copied().unwrap_or_default();
            times
                .iter()
                .rev()
                .take_while(|&&t| end - t <= SECOND)
                .count()
        };
        let (count, times) = self
            .chains
            .iter()
            .filter(|((s, _), _)| *s == source)
            .map(|(_, times)| (recent(times), times))
            .max_by_key(|(count, _)| *count)?;
        if count < 2 {
            return None;
        }
        let span = times[times.len() - 1] - times[times.len() - count];
        let frame = span as f64 / (count - 1) as f64;

        let mut gaps: Vec<i64> = times
            .iter()
            .zip(times.iter().skip(1))
            .map(|(a, b)| b - a)
            .collect();
        let low = (gaps.len() >= ENOUGH).then(|| {
            gaps.sort_unstable_by(|a, b| b.cmp(a));
            let slowest = &gaps[..gaps.len() / 100];
            SECOND as f64 * slowest.len() as f64 / slowest.iter().sum::<i64>().max(1) as f64
        });
        Some(Rate {
            fps: SECOND as f64 / frame.max(1.0),
            low,
            frame_ms: frame / 10_000.0,
        })
    }
}

/// Follows the frames of one program at a time. Its event session ends when it's dropped.
pub struct Frames {
    session: CONTROLTRACE_HANDLE,
    log: Arc<Mutex<Log>>,
}

/// The properties with room for the session's name behind them, as the API wants it.
#[repr(C)]
struct Properties {
    base: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Properties {
    fn new() -> Self {
        let mut base = EVENT_TRACE_PROPERTIES::default();
        base.Wnode.BufferSize = size_of::<Self>() as u32;
        base.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // Times come from the performance counter.
        base.Wnode.ClientContext = 1;
        base.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        base.FlushTimer = 1;
        base.LoggerNameOffset = offset_of!(Self, name) as u32;
        Self {
            base,
            name: [0; 64],
        }
    }
}

fn stop(session: CONTROLTRACE_HANDLE) {
    let mut properties = Properties::new();
    let _ = unsafe {
        ControlTraceW(
            session,
            SESSION,
            (&raw mut properties).cast(),
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

fn start() -> (CONTROLTRACE_HANDLE, WIN32_ERROR) {
    let mut session = CONTROLTRACE_HANDLE::default();
    let mut properties = Properties::new();
    let status = unsafe { StartTraceW(&mut session, SESSION, (&raw mut properties).cast()) };
    (session, status)
}

impl Frames {
    /// Fails with access denied unless the account may read performance events.
    pub fn start() -> Result<Self> {
        let (mut session, mut status) = start();
        if status == ERROR_ALREADY_EXISTS {
            // Left behind when the app was ended by force.
            stop(CONTROLTRACE_HANDLE::default());
            (session, status) = start();
        }
        status.ok()?;
        let frames = Self {
            session,
            log: Arc::default(),
        };
        for provider in &PROVIDERS {
            enable(session, provider)?;
        }
        frames.listen()?;
        Ok(frames)
    }

    fn listen(&self) -> Result<()> {
        let mut name: Vec<u16> = unsafe { SESSION.as_wide() }.to_vec();
        name.push(0);
        let mut file = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name.as_mut_ptr()),
            Context: Arc::as_ptr(&self.log) as *mut c_void,
            ..Default::default()
        };
        file.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        file.Anonymous2.EventRecordCallback = Some(received);
        let trace = unsafe { OpenTraceW(&mut file) };
        // INVALID_PROCESSTRACE_HANDLE
        if trace.Value == u64::MAX {
            return Err(Error::from_thread());
        }
        let log = self.log.clone();
        std::thread::Builder::new()
            .name("crystoleum-frames".into())
            .spawn(move || {
                // Returns once the session is stopped. `received` writes to the log, so it has
                // to outlive this call.
                let ended = unsafe { ProcessTrace(&[trace], None, None) };
                let _ = unsafe { CloseTrace(trace) };
                drop(log);
                if let Err(e) = ended.ok() {
                    log::warn!("frame events ended: {}", e.message());
                }
            })
            .expect("spawn frames thread");
        Ok(())
    }

    /// Frame rate of `process` over the last second, if it's showing frames.
    pub fn rate(&self, process: u32) -> Option<Rate> {
        let mut log = lock(&self.log);
        if log.process != process {
            *log = Log {
                process,
                ..Default::default()
            };
        }
        let now = unsafe { GetSystemTimePreciseAsFileTime() };
        log.rate((now.dwHighDateTime as i64) << 32 | now.dwLowDateTime as i64)
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        stop(self.session);
    }
}

fn enable(session: CONTROLTRACE_HANDLE, provider: &Provider) -> Result<()> {
    // EVENT_FILTER_EVENT_ID: filter in, a reserved byte, the count, then the events.
    let mut filter = vec![0u16; offset_of!(EVENT_FILTER_EVENT_ID, Events) / 2];
    filter[0] = 1;
    filter[1] = provider.events.len() as u16;
    filter.extend(provider.events);
    let mut descriptor = EVENT_FILTER_DESCRIPTOR {
        Ptr: filter.as_ptr() as u64,
        Size: size_of_val(filter.as_slice()) as u32,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    };
    let parameters = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: &mut descriptor,
        FilterDescCount: 1,
        ..Default::default()
    };
    unsafe {
        EnableTraceEx2(
            session,
            &provider.id,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            // Every level.
            0xff,
            provider.keyword,
            0,
            0,
            Some(&parameters),
        )
    }
    .ok()
}

unsafe extern "system" fn received(event: *mut EVENT_RECORD) {
    let event = unsafe { &*event };
    let log = unsafe { &*(event.UserContext as *const Mutex<Log>) };
    let header = &event.EventHeader;
    let mut log = lock(log);
    if header.ProcessId != log.process {
        return;
    }
    let Some(provider) = PROVIDERS
        .iter()
        .find(|p| p.id == header.ProviderId && p.events.contains(&header.EventDescriptor.Id))
    else {
        return;
    };
    let data: &[u8] = if event.UserData.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(event.UserData.cast(), event.UserDataLength as usize) }
    };
    // DirectX sends the swap chain's address, then the flags of the call.
    let chain = match provider.source {
        Source::Dxgi | Source::D3d9 => data.first_chunk().map_or(0, |a| u64::from_le_bytes(*a)),
        Source::Kernel => 0,
    };
    let flags = data
        .get(8..)
        .and_then(|rest| rest.first_chunk())
        .map_or(0, |f| u32::from_le_bytes(*f));
    if provider.source == Source::Dxgi && flags & DXGI_PRESENT_TEST != 0 {
        return;
    }
    log.add(provider.source, chain, header.TimeStamp);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = SECOND / 1000;

    fn steady(log: &mut Log, source: Source, chain: u64, gap: i64, frames: i64) {
        for i in 0..frames {
            log.add(source, chain, i * gap);
        }
    }

    #[test]
    fn measures_a_steady_rate() {
        let mut log = Log::default();
        steady(&mut log, Source::Dxgi, 1, 10 * MS, 201);
        let rate = log.rate(2 * SECOND).unwrap();
        assert!((rate.fps - 100.0).abs() < 0.01);
        assert!((rate.frame_ms - 10.0).abs() < 0.01);
        assert!((rate.low.unwrap() - 100.0).abs() < 0.01);
    }

    #[test]
    fn one_percent_low_finds_the_stutters() {
        let mut log = Log::default();
        let mut time = 0;
        for i in 0..1001 {
            time += if i % 100 == 50 { 40 * MS } else { 5 * MS };
            log.add(Source::Dxgi, 1, time);
        }
        let low = log.rate(time).unwrap().low.unwrap();
        assert!((low - 25.0).abs() < 0.01, "{low}");
    }

    #[test]
    fn prefers_directx_and_the_busiest_picture() {
        let mut log = Log::default();
        steady(&mut log, Source::Kernel, 0, 2 * MS, 1001);
        steady(&mut log, Source::Dxgi, 1, 100 * MS, 21);
        steady(&mut log, Source::Dxgi, 2, 5 * MS, 401);
        assert!((log.rate(2 * SECOND).unwrap().fps - 200.0).abs() < 0.01);
    }

    #[test]
    fn nothing_once_the_frames_stop() {
        let mut log = Log::default();
        steady(&mut log, Source::Dxgi, 1, 10 * MS, 101);
        assert_eq!(log.rate(10 * SECOND), None);
    }
}
