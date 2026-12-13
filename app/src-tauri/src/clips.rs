//! Commands for the saved clips: listing, thumbnails, sharing, renaming and deleting.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crystoleum_engine::{Codec, Compression, Part, Processing, ShareOptions, Tracks};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{IBindCtx, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, IDropSource};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHFILEOPSTRUCTW, SHFileOperationW,
    SHParseDisplayName,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{App, clipboard, lock, media};

const SHARED_DIR: &str = "Shared";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    name: String,
    path: PathBuf,
    kind: Kind,
    favourite: bool,
    /// Moments bookmarked while it was recorded, in seconds.
    marks: Vec<f64>,
    /// The game it was filed under: the name of its folder.
    game: Option<String>,
    bytes: u64,
    /// Milliseconds since the Unix epoch.
    modified: u64,
    /// Its sound was muted when it was made and can still be recovered until this time, in
    /// seconds since the Unix epoch.
    kept_until: Option<u64>,
    /// What each of its sound tracks holds, if it was recorded with separate tracks.
    tracks: Vec<String>,
    /// It has the mix of them all as well, which is what plays when it's just watched.
    mixed: bool,
    /// Which of `tracks` are microphones.
    mics: Vec<usize>,
    /// Something was done to the microphones in the mix: the room taken out, the voice evened
    /// out, or both.
    processed: bool,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Replay,
    Recording,
    Screenshot,
    /// A compressed copy made with Share.
    Shared,
}

/// Clips are MP4 videos and PNG screenshots.
fn is_media(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("png"))
}

fn clips_in(dir: &Path, game: Option<String>, shared: bool) -> impl Iterator<Item = Clip> + use<> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_media(&entry.path()))
        .filter_map(move |entry| {
            let meta = entry.metadata().ok()?;
            let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            let name = entry.path().file_stem()?.to_string_lossy().into_owned();
            let kind = match () {
                () if shared => Kind::Shared,
                () if entry
                    .path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png")) =>
                {
                    Kind::Screenshot
                }
                () if name.contains("Recording") => Kind::Recording,
                () => Kind::Replay,
            };
            Some(Clip {
                name,
                path: entry.path(),
                kind,
                favourite: false,
                marks: Vec::new(),
                kept_until: None,
                tracks: Vec::new(),
                mixed: false,
                mics: Vec::new(),
                processed: false,
                game: game.clone(),
                bytes: meta.len(),
                modified: modified.as_millis() as u64,
            })
        })
}

#[tauri::command(async)]
pub fn list_clips(state: State<'_, App>) -> Vec<Clip> {
    let (dir, favourites, bookmarks, kept, tracks) = {
        let settings = lock(&state.settings);
        (
            settings.output_dir.clone(),
            settings.favourites.clone(),
            settings.bookmarks.clone(),
            settings.kept_audio.clone(),
            settings.tracks.clone(),
        )
    };
    let mut clips: Vec<Clip> = clips_in(&dir, None, false).collect();
    // Every other folder in there holds the clips of one game.
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let shared = name == SHARED_DIR;
            clips.extend(clips_in(&entry.path(), (!shared).then_some(name), shared));
        }
    }
    for clip in &mut clips {
        clip.favourite = favourites.contains(&clip.path);
        clip.marks = bookmarks.get(&clip.path).cloned().unwrap_or_default();
        clip.kept_until = kept.get(&clip.path).map(|kept| kept.expires);
        if let Some(tracks) = tracks.get(&clip.path) {
            clip.tracks = tracks.names.clone();
            clip.mixed = tracks.mixed;
            clip.mics = tracks.mics.clone();
            clip.processed = tracks.processing().any();
        }
    }
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.modified));
    clips
}

/// Keeps the clips folder under the storage limit by removing the oldest clips that aren't
/// favourites. Returns how many were removed.
pub fn enforce_limit(settings: &crate::settings::Settings) -> usize {
    if settings.storage_limit_gb == 0 {
        return 0;
    }
    let limit = settings.storage_limit_gb as u64 * (1 << 30);
    let dir = &settings.output_dir;
    let mut clips: Vec<Clip> = clips_in(dir, None, false).collect();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            clips.extend(clips_in(&entry.path(), None, false));
        }
    }
    let mut total: u64 = clips.iter().map(|clip| clip.bytes).sum();
    clips.retain(|clip| !settings.favourites.contains(&clip.path));
    clips.sort_by_key(|clip| clip.modified);

    let mut removed = 0;
    for clip in clips {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&clip.path).is_ok() {
            total -= clip.bytes;
            removed += 1;
        }
    }
    removed
}

/// Changes what's remembered about clips (favourites and bookmarks) and saves that.
fn edit_notes(state: &App, edit: impl FnOnce(&mut crate::settings::Settings)) {
    let mut settings = lock(&state.settings);
    edit(&mut settings);
    let _ = settings.save(&state.settings_path);
}

