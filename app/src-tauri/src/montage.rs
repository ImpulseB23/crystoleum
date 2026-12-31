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
use tauri::{AppHandle, Manager, State};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

use crate::clips::{self, Level, Shared};
use crate::{App, lock};

/// What blended footage comes out at.
const FPS: u32 = 60;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Montage {
    /// As for a compressed copy.
    keep: Vec<(f64, f64)>,
    download: bool,
    /// Compressed further, to about half the size, with nothing to see of it.
    smaller: bool,
    /// As for a compressed copy.
    levels: Option<Vec<f32>>,
}

pub(crate) fn ffmpeg() -> Result<PathBuf, String> {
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

/// How colourful the `parts` of `clip` are, each given as where it starts and how long it is:
/// the middle value of their frames' average saturation, on the 8-bit scale.
fn saturation(ffmpeg: &Path, clip: &Path, parts: &[(f64, f64)]) -> Result<f32, String> {
    let mut frames: Vec<f32> = Vec::new();
    let mut errors = String::new();
    for (start, seconds) in parts {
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
        frames.extend(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| {
                    line.strip_prefix("lavfi.signalstats.SATAVG=")?
                        .parse::<f32>()
                        .ok()
                }),
        );
        errors.push_str(String::from_utf8_lossy(&output.stderr).trim());
    }
    if frames.is_empty() {
        log::warn!("no colour read from {}: {errors}", clip.display());
        return Err("Couldn't make the copy".into());
    }
    frames.sort_by(f32::total_cmp);
    Ok(frames[frames.len() / 2])
}

/// The picture's part of the filter graph, for footage that comes in at `input`, recorded at
/// `fps`, taking `boost` of the look's colours.
fn picture(input: &str, fps: u32, boost: f32) -> String {
    // Each frame is made of the recorded ones around it, the nearest counting most and the
    // outermost shared with the frames before and after. That smooths motion the way a longer
    // exposure does, and evens out what a game draws unevenly: on a recording of a game at
    // 120 fps it left 12 sudden jumps in ten seconds where blending the two frames that fall
    // into each one left 31. It needs the frames evenly apart, and recordings vary a little.
    let blend = (fps as f32 / FPS as f32).round() as u32;
    let rate = if blend >= 2 {
        let rising = (1..=blend).map(|weight| weight.to_string());
        let falling = (1..blend).rev().map(|weight| weight.to_string());
        let weights: Vec<String> = rising.chain(falling).collect();
        format!(
            "fps={},tmix=frames={}:weights='{}',fps={FPS}",
            FPS * blend,
            weights.len(),
            weights.join(" ")
        )
    } else {
        format!("fps={fps}")
    };
    // Nothing is sharpened: on blended frames it brings out every edge twice, as grain.
    format!(
        "{input}{rate},vibrance=intensity={:.3},eq=contrast={:.3}:saturation={:.3},\
         format=yuv420p[v]",
        0.3 * boost,
        1.0 + 0.05 * boost,
        1.0 + 0.04 * boost,
    )
}

/// Where a copy's sound comes from.
enum Sound<'a> {
    /// The clip's own tracks: its mix if it has one, or all of them together.
    Clip {
        mixed: bool,
    },
    /// A file with the sound for exactly the part being copied.
    Mixed(&'a Path),
    Silent,
}

/// The filter graph for a clip's own sound, read as `parts` inputs to play one after another,
/// or nothing for a clip without any.
fn sound(parts: usize, tracks: usize, mixed: bool) -> Option<String> {
    let inputs = match tracks {
        0 => return None,
        _ if mixed => 1,
        all => all,
    };
    let mix = |part: usize, out: &str| {
        let sources: String = (0..inputs)
            .map(|track| format!("[{part}:a:{track}]"))
            .collect();
        format!("{sources}amix=inputs={inputs}:normalize=0{out}")
    };
    if parts == 1 {
        return Some(mix(0, "[a]"));
    }
    let mixes: Vec<String> = (0..parts)
        .map(|part| mix(part, &format!("[a{part}]")))
        .collect();
    let mixed: String = (0..parts).map(|part| format!("[a{part}]")).collect();
    Some(format!(
        "{};{mixed}concat=n={parts}:v=0:a=1[a]",
        mixes.join(";")
    ))
}

