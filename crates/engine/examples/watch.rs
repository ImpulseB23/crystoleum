//! cargo run --release -p crystoleum-engine --example watch -- [monitor] [seconds]
//!
//! Captures a monitor and says once a second how many frames arrived, and when Windows ends
//! the capture. For checking what a change of displays does to it.

use std::time::{Duration, Instant};

use crystoleum_engine::{CaptureTarget, watch_capture};

fn main() -> windows::core::Result<()> {
    let mut args = std::env::args().skip(1);
    let monitor = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(60);
    let started = Instant::now();
    watch_capture(
        CaptureTarget::Monitor(monitor),
        Duration::from_secs(seconds),
        |frames, ended| {
            let at = started.elapsed().as_secs();
            match ended {
                Some(e) => println!("second {at}: ENDED ({})", e.message()),
                None => println!("second {at}: {frames} frames"),
            }
        },
    )
}