#[tauri::command(async)]
pub fn set_favourite(state: State<'_, App>, path: PathBuf, favourite: bool) -> Result<(), String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    edit_notes(&state, |settings| {
        if favourite {
            settings.favourites.insert(path);
        } else {
            settings.favourites.remove(&path);
        }
    });
    Ok(())
}

/// JPEG bytes of a clip's thumbnail.
#[tauri::command(async)]
pub fn clip_thumbnail(app: AppHandle, path: PathBuf) -> Result<tauri::ipc::Response, String> {
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("thumbnails");
    media::thumbnail(&path, &cache).map(tauri::ipc::Response::new)
}

#[tauri::command(async)]
pub fn clip_seconds(path: PathBuf) -> Result<f64, String> {
    media::duration(&path).map_err(|e| e.message())
}

/// What a shared copy of a clip would be.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInfo {
    width: u32,
    height: u32,
    fps: u32,
    seconds: f64,
    /// Expected size; calm footage comes out smaller.
    bytes: u64,
    /// Nothing is re-encoded.
    copy: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    path: PathBuf,
    bytes: u64,
}

impl Shared {
    pub fn new(path: PathBuf, bytes: u64) -> Self {
        Self { path, bytes }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Original,
    High,
    Balanced,
    Small,
    Smallest,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::High => "high",
            Self::Balanced => "balanced",
            Self::Small => "small",
            Self::Smallest => "smallest",
        }
    }
}

/// Logs a clip edit that went wrong and gives the message to show.
fn failed(what: &str, clip: &Path, e: windows::core::Error) -> String {
    log::warn!(
        "{what} failed on {}: {}",
        clip.file_name().unwrap_or_default().to_string_lossy(),
        e.message()
    );
    e.message()
}

/// The sound a copy that leaves the app gets: everything in one track.
fn one_track(state: &App, clip: &Path) -> Tracks {
    match lock(&state.settings).tracks.get(clip) {
        Some(tracks) if tracks.mixed => Tracks::First,
        _ => Tracks::Mixed,
    }
}

/// How each of a clip's sound tracks goes into a mix of them, in the file's order, from the
/// `levels` chosen for the ones that have names: its level, and for a microphone what the
/// clip's own mix has done to it.
pub fn track_levels(state: &App, clip: &Path, levels: &[f32]) -> Vec<(f32, Processing)> {
    let known = lock(&state.settings).tracks.get(clip).cloned();
    let (mixed, mics, done) = known.map_or((false, Vec::new(), Processing::default()), |tracks| {
        (tracks.mixed, tracks.mics.clone(), tracks.processing())
    });
    let of = |index: usize| {
        if mics.contains(&index) {
            done
        } else {
            Processing::default()
        }
    };
    let named = levels
        .iter()
        .enumerate()
        .map(|(index, level)| (level.clamp(0.0, 2.0), of(index)));
    // The first track of a clip with a mix is all the others at once.
    let mix = mixed.then_some((0.0, Processing::default()));
    mix.into_iter().chain(named).collect()
}

/// What switching a microphone track's processing on in the editor does to it: what the
/// clip's own mix has, or everything for a clip recorded with none.
fn editor_processing(state: &App, clip: &Path) -> Processing {
    let done = lock(&state.settings)
        .tracks
        .get(clip)
        .map_or(Processing::default(), |tracks| tracks.processing());
    if done.any() {
        done
    } else {
        Processing {
            echo: false,
            suppress: true,
            compress: true,
        }
    }
}

/// `codec` is what the copy is encoded with; `None` keeps the clip's own.
pub fn share_options(
    level: Level,
    keep: &[(f64, f64)],
    codec: Option<Codec>,
    tracks: Tracks,
) -> ShareOptions {
    ShareOptions {
        tracks,
        compression: match level {
            Level::Original => Compression::Original,
            Level::High => Compression::High,
            Level::Balanced => Compression::Balanced,
            Level::Small => Compression::Small,
            Level::Smallest => Compression::Smallest,
        },
        codec,
        keep: keep
            .iter()
            .map(|&(start, end)| {
                let start = start.max(0.0);
                (
                    Duration::from_secs_f64(start),
                    Duration::from_secs_f64(end.max(start)),
                )
            })
            .collect(),
    }
}

#[tauri::command(async)]
pub fn share_plan(
    state: State<'_, App>,
    path: PathBuf,
    level: Level,
    keep: Vec<(f64, f64)>,
    codec: crate::settings::Codec,
) -> Result<ShareInfo, String> {
    let tracks = one_track(&state, &path);
    let options = share_options(level, &keep, Some(codec.engine()), tracks);
    let plan = crystoleum_engine::plan_share(&path, &options).map_err(|e| e.message())?;
    Ok(ShareInfo {
        width: plan.width,
        height: plan.height,
        fps: plan.fps,
        seconds: plan.seconds,
        bytes: plan.bytes,
        copy: plan.copy,
    })
}

