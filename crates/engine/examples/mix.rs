//! Splits a clip's sound tracks into one file each and writes a copy with them mixed to one.
//! Usage: mix <clip.mp4> <out dir> <track> [<track> ...]
//! A track is its gain, then `v` to process it as a microphone, then `@from-to,from-to` in seconds
//! for the parts that are heard: `1`, `0.5v`, `1v@0-5,10-15`.
use std::path::PathBuf;
use std::time::Duration;

fn main() -> windows::core::Result<()> {
    let mut args = std::env::args().skip(1);
    let src = PathBuf::from(args.next().expect("clip"));
    let dir = PathBuf::from(args.next().expect("out dir"));
    let tracks: Vec<_> = args
        .map(|track| {
            let (level, parts) = track.split_once('@').unwrap_or((&track, ""));
            let voice = level.ends_with('v');
            let seconds = |s: &str| Duration::from_secs_f64(s.parse().expect("seconds"));
            crystoleum_engine::TrackMix {
                gain: level.trim_end_matches('v').parse().expect("gain"),
                heard: parts
                    .split(',')
                    .filter_map(|part| part.split_once('-'))
                    .map(|(from, to)| (seconds(from), seconds(to)))
                    .collect(),
                voice: crystoleum_engine::Processing {
                    echo: false,
                    suppress: voice,
                    compress: voice,
                },
            }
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
