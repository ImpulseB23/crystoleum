//! cargo run --release --example share -- in.mp4 out.mp4 <original|high|balanced|small|smallest> [last seconds]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iterum_engine::{Compression, ShareOptions, share};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(dst), Some(level)) = (args.first(), args.get(1), args.get(2)) else {
        eprintln!("usage: share in.mp4 out.mp4 <original|high|balanced|small|smallest> [last seconds]");
        std::process::exit(2);
    };
    let compression = match level.as_str() {
        "original" => Compression::Original,
        "high" => Compression::High,
        "balanced" => Compression::Balanced,
        "small" => Compression::Small,
        "smallest" => Compression::Smallest,
        other => {
            eprintln!("unknown level {other}");
            std::process::exit(2);
        }
    };
    let opts = ShareOptions {
        compression,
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
