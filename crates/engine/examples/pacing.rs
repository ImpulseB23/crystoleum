//! cargo run --release -p crystoleum-engine --example pacing -- [monitor] [microseconds...]
//!
//! Captures a monitor for two seconds per interval given and prints how far apart Windows
//! delivered its pictures, for seeing how a minimum update interval lands on a screen's
//! refresh rate. Something has to be moving on the screen.

use std::collections::BTreeMap;
use std::time::Duration;

use crystoleum_engine::{CaptureTarget, delivery_times};

fn main() -> windows::core::Result<()> {
    let mut args = std::env::args().skip(1);
    let monitor = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    for micros in args.filter_map(|s| s.parse::<u64>().ok()) {
        let times = delivery_times(
            CaptureTarget::Monitor(monitor),
            Duration::from_micros(micros),
            Duration::from_secs(2),
        )?;
        // In tenths of a millisecond.
        let mut gaps = BTreeMap::<i64, usize>::new();
        for pair in times.windows(2) {
            *gaps.entry((pair[1] - pair[0] + 500) / 1000).or_default() += 1;
        }
        let mut gaps: Vec<_> = gaps.into_iter().collect();
        gaps.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
        let common: Vec<String> = gaps
            .iter()
            .take(5)
            .map(|(gap, count)| format!("{:.1} ms x{count}", *gap as f64 / 10.0))
            .collect();
        println!(
            "{micros} us: {} pictures, gaps {}",
            times.len(),
            common.join(", ")
        );
    }
    Ok(())
}