/// Where a copy of a clip goes: the Shared folder, or the user's Downloads folder under a
/// name that isn't taken there. `kind` says what sets the copy apart from the clip.
pub fn copy_target(
    app: &AppHandle,
    state: &App,
    clip: &Path,
    kind: &str,
    download: bool,
) -> Result<PathBuf, String> {
    let dir = if download {
        app.path().download_dir().map_err(|e| e.to_string())?
    } else {
        lock(&state.settings).output_dir.join(SHARED_DIR)
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = clip.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("{stem} ({kind})");
    let mut target = dir.join(format!("{name}.mp4"));
    let mut copy = 2;
    while download && target.exists() {
        target = dir.join(format!("{name} ({copy}).mp4"));
        copy += 1;
    }
    Ok(target)
}

/// What a compressed copy of a clip should be.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    level: Level,
    /// The parts of the clip to copy, in seconds and in order. All of it when empty.
    keep: Vec<(f64, f64)>,
    codec: crate::settings::Codec,
    /// Into the user's Downloads folder, under a name that isn't taken there, instead of the
    /// Shared folder.
    download: bool,
    /// How loud each of the clip's named sound tracks goes in, 1 as recorded and 0 left out,
    /// when not all of them should.
    levels: Option<Vec<f32>>,
}

/// Writes a compressed copy of the clip.
#[tauri::command(async)]
pub fn export_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    options: Export,
) -> Result<Shared, String> {
    let Export {
        level,
        keep,
        codec,
        download,
        levels,
    } = options;
    let cut = cut_name(&keep);
    let format = match codec {
        crate::settings::Codec::H264 => "",
        crate::settings::Codec::Hevc => ", hevc",
        crate::settings::Codec::Av1 => ", av1",
    };
    let kind = format!("{}{cut}{format}", level.name());
    let target = copy_target(&app, &state, &path, &kind, download)?;

    let tracks = match levels {
        Some(levels) => Tracks::Levels(track_levels(&state, &path, &levels)),
        None => one_track(&state, &path),
    };
    let (_, bytes) = crystoleum_engine::share(
        &path,
        &target,
        &share_options(level, &keep, Some(codec.engine()), tracks),
        progress(&app),
    )
    .map_err(|e| failed("export", &path, e))?;
    Ok(Shared {
        path: target,
        bytes,
    })
}

/// What the name of a copy says about the parts of the clip it holds.
pub fn cut_name(keep: &[(f64, f64)]) -> String {
    match keep {
        [] => String::new(),
        [(start, end)] => format!(", {start:.0}-{end:.0}s"),
        _ => ", cut".into(),
    }
}

/// Reports how far a copy has got, as a fraction, to the window.
pub fn progress(app: &AppHandle) -> impl FnMut(f64) + use<'_> {
    let mut last_percent = -1;
    move |fraction| {
        // One event per percent is plenty for a progress bar.
        let percent = (fraction * 100.0) as i32;
        if percent != last_percent {
            last_percent = percent;
            let _ = app.emit("share-progress", fraction);
        }
    }
}

/// Saves the parts of a clip that are kept, one after another, as a new clip next to it.
/// `keep` holds them in seconds, in order. Returns its path.
#[tauri::command(async)]
pub fn edit_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    keep: Vec<(f64, f64)>,
) -> Result<PathBuf, String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let length = media::duration(&path).map_err(|e| e.message())?;
    let parts: Vec<Part> = keep
        .into_iter()
        .map(|(from, to)| (from.max(0.0), to.min(length)))
        .filter(|(from, to)| to - from > 0.05)
        .map(|(from, to)| Part {
            src: path.clone(),
            range: Some((Duration::from_secs_f64(from), Duration::from_secs_f64(to))),
        })
        .collect();
    let target = match parts.as_slice() {
        [] => return Err("Nothing would be left".into()),
        // One part needs no joining, and what can be copied as it is, is.
        [part] => {
            let target = beside(&path, "trimmed");
            let options = ShareOptions {
                keep: part.range.into_iter().collect(),
                ..share_options(Level::Original, &[], None, Tracks::All)
            };
            crystoleum_engine::share(&path, &target, &options, progress(&app))
                .map_err(|e| failed("trim", &path, e))?;
            target
        }
        _ => {
            let target = beside(&path, "cut");
            crystoleum_engine::join(&parts, false, &target, progress(&app)).map_err(|e| {
                let _ = std::fs::remove_file(&target);
                failed("join", &path, e)
            })?;
            target
        }
    };
    carry_names(&state, &path, &target);
    carry_kept(&state, &parts, false, &target);
    Ok(target)
}

/// Whether clips have the same sound tracks. Otherwise they can only be joined by their first
/// ones, the mix, or a track would change from one program to another halfway through.
fn same_tracks(state: &App, clips: &[PathBuf]) -> bool {
    let settings = lock(&state.settings);
    clips
        .windows(2)
        .all(|pair| settings.tracks.get(&pair[0]) == settings.tracks.get(&pair[1]))
}

