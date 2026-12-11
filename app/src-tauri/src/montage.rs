//! The montage look: a copy of a clip with more vivid colours, high frame rates blended into
//! a smoother 60 fps, and a slow encode that keeps the picture at a fraction of the size.
//!
//! FFmpeg does the work. It ships next to the app as its own program.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crystoleum_engine::Tracks;
use serde::Deserialize;
use tauri::{AppHandle, State};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

use crate::clips::{self, Level, Shared};
use crate::{App, lock};

/// What blended footage comes out at.
const FPS: u32 = 60;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Montage {
    range: Option<(f64, f64)>,
    download: bool,
    /// As for a compressed copy.
    levels: Option<Vec<f32>>,
}

fn ffmpeg() -> Result<PathBuf, String> {
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("ffmpeg.exe");
    if path.exists() {
        Ok(path)
    } else {
        Err("ffmpeg.exe is missing".into())
    }
}

/// Average saturation, on the 8-bit scale, up to which footage takes the whole of the look.
/// A shooter with flat, pale colours measures around 5 to 10.
const MUTED: f32 = 12.0;
/// Average saturation from which footage is left as it is. A game drawn in strong colours
/// measures a little over 30, and pushed further its reds turn into one flat glow.
const VIVID: f32 = 30.0;

/// How much of the look footage takes, from none to all of it, going by how colourful it
/// already is.
fn boost(saturation: f32) -> f32 {
    ((VIVID - saturation) / (VIVID - MUTED)).clamp(0.0, 1.0)
}

/// How colourful the part of `clip` from `start` on for `seconds` is: the middle value of its
/// frames' average saturation, on the 8-bit scale.
fn saturation(ffmpeg: &Path, clip: &Path, start: f64, seconds: f64) -> Result<f32, String> {
    let mut command = Command::new(ffmpeg);
    // Keyframes are a second apart, which is plenty to judge colour by, and quick to decode.
    command.args(["-v", "error", "-nostdin", "-skip_frame", "nokey"]);
    command.args(["-ss", &start.to_string(), "-t", &seconds.to_string()]);
    command.arg("-i").arg(clip);
    command.args([
        "-vf",
        "scale=320:-2,format=yuv420p,signalstats,\
         metadata=print:key=lavfi.signalstats.SATAVG:file=-",
    ]);
    command.args(["-an", "-f", "null", "-"]);
    command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    let output = command.output().map_err(|e| e.to_string())?;
    let mut frames: Vec<f32> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("lavfi.signalstats.SATAVG=")?.parse().ok())
        .collect();
    if frames.is_empty() {
        log::warn!(
            "no colour read from {}: {}",
            clip.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return Err("Couldn't make the copy".into());
    }
    frames.sort_by(f32::total_cmp);
    Ok(frames[frames.len() / 2])
}

/// The picture's part of the filter graph, for footage recorded at `fps`, taking `boost` of
/// the look's colours.
fn picture(fps: u32, boost: f32) -> String {
    // Each frame is made of all the recorded ones that fall into it, which smooths motion the
    // way a longer exposure does. That needs them evenly apart, and recordings vary a little.
    let blend = (fps as f32 / FPS as f32).round() as u32;
    let rate = if blend >= 2 {
        format!("fps={},tmix=frames={blend},fps={FPS}", FPS * blend)
    } else {
        format!("fps={fps}")
    };
    // Nothing is sharpened: on blended frames it brings out every edge twice, as grain.
    format!(
        "[0:v:0]{rate},vibrance=intensity={:.3},eq=contrast={:.3}:saturation={:.3},\
         format=yuv420p[v]",
        0.3 * boost,
        1.0 + 0.05 * boost,
        1.0 + 0.04 * boost,
    )
}

/// The sound's part of the filter graph, or nothing for a silent copy. `levels` are for the
/// tracks after the mix, when there is one.
fn sound(tracks: usize, mixed: bool, levels: Option<&[f32]>) -> Option<String> {
    let first = mixed as usize;
    let inputs: Vec<(usize, f32)> = match levels {
        Some(levels) => (first..tracks)
            .zip(levels)
            .map(|(track, level)| (track, level.clamp(0.0, 2.0)))
            .filter(|(_, level)| *level > 0.0)
            .collect(),
        None if mixed || tracks == 1 => vec![(0, 1.0)],
        None => (0..tracks).map(|track| (track, 1.0)).collect(),
    };
    if inputs.is_empty() {
        return None;
    }
    let mut graph = String::new();
    for (track, level) in &inputs {
        graph += &format!("[0:a:{track}]volume={level:.3}[a{track}];");
    }
    for (track, _) in &inputs {
        graph += &format!("[a{track}]");
    }
    Some(graph + &format!("amix=inputs={}:normalize=0[a]", inputs.len()))
}

