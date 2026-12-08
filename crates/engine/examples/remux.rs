//! remux video.mp4 audio.mp4 out.mp4   the video with the other file's sound.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [video, audio, out] = args.as_slice() else {
        eprintln!("usage: remux video.mp4 audio.mp4 out.mp4");
        std::process::exit(2);
    };
    if let Err(e) = crystoleum_engine::replace_audio(video.as_ref(), audio.as_ref(), out.as_ref()) {
        eprintln!("remux failed: {e}");
        std::process::exit(1);
    }
}