/// Gives a clip made from others the names of the first one's sound tracks, which it has too.
fn carry_names(state: &App, source: &Path, target: &Path) {
    let Some(names) = lock(&state.settings).tracks.get(source).cloned() else {
        return;
    };
    edit_notes(state, |settings| {
        settings.tracks.insert(target.to_path_buf(), names);
    });
}

/// Gives a clip made from parts of others the muted sound kept for those parts, cut and joined
/// the same way, so that recovering it later lines up with the picture. A part with nothing
/// kept contributes its own sound. The result expires with the earliest of its sources.
fn carry_kept(state: &App, parts: &[Part], first_track: bool, target: &Path) {
    let kept = lock(&state.settings).kept_audio.clone();
    let sources: Vec<_> = parts
        .iter()
        .filter_map(|part| kept.get(&part.src))
        .collect();
    let (Some(expires), Some(dir)) = (
        sources.iter().map(|kept| kept.expires).min(),
        sources.first().and_then(|kept| kept.file.parent()),
    ) else {
        return;
    };
    let tracks = sources
        .first()
        .and_then(|kept| kept.tracks.clone())
        .filter(|_| !first_track);
    let sound: Vec<Part> = parts
        .iter()
        .map(|part| Part {
            src: kept
                .get(&part.src)
                .map_or_else(|| part.src.clone(), |kept| kept.file.clone()),
            range: part.range,
        })
        .collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let file = dir.join(format!("{stamp}.mp4"));
    if crystoleum_engine::join_audio(&sound, first_track, &file).is_err() {
        let _ = std::fs::remove_file(&file);
        return;
    }
    edit_notes(state, |settings| {
        settings.kept_audio.insert(
            target.to_path_buf(),
            crate::settings::KeptAudio {
                file,
                expires,
                tracks,
            },
        );
    });
}

/// One sound track of a clip, as a file the player can load by itself.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFile {
    name: String,
    path: PathBuf,
    /// For a microphone: the same track processed.
    voiced: Option<PathBuf>,
    /// Its loudest moments from start to end, 0 to 1, for drawing the waveform.
    peaks: Vec<f32>,
}

/// How one sound track goes into a mixed copy.
#[derive(Deserialize)]
pub struct TrackEdit {
    /// 1 is as recorded, 0 leaves the track out.
    gain: f32,
    /// The part that's heard, in seconds.
    start: f64,
    end: f64,
    /// Stretches inside that part that are silenced, in seconds.
    #[serde(default)]
    gaps: Vec<(f64, f64)>,
    /// Process it as a microphone.
    #[serde(default)]
    voice: bool,
}

/// What's left of the stretch from `start` to `end` once `gaps` are taken out of it.
fn without(start: f64, end: f64, gaps: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut gaps: Vec<(f64, f64)> = gaps.to_vec();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = Vec::new();
    let mut from = start;
    for (gap_start, gap_end) in gaps {
        if gap_start > from {
            left.push((from, gap_start.min(end)));
        }
        from = from.max(gap_end);
    }
    left.push((from, end));
    left.retain(|(from, to)| to - from > 0.01);
    left
}

/// What a clip's sound track is called: what it holds when that's known, its number otherwise.
/// `first` is how many tracks come before the named ones, and `count` how many there are.
fn track_name(names: &[String], first: usize, count: usize, nth: usize) -> String {
    match nth
        .checked_sub(first)
        .and_then(|named| names.get(named))
        .filter(|_| first + names.len() == count)
    {
        Some(name) => name.clone(),
        None if count == 1 => "Audio".to_string(),
        None => format!("Track {}", nth + 1 - first.min(nth)),
    }
}

/// What an exported copy of a clip holds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    /// The sound tracks to keep, by what they're called.
    tracks: Vec<String>,
    /// Keep the track with everything mixed together as well.
    mix: bool,
    /// Each sound track in a file of its own next to the picture, since an editor shows file
    /// names and not the names of tracks.
    separate: bool,
    /// Where to, in place of Downloads.
    folder: Option<PathBuf>,
}

/// A name in `dir` nothing has yet, numbered if it must be.
fn free(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let dot = if extension.is_empty() { "" } else { "." };
    let mut path = dir.join(format!("{stem}{dot}{extension}"));
    let mut copy = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({copy}){dot}{extension}"));
        copy += 1;
    }
    path
}

