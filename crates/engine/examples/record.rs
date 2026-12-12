//! cargo run --release --example record -- out.mp4 [seconds] [--letterbox]
//!     [--qp 0-51] [--max mbps] [--cbr mbps] [--app pid]... [--no-mic] [--separate] [--10bit] [--444]
//!     [--height lines] [--fps n]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crystoleum_engine::{
    AudioLayout, AudioSource, CaptureOptions, CaptureTarget, Codec, RateControl,
    record_primary_monitor,
};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(args.first().map_or("record.mp4", String::as_str));
    let seconds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let has = |name: &str| args.iter().any(|a| a == name);
    let stretch = !has("--letterbox");

    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1)?.parse::<u32>().ok()
    };
    let rate = match flag("--cbr") {
        Some(mbps) => RateControl::Cbr {
            bitrate: mbps * 1_000_000,
        },
        None => RateControl::Quality {
            qp: flag("--qp").unwrap_or(22),
            max_bitrate: flag("--max").unwrap_or(50) * 1_000_000,
        },
    };

    let codec = match args
        .windows(2)
        .find(|w| w[0] == "--codec")
        .map(|w| w[1].as_str())
    {
        Some("hevc") => Codec::Hevc,
        Some("av1") => Codec::Av1,
        _ => Codec::H264,
    };

    // --app <pid> may be given several times; without it the whole system is recorded.
    let apps: Vec<AudioSource> = args
        .windows(2)
        .filter(|w| w[0] == "--app")
        .filter_map(|w| w[1].parse().ok().map(AudioSource::App))
        .collect();
    // --program <file name> records one program by name, wherever it gets restarted.
    let programs = args
        .windows(2)
        .filter(|w| w[0] == "--program")
        .map(|w| AudioSource::Program(w[1].clone()));
    let apps: Vec<AudioSource> = apps.into_iter().chain(programs).collect();
    // --except <file name> records every program but the ones named.
    let except: Vec<String> = args
        .windows(2)
        .filter(|w| w[0] == "--except")
        .map(|w| w[1].clone())
        .collect();
    let mut audio = if !except.is_empty() {
        vec![AudioSource::AllExcept(except)]
    } else if apps.is_empty() {
        vec![AudioSource::System]
    } else {
        apps
    };
    // --mic <id> picks a recording device from the `devices` example; the default otherwise.
    let mic = args
        .windows(2)
        .find(|w| w[0] == "--mic")
        .map(|w| w[1].clone());
    if !has("--no-mic") {
        audio.push(AudioSource::Microphone(mic));
    }

    let opts = CaptureOptions {
        target: CaptureTarget::Monitor(0),
        codec,
        fps: flag("--fps").unwrap_or(60),
        height: flag("--height"),
        rate,
        ten_bit: has("--10bit"),
        full_chroma: has("--444"),
        stretch,
        cursor: true,
        audio: audio.into_iter().map(Into::into).collect(),
        audio_layout: if has("--separate") {
            AudioLayout::Separate
        } else {
            AudioLayout::Mixed
        },
        frame: None,
        mic_muted: Default::default(),
        desktop_muted: Default::default(),
        keep_muted: false,
        skip_still: has("--skip"),
        levels: Default::default(),
    };
    let stop = AtomicBool::new(false);

    let wall = Instant::now();
    let cpu_before = cpu_time();
    let stats = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_secs(seconds));
            stop.store(true, Ordering::Relaxed);
        });
        record_primary_monitor(&path, &opts, &stop)
    });
    let cpu = cpu_time() - cpu_before;
    let wall = wall.elapsed();

    match stats {
        Ok(stats) => {
            println!("{stats:#?}");
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            println!(
                "cpu: {:.2}s over {:.2}s wall = {:.2}% of one core, {:.3}% of the whole cpu ({cores} threads)",
                cpu.as_secs_f64(),
                wall.as_secs_f64(),
                100.0 * cpu.as_secs_f64() / wall.as_secs_f64(),
                100.0 * cpu.as_secs_f64() / wall.as_secs_f64() / cores as f64,
            );
            println!("wrote {}", path.display());
        }
        Err(e) => {
            eprintln!("recording failed: {e}");
            std::process::exit(1);
        }
    }
}

fn cpu_time() -> Duration {
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .expect("GetProcessTimes");
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}
