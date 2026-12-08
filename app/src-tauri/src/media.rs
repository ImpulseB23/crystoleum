//! Thumbnails and durations for saved clips. A video's thumbnail is a frame picked here: near
//! the end of a replay, where the moment worth saving is, and the middle of a recording.
//! Screenshots and lengths come from the Windows shell.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use crystoleum_engine::Candidate;

use windows::Win32::Foundation::{GENERIC_WRITE, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapEncoderNoCache, WICBitmapIgnoreAlpha, WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
    SIIGBF_THUMBNAILONLY,
};
use windows::core::{HSTRING, Result};

const THUMB_WIDTH: i32 = 640;
const THUMB_HEIGHT: i32 = 360;

/// Worker threads never initialize COM themselves; they join this process-wide apartment.
fn ensure_com() -> Result<()> {
    static MTA: OnceLock<Result<()>> = OnceLock::new();
    MTA.get_or_init(|| unsafe { CoIncrementMTAUsage().map(|_| ()) })
        .clone()
}

/// Length of a video file in seconds.
pub fn duration(path: &Path) -> Result<f64> {
    ensure_com()?;
    unsafe {
        let item: IShellItem2 =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        // The shell reports duration in 100 ns units.
        Ok(item.GetUInt64(&PKEY_Media_Duration)? as f64 / 10_000_000.0)
    }
}

/// JPEG thumbnail for a video file. Generated once, then read from `cache_dir`.
pub fn thumbnail(path: &Path, cache_dir: &Path) -> std::result::Result<Vec<u8>, String> {
    let cached = cache_path(path, cache_dir).map_err(|e| e.to_string())?;
    if let Ok(bytes) = std::fs::read(&cached) {
        return Ok(bytes);
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let video = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
    let recording = path
        .file_stem()
        .is_some_and(|stem| stem.to_string_lossy().contains("Recording"));
    let candidates = thumbnail_candidates(recording);
    let picked =
        video && crystoleum_engine::poster(path, &candidates, THUMB_WIDTH as u32, &cached).is_ok();
    // Screenshots, and any video that couldn't be read, get the picture Explorer shows.
    if !picked {
        render(path, &cached).map_err(|e| e.message())?;
    }
    std::fs::read(&cached).map_err(|e| e.to_string())
}

/// The moments of a clip considered for its thumbnail: ten spread across it, the best-looking
/// of which is used. In a replay the moment worth saving is somewhere before the end, so a
/// later frame wins over an earlier one that looks about as good.
fn thumbnail_candidates(recording: bool) -> Vec<Candidate> {
    (0..10)
        .map(|i| {
            let position = 0.05 + 0.1 * i as f64;
            Candidate {
                position,
                weight: if recording {
                    1.0
                } else {
                    1.0 + 0.3 * position as f32
                },
            }
        })
        .collect()
}

/// The cache key includes the modification time, so a replaced file gets a new thumbnail.
fn cache_path(path: &Path, cache_dir: &Path) -> std::io::Result<PathBuf> {
    let modified = std::fs::metadata(path)?
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    Ok(cache_dir.join(format!("{stem}-{modified}-5.jpg")))
}

fn render(video: &Path, jpeg: &Path) -> Result<()> {
    ensure_com()?;
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(video.as_os_str()), None)?;
        let size = SIZE {
            cx: THUMB_WIDTH,
            cy: THUMB_HEIGHT,
        };
        let bitmap = item.GetImage(size, SIIGBF_THUMBNAILONLY)?;

        let written = (|| {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let source =
                wic.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;

            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(jpeg.as_os_str()), GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.expect("CreateNewFrame succeeded without a frame");
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            frame.WriteSource(&source, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()
        })();
        let _ = DeleteObject(bitmap.into());
        if written.is_err() {
            // Don't leave a half-written file to be served from the cache.
            let _ = std::fs::remove_file(jpeg);
        }
        written
    }
}

/// Saves the icon Windows shows for `file` (a program or an icon file) as a PNG, keeping its
/// transparency.
pub fn icon(file: &Path, png: &Path) -> Result<()> {
    const SIZE_PX: i32 = 64;
    ensure_com()?;
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None)?;
        let bitmap = item.GetImage(
            SIZE {
                cx: SIZE_PX,
                cy: SIZE_PX,
            },
            SIIGBF_ICONONLY,
        )?;
        let written = (|| {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let source = wic.CreateBitmapFromHBITMAP(
                bitmap,
                HPALETTE::default(),
                WICBitmapUsePremultipliedAlpha,
            )?;
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;

            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(png.as_os_str()), GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.expect("CreateNewFrame succeeded without a frame");
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            frame.WriteSource(&source, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()
        })();
        let _ = DeleteObject(bitmap.into());
        if written.is_err() {
            let _ = std::fs::remove_file(png);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_thumbnails_lean_towards_the_end() {
        let replay = thumbnail_candidates(false);
        assert_eq!(replay.len(), 10);
        assert!(replay.windows(2).all(|w| w[1].weight > w[0].weight));
        assert!(replay.iter().all(|c| (0.0..=1.0).contains(&c.position)));
        assert!(thumbnail_candidates(true).iter().all(|c| c.weight == 1.0));
    }
}