/// Copies clips out for an editor with the sound tracks that were asked for. Nothing is encoded
/// again. Returns the first file written.
#[tauri::command(async)]
pub fn export_clips(
    app: AppHandle,
    state: State<'_, App>,
    paths: Vec<PathBuf>,
    options: Exported,
) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

    let video = |path: &PathBuf| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    };
    if paths.is_empty()
        || !paths
            .iter()
            .all(|path| is_clip(&state, path) && video(path))
    {
        return Err("Not a clip".into());
    }
    let ffmpeg = crate::montage::ffmpeg()?;
    let folder = match options.folder {
        Some(folder) => folder,
        None => app.path().download_dir().map_err(|e| e.to_string())?,
    };
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

    let mut first_written = None;
    for path in &paths {
        let count = crystoleum_engine::audio_tracks(path).map_err(|e| e.message())?;
        let known = lock(&state.settings).tracks.get(path).cloned();
        let (first, names) = match &known {
            Some(tracks) => (tracks.mixed as usize, tracks.names.as_slice()),
            None => (0, [].as_slice()),
        };
        // With nothing after it, the first track is the clip's only sound and not a mix.
        let first = if first < count { first } else { 0 };
        let mut kept: Vec<(usize, String)> = Vec::new();
        if first == 1 && options.mix {
            kept.push((0, "Mix".into()));
        }
        kept.extend(
            (first..count)
                .map(|nth| (nth, track_name(names, first, count, nth)))
                .filter(|(_, name)| options.tracks.contains(name)),
        );

        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut command = std::process::Command::new(&ffmpeg);
        command.args(["-v", "error", "-nostdin", "-i"]).arg(path);
        command.args(["-map", "0:v:0"]);
        let separate = options.separate && !kept.is_empty();
        let (made, picture) = if separate {
            let dir = free(&folder, &stem, "");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let picture = dir.join(format!("{stem}.mp4"));
            command.args(["-c", "copy", "-movflags", "+faststart"]);
            command.arg(&picture);
            let mut taken = std::collections::HashSet::new();
            for (nth, name) in &kept {
                let name: String = name
                    .chars()
                    .map(|c| {
                        if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let mut file = format!("{stem} - {name}.m4a");
                let mut same = 2;
                while !taken.insert(file.to_lowercase()) {
                    file = format!("{stem} - {name} {same}.m4a");
                    same += 1;
                }
                command.args(["-map", &format!("0:a:{nth}"), "-c", "copy"]);
                command.arg(dir.join(file));
            }
            (dir, picture)
        } else {
            let picture = free(&folder, &stem, "mp4");
            for (nth, _) in &kept {
                command.args(["-map", &format!("0:a:{nth}")]);
            }
            command.args(["-c", "copy", "-movflags", "+faststart"]);
            command.arg(&picture);
            (picture.clone(), picture)
        };
        command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
        let output = command.output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            let _ = if made.is_dir() {
                std::fs::remove_dir_all(&made)
            } else {
                std::fs::remove_file(&made)
            };
            log::warn!(
                "export of {} failed: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return Err("Couldn't export the clip".into());
        }
        first_written.get_or_insert(picture);
    }
    first_written.ok_or_else(|| "Nothing to export".into())
}

/// Splits a clip's sound tracks into one file each, so the player can play them side by side
/// at separate levels. The files live in the cache and are replaced when another clip is opened.
#[tauri::command(async)]
pub fn clip_tracks(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
) -> Result<Vec<TrackFile>, String> {
    use std::hash::{Hash, Hasher};
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let count = crystoleum_engine::audio_tracks(&path).map_err(|e| e.message())?;
    let known = lock(&state.settings).tracks.get(&path).cloned();
    let (first, names) = match &known {
        Some(tracks) => (tracks.mixed as usize, tracks.names.as_slice()),
        None => (0, [].as_slice()),
    };
    let mics = known.as_ref().map_or([].as_slice(), |t| t.mics.as_slice());
    let processing = editor_processing(&state, &path);

    // A folder per version of the clip: editing or replacing the file gives it a new one.
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&path, meta.len(), meta.modified().ok()).hash(&mut hasher);
    let root = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("tracks");
    let dir = root.join(format!("{:016x}", hasher.finish()));
    if let Ok(others) = std::fs::read_dir(&root) {
        for other in others.flatten().filter(|other| other.path() != dir) {
            let _ = std::fs::remove_dir_all(other.path());
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _ = app.asset_protocol_scope().allow_directory(&dir, false);

    // The mix isn't a track to edit: it's all the others at once.
    (first.min(count)..count)
        .map(|nth| {
            let file = dir.join(format!("{nth}.m4a"));
            if !file.exists() {
                // Written under another name first, so a half-written file is never loaded.
                let part = dir.join(format!("{nth}.part"));
                crystoleum_engine::copy_audio_track(&path, nth, &part).map_err(|e| e.message())?;
                std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
            }
            let voiced = if mics.contains(&(nth - first)) {
                let voiced = dir.join(format!("{nth}.voice.m4a"));
                if !voiced.exists() {
                    let part = dir.join(format!("{nth}.voice.part"));
                    let alone: Vec<_> = (0..=nth)
                        .map(|track| crystoleum_engine::TrackMix {
                            gain: (track == nth) as u8 as f32,
                            heard: Vec::new(),
                            voice: processing,
                        })
                        .collect();
                    crystoleum_engine::mix_audio(&path, &alone, &[], &part)
                        .map_err(|e| e.message())?;
                    std::fs::rename(&part, &voiced).map_err(|e| e.to_string())?;
                }
                Some(voiced)
            } else {
                None
            };
            let peaks = crystoleum_engine::waveform(&path, nth, 600).map_err(|e| e.message())?;
            Ok(TrackFile {
                name: track_name(names, first, count, nth),
                path: file,
                voiced,
                peaks,
            })
        })
        .collect()
}

/// Saves a copy of a clip with its sound tracks mixed into one, each at its level and cut to
/// its part. Returns its path.
#[tauri::command(async)]
pub fn mix_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    tracks: Vec<TrackEdit>,
) -> Result<PathBuf, String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let seconds = |value: f64| Duration::from_secs_f64(value.clamp(0.0, 86_400.0));
    // The editor doesn't show the mix, so it's left out here.
    let mixed = lock(&state.settings)
        .tracks
        .get(&path)
        .is_some_and(|tracks| tracks.mixed);
    let processing = editor_processing(&state, &path);
    let skipped = mixed.then_some(crystoleum_engine::TrackMix {
        gain: 0.0,
        heard: Vec::new(),
        voice: Processing::default(),
    });
    let edits = tracks.iter().map(|track| {
        let heard: Vec<_> = without(track.start, track.end.max(track.start), &track.gaps)
            .into_iter()
            .map(|(from, to)| (seconds(from), seconds(to)))
            .collect();
        crystoleum_engine::TrackMix {
            // With nothing left of it, the track is out altogether.
            gain: if heard.is_empty() {
                0.0
            } else {
                track.gain.clamp(0.0, 2.0)
            },
            heard,
            voice: if track.voice {
                processing
            } else {
                Processing::default()
            },
        }
    });
    let tracks: Vec<_> = skipped.into_iter().chain(edits).collect();
    let sound = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join(format!("mix-{}.m4a", std::process::id()));
    let target = beside(&path, "mix");
    let mixed = crystoleum_engine::mix_audio(&path, &tracks, &[], &sound)
        .and_then(|()| crystoleum_engine::replace_audio(&path, &sound, &target))
        .map_err(|e| failed("mix", &path, e));
    let _ = std::fs::remove_file(&sound);
    if mixed.is_err() {
        let _ = std::fs::remove_file(&target);
    }
    mixed.map(|()| target)
}

