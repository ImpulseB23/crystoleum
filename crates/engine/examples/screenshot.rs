//! cargo run --release --example screenshot -- out.png

use crystoleum_engine::{CaptureTarget, screenshot};

fn main() {
    let path = std::env::args().nth(1).expect("usage: screenshot out.png");
    match screenshot(CaptureTarget::Monitor(0), true, path.as_ref()) {
        Ok((width, height)) => println!("wrote {path}, {width}x{height}"),
        Err(e) => {
            eprintln!("screenshot failed: {e}");
            std::process::exit(1);
        }
    }
}
