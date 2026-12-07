//! cargo run --release --example poster -- in.mp4 out.jpg [seconds from the end]

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(video), Some(jpeg)) = (args.first(), args.get(1)) else {
        eprintln!("usage: poster in.mp4 out.jpg [seconds from the end]");
        std::process::exit(2);
    };
    let from_end = args.get(2).and_then(|s| s.parse().ok()).map(Duration::from_secs_f64);
    match iterum_engine::poster(video.as_ref(), from_end, 640, jpeg.as_ref()) {
        Ok(()) => println!("wrote {jpeg}"),
        Err(e) => {
            eprintln!("poster failed: {e}");
            std::process::exit(1);
        }
    }
}
