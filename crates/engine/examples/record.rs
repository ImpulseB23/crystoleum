//! cargo run --release --example record -- out.mp4 [seconds] [--letterbox]
//!     [--qp 0-51] [--max mbps] [--cbr mbps]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iterum_engine::{record_primary_monitor, CaptureOptions, RateControl};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(args.first().map_or("record.mp4", String::as_str));
    let seconds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let stretch = !args.iter().any(|a| a == "--letterbox");

    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1)?.parse::<u32>().ok()
    };
    let rate = match flag("--cbr") {
        Some(mbps) => RateControl::Cbr { bitrate: mbps * 1_000_000 },
        None => RateControl::Quality {
            qp: flag("--qp").unwrap_or(22),
            max_bitrate: flag("--max").unwrap_or(50) * 1_000_000,
        },
    };

    let opts = CaptureOptions {
        fps: 60,
        rate,
        stretch,
        cursor: true,
        system_audio: true,
        microphone: true,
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