/// Writes the copy of the `keep` parts of `clip`, or of all of it, to `target`, reporting how
/// far it has got as a fraction.
fn render(
    ffmpeg: &Path,
    clip: &Path,
    target: &Path,
    keep: &[(f64, f64)],
    smaller: bool,
    sound: Sound,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let source = clips::share_options(Level::Original, keep, None, Tracks::First);
    let plan = crystoleum_engine::plan_share(clip, &source).map_err(|e| e.message())?;
    // Where each part starts and how long it is.
    let parts: Vec<(f64, f64)> = match source.keep.as_slice() {
        [] => vec![(plan.start, plan.seconds)],
        keep => keep
            .iter()
            .map(|&(start, end)| (start.as_secs_f64(), (end - start).as_secs_f64()))
            .filter(|(_, seconds)| *seconds > 0.0)
            .collect(),
    };
    let boost = boost(saturation(ffmpeg, clip, &parts)?);
    // Each part is its own input, read from where it starts.
    let mut graph = match parts.len() {
        1 => picture("[0:v:0]", plan.fps, boost),
        count => {
            let inputs: String = (0..count).map(|part| format!("[{part}:v:0]")).collect();
            format!(
                "{inputs}concat=n={count}:v=1:a=0[joined];{}",
                picture("[joined]", plan.fps, boost)
            )
        }
    };
    let own = match sound {
        Sound::Clip { mixed } => {
            let tracks = crystoleum_engine::audio_tracks(clip).map_err(|e| e.message())?;
            self::sound(parts.len(), tracks, mixed)
        }
        _ => None,
    };
    if let Some(own) = &own {
        graph = format!("{graph};{own}");
    }

    let mut command = Command::new(ffmpeg);
    command.args(["-v", "error", "-nostdin", "-y"]);
    command.args(["-progress", "pipe:1", "-nostats"]);
    for (start, seconds) in &parts {
        command.args(["-ss", &start.to_string(), "-t", &seconds.to_string()]);
        command.arg("-i").arg(clip);
    }
    if let Sound::Mixed(file) = sound {
        command.arg("-i").arg(file);
    }
    command.args(["-filter_complex", &graph, "-map", "[v]"]);
    let mix = format!("{}:a:0", parts.len());
    match (sound, own) {
        (Sound::Mixed(_), _) => command.args(["-map", &mix, "-c:a", "copy"]),
        (_, Some(_)) => command.args(["-map", "[a]", "-c:a", "aac", "-b:a", "192k"]),
        _ => command.arg("-an"),
    };
    // Measured on dense game footage against the copy at 17: at 22 the picture scores 97.5
    // out of 100 on VMAF, above where a difference shows, at half the size.
    let crf = if smaller { "22" } else { "17" };
    command.args(["-c:v", "libx264", "-preset", "slow", "-crf", crf]);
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
        keep,
        download,
        smaller,
        levels,
    } = options;
    let ffmpeg = ffmpeg()?;
    let cut = clips::cut_name(&keep);
    let target = clips::copy_target(&app, &state, &path, &format!("montage{cut}"), download)?;
    let progress = clips::progress(&app);
    let Some(levels) = levels else {
        let mixed = lock(&state.settings)
            .tracks
            .get(&path)
            .is_some_and(|tracks| tracks.mixed);
        render(
            &ffmpeg,
            &path,
            &target,
            &keep,
            smaller,
            Sound::Clip { mixed },
            progress,
        )?;
        return finished(target);
    };

    // Tracks picked one by one are mixed the way a compressed copy mixes them.
    let tracks: Vec<_> = clips::track_levels(&state, &path, &levels)
        .into_iter()
        .map(|(gain, voice)| crystoleum_engine::TrackMix {
            gain,
            heard: Vec::new(),
            voice,
        })
        .collect();
    if tracks.iter().all(|track| track.gain <= 0.0) {
        render(
            &ffmpeg,
            &path,
            &target,
            &keep,
            smaller,
            Sound::Silent,
            progress,
        )?;
        return finished(target);
    }
    let mix = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join(format!("montage-{}.m4a", std::process::id()));
    let windows = clips::share_options(Level::Original, &keep, None, Tracks::First).keep;
    let made = crystoleum_engine::mix_audio(&path, &tracks, &windows, &mix)
        .map_err(|e| e.message())
        .and_then(|()| {
            render(
                &ffmpeg,
                &path,
                &target,
                &keep,
                smaller,
                Sound::Mixed(&mix),
                progress,
            )
        });
    let _ = std::fs::remove_file(&mix);
    made?;
    finished(target)
}

