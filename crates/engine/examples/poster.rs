//! cargo run --release --example poster -- in.mp4 out.jpg
//!
//! Picks the best-looking of ten frames spread across the video.

use crystoleum_engine::Candidate;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(video), Some(jpeg)) = (args.first(), args.get(1)) else {
        eprintln!("usage: poster in.mp4 out.jpg");
        std::process::exit(2);
    };
    let candidates: Vec<Candidate> = (0..10)
        .map(|i| Candidate {
            position: 0.05 + 0.1 * i as f64,
            weight: 1.0,
        })
        .collect();
    match crystoleum_engine::poster(video.as_ref(), &candidates, 640, jpeg.as_ref()) {
        Ok(()) => println!("wrote {jpeg}"),
        Err(e) => {
            eprintln!("poster failed: {e}");
            std::process::exit(1);
        }
    }
}