/// Writes the copy of `clip` to `target`, reporting how far it has got as a fraction.
fn render(
    ffmpeg: &Path,
    clip: &Path,
    target: &Path,
    range: Option<(f64, f64)>,
    sound: impl FnOnce(usize) -> Option<String>,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let source = clips::share_options(Level::Original, range, None, Tracks::First);
    let plan = crystoleum_engine::plan_share(clip, &source).map_err(|e| e.message())?;
    let tracks = crystoleum_engine::audio_tracks(clip).map_err(|e| e.message())?;
    let sound = sound(tracks).filter(|_| tracks > 0);
    let boost = boost(saturation(ffmpeg, clip, plan.start, plan.seconds)?);
    let mut graph = picture(plan.fps, boost);
    if let Some(sound) = &sound {
        graph = format!("{graph};{sound}");
    }

    let mut command = Command::new(ffmpeg);
    command.args(["-v", "error", "-nostdin", "-y"]);
    command.args(["-progress", "pipe:1", "-nostats"]);
    command.args(["-ss", &plan.start.to_string()]);
    command.args(["-t", &plan.seconds.to_string()]);
    command.arg("-i").arg(clip);
    command.args(["-filter_complex", &graph, "-map", "[v]"]);
    match sound {
        Some(_) => command.args(["-map", "[a]", "-c:a", "aac", "-b:a", "192k"]),
        None => command.arg("-an"),
    };
    command.args(["-c:v", "libx264", "-preset", "slow", "-crf", "17"]);
    command.args(["-colorspace", "bt709", "-color_primaries", "bt709"]);
    command.args(["-color_trc", "bt709", "-color_range", "tv"]);
    // The index at the front lets players start before the whole file has arrived.
    command.args(["-movflags", "+faststart"]).arg(target);
    // A slow encode takes every core it's given, so a game in front goes first.
    command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let mut errors = child.stderr.take().expect("stderr is piped");
    // Read on the side: a full pipe nobody reads would stop FFmpeg.
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = errors.read_to_string(&mut text);
        text
    });
    for line in BufReader::new(child.stdout.take().expect("stdout is piped")).lines() {
        let Ok(line) = line else { break };
        let micros = line.strip_prefix("out_time_us=");
        if let Some(Ok(micros)) = micros.map(str::parse::<f64>) {
            progress((micros / 1e6 / plan.seconds).clamp(0.0, 1.0));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        let _ = std::fs::remove_file(target);
        log::warn!("montage of {} failed: {}", clip.display(), errors.trim());
        return Err("Couldn't make the copy".into());
    }
    Ok(())
}

/// Writes a copy of the clip with the montage look.
#[tauri::command(async)]
pub fn montage_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    options: Montage,
) -> Result<Shared, String> {
    let Montage {
        range,
        download,
        levels,
    } = options;
    let ffmpeg = ffmpeg()?;
    let mixed = lock(&state.settings)
        .tracks
        .get(&path)
        .is_some_and(|tracks| tracks.mixed);
    let cut = range.map_or(String::new(), |(start, end)| {
        format!(", {start:.0}-{end:.0}s")
    });
    let target = clips::copy_target(&app, &state, &path, &format!("montage{cut}"), download)?;
    let sound = |tracks| sound(tracks, mixed, levels.as_deref());
    render(&ffmpeg, &path, &target, range, sound, clips::progress(&app))?;
    let bytes = std::fs::metadata(&target).map_err(|e| e.to_string())?.len();
    Ok(Shared::new(target, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_frame_rates_are_blended_into_60() {
        assert!(picture(120, 1.0).starts_with("[0:v:0]fps=120,tmix=frames=2,fps=60,vibrance"));
        assert!(picture(240, 1.0).starts_with("[0:v:0]fps=240,tmix=frames=4,fps=60,vibrance"));
        assert!(picture(119, 1.0).contains("tmix=frames=2"));
        assert!(!picture(120, 1.0).contains("unsharp"));
    }

    #[test]
    fn colourful_footage_takes_less_of_the_look() {
        assert_eq!(boost(5.0), 1.0);
        assert_eq!(boost(32.0), 0.0);
        assert!((boost(21.0) - 0.5).abs() < 1e-6);
        assert!(picture(120, 1.0).contains("vibrance=intensity=0.300,eq=contrast=1.050"));
        assert!(picture(120, 0.0).contains("vibrance=intensity=0.000,eq=contrast=1.000"));
    }

    #[test]
    fn footage_at_60_fps_keeps_its_rate() {
        assert!(picture(60, 1.0).starts_with("[0:v:0]fps=60,vibrance"));
    }

    #[test]
    fn the_mix_is_used_as_it_is() {
        assert_eq!(
            sound(4, true, None).as_deref(),
            Some("[0:a:0]volume=1.000[a0];[a0]amix=inputs=1:normalize=0[a]")
        );
    }

    #[test]
    fn muted_tracks_are_left_out_of_a_new_mix() {
        let graph = sound(4, true, Some(&[1.0, 0.0, 0.5])).unwrap();
        assert_eq!(
            graph,
            "[0:a:1]volume=1.000[a1];[0:a:3]volume=0.500[a3];[a1][a3]amix=inputs=2:normalize=0[a]"
        );
        assert_eq!(sound(3, true, Some(&[0.0, 0.0])), None);
    }

    /// Needs a recording, and FFmpeg fetched by `npm run ffmpeg`:
    /// `MONTAGE_CLIP=<file> cargo test -p crystoleum montage -- --ignored`
    #[test]
    #[ignore]
    fn renders_a_clip() {
        let clip = PathBuf::from(std::env::var("MONTAGE_CLIP").unwrap());
        let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join(concat!("ffmpeg-", env!("TAURI_ENV_TARGET_TRIPLE"), ".exe"));
        let target = std::env::temp_dir().join("crystoleum-montage-test.mp4");
        let mut reported = Vec::new();
        render(
            &ffmpeg,
            &clip,
            &target,
            Some((2.0, 8.0)),
            |tracks| sound(tracks, false, None),
            |fraction| reported.push(fraction),
        )
        .unwrap();
        assert!(reported.last().is_some_and(|last| *last > 0.9));
        assert!(std::fs::metadata(&target).unwrap().len() > 100_000);
        println!("{}", target.display());
    }

    #[test]
    fn tracks_without_a_mix_are_all_mixed() {
        assert!(
            sound(2, false, None)
                .unwrap()
                .ends_with("[a0][a1]amix=inputs=2:normalize=0[a]")
        );
    }
}
