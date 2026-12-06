//! cargo run --release --example share -- in.mp4 out.mp4 <megabytes> [last seconds]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iterum_engine::{ShareOptions, share};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(dst), Some(megabytes)) = (args.first(), args.get(1), args.get(2)) else {
        eprintln!("usage: share in.mp4 out.mp4 <megabytes> [last seconds]");
        std::process::exit(2);
    };
    let megabytes: f64 = megabytes.parse().expect("megabytes is a number");
    let opts = ShareOptions {
        max_bytes: (megabytes * 1e6) as u64,
        last: args.get(3).and_then(|s| s.parse().ok()).map(Duration::from_secs),
    };

    let started = Instant::now();
    match share(&PathBuf::from(src), &PathBuf::from(dst), &opts, |_| {}) {
        Ok((plan, bytes)) => println!(
            "{plan:?}\nwrote {:.2} MB in {:.1}s",
            bytes as f64 / 1e6,
            started.elapsed().as_secs_f64()
        ),
        Err(e) => {
            eprintln!("share failed: {e}");
            std::process::exit(1);
        }
    }
}