/// A new file name next to `path`: its name with `what` in brackets, numbered if taken.
fn beside(path: &Path, what: &str) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut target = path.with_file_name(format!("{stem} ({what}).mp4"));
    let mut n = 2;
    while target.exists() {
        target = path.with_file_name(format!("{stem} ({what} {n}).mp4"));
        n += 1;
    }
    target
}

/// Joins clips, in the order given, into a new clip next to the first. Returns its path.
#[tauri::command(async)]
pub fn join_clips(
    app: AppHandle,
    state: State<'_, App>,
    paths: Vec<PathBuf>,
) -> Result<PathBuf, String> {
    if paths.len() < 2 || !paths.iter().all(|path| is_clip(&state, path)) {
        return Err("Not clips".into());
    }
    let parts: Vec<Part> = paths
        .iter()
        .map(|path| Part {
            src: path.clone(),
            range: None,
        })
        .collect();
    let same = same_tracks(&state, &paths);
    let target = beside(&paths[0], "joined");
    crystoleum_engine::join(&parts, !same, &target, progress(&app)).map_err(|e| {
        let _ = std::fs::remove_file(&target);
        failed("join", &parts[0].src, e)
    })?;
    if same {
        carry_names(&state, &parts[0].src, &target);
    }
    carry_kept(&state, &parts, !same, &target);
    Ok(target)
}

#[tauri::command]
pub fn open_clip(app: AppHandle, path: PathBuf) -> Result<(), String> {
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_folder(app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    let dir = lock(&state.settings).output_dir.clone();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_clip(app: AppHandle, path: PathBuf) -> Result<(), String> {
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| e.to_string())
}

/// True for files this app wrote: a video or screenshot in the output folder or one of the folders in it.
/// Keeps the delete and rename commands from being pointed at anything else.
fn is_clip(state: &State<'_, App>, path: &Path) -> bool {
    let dir = lock(&state.settings).output_dir.clone();
    let parent = path.parent();
    is_media(path)
        && (parent == Some(dir.as_path()) || parent.and_then(Path::parent) == Some(dir.as_path()))
}

fn recycle(path: &Path) -> Result<(), String> {
    // The path list is double-null-terminated.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    match unsafe { SHFileOperationW(&mut operation) } {
        0 => Ok(()),
        code => Err(format!(
            "Couldn't move it to the Recycle Bin (error {code})"
        )),
    }
}

