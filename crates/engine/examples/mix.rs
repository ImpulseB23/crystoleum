//! Splits a clip's sound tracks into one file each and writes a copy with them mixed to one.
//! Usage: mix <clip.mp4> <out dir> <gain> [<gain> ...]
use std::path::PathBuf;

fn main() -> windows::core::Result<()> {
    let mut args = std::env::args().skip(1);
    let src = PathBuf::from(args.next().expect("clip"));
    let dir = PathBuf::from(args.next().expect("out dir"));
    let tracks: Vec<_> = args
        .map(|gain| crystoleum_engine::TrackMix {
            gain: gain.parse().expect("gain"),
            range: None,
        })
        .collect();
    let count = crystoleum_engine::audio_tracks(&src)?;
    println!("tracks: {count}");
    for nth in 0..count {
        crystoleum_engine::copy_audio_track(&src, nth, &dir.join(format!("track-{nth}.m4a")))?;
    }
    let mixed = dir.join("mixed.m4a");
    crystoleum_engine::mix_audio(&src, &tracks, None, &mixed)?;
    crystoleum_engine::replace_audio(&src, &mixed, &dir.join("mixed.mp4"))?;
    println!("wrote {}", dir.join("mixed.mp4").display());
    Ok(())
}