fn finished(target: PathBuf) -> Result<Shared, String> {
    let bytes = std::fs::metadata(&target).map_err(|e| e.to_string())?.len();
    Ok(Shared::new(target, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_frame_rates_are_blended_into_60() {
        assert!(
            picture("[0:v:0]", 120, 1.0)
                .starts_with("[0:v:0]fps=120,tmix=frames=3:weights='1 2 1',fps=60,vib")
        );
        assert!(
            picture("[0:v:0]", 240, 1.0)
                .contains("fps=240,tmix=frames=7:weights='1 2 3 4 3 2 1',fps=60,")
        );
        assert!(picture("[0:v:0]", 119, 1.0).contains("tmix=frames=3"));
        assert!(!picture("[0:v:0]", 120, 1.0).contains("unsharp"));
    }

    #[test]
    fn colourful_footage_takes_less_of_the_look() {
        assert_eq!(boost(5.0), 1.0);
        assert_eq!(boost(32.0), 0.0);
        assert!((boost(21.0) - 0.5).abs() < 1e-6);
        assert!(
            picture("[0:v:0]", 120, 1.0).contains("vibrance=intensity=0.300,eq=contrast=1.050")
        );
        assert!(
            picture("[0:v:0]", 120, 0.0).contains("vibrance=intensity=0.000,eq=contrast=1.000")
        );
    }

    #[test]
    fn footage_at_60_fps_keeps_its_rate() {
        assert!(picture("[0:v:0]", 60, 1.0).starts_with("[0:v:0]fps=60,vibrance"));
    }

    #[test]
    fn the_mix_is_used_as_it_is() {
        assert_eq!(
            sound(1, 4, true).as_deref(),
            Some("[0:a:0]amix=inputs=1:normalize=0[a]")
        );
    }

    #[test]
    fn tracks_without_a_mix_are_all_mixed() {
        assert_eq!(
            sound(1, 2, false).as_deref(),
            Some("[0:a:0][0:a:1]amix=inputs=2:normalize=0[a]")
        );
        assert_eq!(sound(1, 0, false), None);
    }

    #[test]
    fn parts_are_mixed_one_by_one_and_then_joined() {
        assert_eq!(
            sound(2, 2, false).as_deref(),
            Some(
                "[0:a:0][0:a:1]amix=inputs=2:normalize=0[a0];\
                 [1:a:0][1:a:1]amix=inputs=2:normalize=0[a1];\
                 [a0][a1]concat=n=2:v=0:a=1[a]"
            )
        );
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
            &[(2.0, 5.0), (7.0, 10.0)],
            std::env::var("MONTAGE_SMALLER").is_ok(),
            Sound::Clip { mixed: false },
            |fraction| reported.push(fraction),
        )
        .unwrap();
        assert!(reported.last().is_some_and(|last| *last > 0.9));
        assert!(std::fs::metadata(&target).unwrap().len() > 100_000);
        println!("{}", target.display());
    }
}