/// Moves a clip to the Recycle Bin.
#[tauri::command(async)]
pub fn delete_clip(state: State<'_, App>, path: PathBuf) -> Result<(), String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    recycle(&path)?;
    edit_notes(&state, |settings| {
        settings.favourites.remove(&path);
        settings.bookmarks.remove(&path);
        settings.tracks.remove(&path);
        if let Some(kept) = settings.kept_audio.remove(&path) {
            let _ = std::fs::remove_file(kept.file);
        }
    });
    Ok(())
}

/// Puts `clip` in the place of `earlier`, which it holds all of: the earlier file goes to the
/// Recycle Bin, and being a favourite carries over.
pub fn supersede(state: &App, earlier: &Path, clip: &Path) {
    // It may have been renamed, moved or deleted since, and then it's left alone.
    if !earlier.is_file() || recycle(earlier).is_err() {
        return;
    }
    edit_notes(state, |settings| {
        if settings.favourites.remove(earlier) {
            settings.favourites.insert(clip.to_path_buf());
        }
        settings.bookmarks.remove(earlier);
        settings.tracks.remove(earlier);
        if let Some(kept) = settings.kept_audio.remove(earlier) {
            let _ = std::fs::remove_file(kept.file);
        }
    });
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Deletes muted sound that has passed its time or whose clip is gone.
pub fn expire_kept(state: &App) {
    let now = now();
    let mut settings = lock(&state.settings);
    let before = settings.kept_audio.len();
    settings.kept_audio.retain(|clip, kept| {
        let keep = kept.expires > now && clip.is_file();
        if !keep {
            let _ = std::fs::remove_file(&kept.file);
        }
        keep
    });
    if settings.kept_audio.len() != before {
        let _ = settings.save(&state.settings_path);
    }
}

/// Puts back the sound a clip would have had if desktop audio hadn't been muted. The clip
/// keeps its name; the silent original goes to the Recycle Bin.
#[tauri::command(async)]
pub fn recover_audio(state: State<'_, App>, path: PathBuf) -> Result<(), String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let kept = lock(&state.settings)
        .kept_audio
        .get(&path)
        .cloned()
        .ok_or("Its audio is no longer kept")?;
    let part = path.with_extension("mp4.part");
    if let Err(e) = crystoleum_engine::replace_audio(&path, &kept.file, &part) {
        let _ = std::fs::remove_file(&part);
        return Err(e.message());
    }
    if let Err(message) = recycle(&path) {
        let _ = std::fs::remove_file(&part);
        return Err(message);
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    edit_notes(&state, |settings| {
        settings.kept_audio.remove(&path);
        if let Some(tracks) = kept.tracks {
            settings.tracks.insert(path, tracks);
        }
    });
    let _ = std::fs::remove_file(kept.file);
    Ok(())
}

/// Replaces a clip with a smaller version of itself, under the same name. The original goes to
/// the Recycle Bin. Returns the new size.
#[tauri::command(async)]
pub fn compress_clip(
    app: AppHandle,
    state: State<'_, App>,
    path: PathBuf,
    level: Level,
    codec: crate::settings::Codec,
) -> Result<u64, String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let options = share_options(level, &[], Some(codec.engine()), Tracks::All);
    let before = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let plan = crystoleum_engine::plan_share(&path, &options).map_err(|e| e.message())?;
    if plan.copy || plan.bytes >= before {
        return Err("Already this small".into());
    }
    // Not an .mp4 until it's whole, so a half-written file never shows up as a clip.
    let part = path.with_extension("mp4.part");
    let written = crystoleum_engine::share(&path, &part, &options, progress(&app))
        .map_err(|e| failed("compress", &path, e));
    let bytes = match written {
        Ok((_, bytes)) if bytes < before => bytes,
        Ok(_) => {
            let _ = std::fs::remove_file(&part);
            return Err("Already this small".into());
        }
        Err(message) => {
            let _ = std::fs::remove_file(&part);
            return Err(message);
        }
    };
    if let Err(message) = recycle(&path) {
        let _ = std::fs::remove_file(&part);
        return Err(message);
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Puts clips on the clipboard as files, ready to paste into a chat or a folder.
#[tauri::command(async)]
pub fn copy_clips(state: State<'_, App>, paths: Vec<PathBuf>) -> Result<(), String> {
    if paths.is_empty() || !paths.iter().all(|path| is_clip(&state, path)) {
        return Err("Not a clip".into());
    }
    clipboard::copy_files(&paths).map_err(|e| e.message())
}

/// Starts dragging clips out of the window as files, to be dropped into another program.
/// Returns once they've been dropped or the drag was given up.
#[tauri::command(async)]
pub fn drag_clips(
    window: tauri::WebviewWindow,
    state: State<'_, App>,
    paths: Vec<PathBuf>,
) -> Result<(), String> {
    if paths.is_empty() || !paths.iter().all(|path| is_clip(&state, path)) {
        return Err("Not a clip".into());
    }
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    // Windows runs the drag on the thread that owns the window.
    let (done, dropped) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let _ = done.send(drag(hwnd, &paths));
        })
        .map_err(|e| e.to_string())?;
    dropped
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.message())
}

