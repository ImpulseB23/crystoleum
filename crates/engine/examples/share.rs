//! cargo run --release --example share -- in.mp4 out.mp4 <original|high|balanced|small|smallest> [start seconds] [end seconds]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crystoleum_engine::{Compression, ShareOptions, share};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(dst), Some(level)) = (args.first(), args.get(1), args.get(2)) else {
        eprintln!(
            "usage: share in.mp4 out.mp4 <original|high|balanced|small|smallest> [start seconds] [end seconds]"
        );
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
        tracks: if args.iter().any(|a| a == "--tracks") {
            crystoleum_engine::Tracks::All
        } else {
            crystoleum_engine::Tracks::Mixed
        },
        compression,
        codec: match args
            .windows(2)
            .find(|w| w[0] == "--codec")
            .map(|w| w[1].as_str())
        {
            Some("h264") => Some(crystoleum_engine::Codec::H264),
            Some("hevc") => Some(crystoleum_engine::Codec::Hevc),
            Some("av1") => Some(crystoleum_engine::Codec::Av1),
            _ => None,
        },
        keep: args[3.min(args.len())..]
            .as_chunks::<2>()
            .0
            .iter()
            .map_while(|pair| {
                let seconds = |s: &String| s.parse().ok().map(Duration::from_secs_f64);
                seconds(&pair[0]).zip(seconds(&pair[1]))
            })
            .collect(),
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
