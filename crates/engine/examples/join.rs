//! join out.mp4 (in.mp4 start end)...   joins stretches of videos; times in seconds.

use std::time::Duration;

use crystoleum_engine::Part;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out, rest)) = args.split_first() else {
        eprintln!("usage: join out.mp4 (in.mp4 start end)...");
        std::process::exit(2);
    };
    let parts: Vec<Part> = rest
        .as_chunks::<3>()
        .0
        .iter()
        .map(|part| Part {
            src: part[0].clone().into(),
            range: Some((
                Duration::from_secs_f64(part[1].parse().expect("start in seconds")),
                Duration::from_secs_f64(part[2].parse().expect("end in seconds")),
            )),
        })
        .collect();
    match crystoleum_engine::join(&parts, false, out.as_ref(), |_| {}) {
        Ok(bytes) => println!("wrote {out} ({bytes} bytes)"),
        Err(e) => {
            eprintln!("join failed: {e}");
            std::process::exit(1);
        }
    }
}