/// The shell's names for a set of files, freed when dropped.
struct Ids(Vec<*const ITEMIDLIST>);

impl Drop for Ids {
    fn drop(&mut self) {
        for id in &self.0 {
            unsafe { ILFree(Some(*id)) };
        }
    }
}

/// The files as the shell hands them to another program, wherever each one lives.
fn as_files(paths: &[PathBuf]) -> windows::core::Result<IDataObject> {
    unsafe {
        let mut ids = Ids(Vec::with_capacity(paths.len()));
        for path in paths {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(
                &HSTRING::from(path.as_os_str()),
                None::<&IBindCtx>,
                &mut id,
                0,
                None,
            )?;
            ids.0.push(id);
        }
        SHCreateShellItemArrayFromIDLists(&ids.0)?
            .BindToHandler(None::<&IBindCtx>, &BHID_DataObject)
    }
}

/// Hands the files to the shell's own drag and drop, which also draws the picture that follows
/// the pointer.
fn drag(hwnd: isize, paths: &[PathBuf]) -> windows::core::Result<()> {
    let data = as_files(paths)?;
    unsafe {
        SHDoDragDrop(
            Some(HWND(hwnd as _)),
            &data,
            None::<&IDropSource>,
            DROPEFFECT_COPY,
        )?;
    }
    Ok(())
}

/// Renames a clip, keeping it in its folder. Returns the new path.
#[tauri::command(async)]
pub fn rename_clip(state: State<'_, App>, path: PathBuf, name: String) -> Result<PathBuf, String> {
    if !is_clip(&state, &path) {
        return Err("Not a clip".into());
    }
    let name = name.trim().trim_end_matches('.');
    let invalid = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    if name.is_empty() || name.chars().any(invalid) {
        return Err(r#"A name can't be empty or contain < > : " / \ | ? *"#.into());
    }
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let target = path.with_file_name(format!("{name}.{extension}"));
    if target == path {
        return Ok(path);
    }
    if target.exists() {
        return Err("A clip with that name already exists".into());
    }
    std::fs::rename(&path, &target).map_err(|e| e.to_string())?;
    edit_notes(&state, |settings| {
        if settings.favourites.remove(&path) {
            settings.favourites.insert(target.clone());
        }
        if let Some(marks) = settings.bookmarks.remove(&path) {
            settings.bookmarks.insert(target.clone(), marks);
        }
        if let Some(kept) = settings.kept_audio.remove(&path) {
            settings.kept_audio.insert(target.clone(), kept);
        }
        if let Some(tracks) = settings.tracks.remove(&path) {
            settings.tracks.insert(target.clone(), tracks);
        }
    });
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::{as_files, without};

    #[test]
    fn a_drag_carries_every_file() {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Ole::{
            CF_HDROP, OleInitialize, OleUninitialize, ReleaseStgMedium,
        };
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

        // In two folders, the way clips of different games are.
        let root = std::env::temp_dir().join(format!("crystoleum-drag-{}", std::process::id()));
        let paths: Vec<_> = [("a", "one.mp4"), ("a", "two.mp4"), ("b", "three.mp4")]
            .iter()
            .map(|(folder, name)| root.join(folder).join(name))
            .collect();
        for path in &paths {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let carried = unsafe {
            OleInitialize(None).unwrap();
            let data = as_files(&paths).unwrap();
            let mut held = data
                .GetData(&FORMATETC {
                    cfFormat: CF_HDROP.0,
                    ptd: std::ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                })
                .unwrap();
            let count = DragQueryFileW(HDROP(held.u.hGlobal.0), u32::MAX, None);
            ReleaseStgMedium(&mut held);
            drop(data);
            OleUninitialize();
            count
        };
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(carried, 3);
    }

    #[test]
    fn gaps_are_taken_out_of_a_stretch() {
        assert_eq!(without(0.0, 10.0, &[]), [(0.0, 10.0)]);
        assert_eq!(
            without(0.0, 10.0, &[(6.0, 8.0), (2.0, 3.0)]),
            [(0.0, 2.0), (3.0, 6.0), (8.0, 10.0)]
        );
        // Overlapping, and reaching past both ends.
        assert_eq!(
            without(1.0, 9.0, &[(0.0, 2.0), (4.0, 6.0), (5.0, 7.0), (8.5, 12.0)]),
            [(2.0, 4.0), (7.0, 8.5)]
        );
        assert!(without(2.0, 5.0, &[(0.0, 9.0)]).is_empty());
    }
}
