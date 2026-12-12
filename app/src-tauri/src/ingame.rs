//! Drawing inside games that put their picture on screen past the Windows desktop, where the
//! overlay's own windows can't be seen.
//!
//! For Vulkan games that's done by a layer the Vulkan loader puts into the game. It has to be
//! registered with Windows, which makes the loader offer it to every Vulkan program, so it's
//! only registered while the setting is on.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Manager};
use windows_registry::CURRENT_USER;

/// Where Vulkan looks for layers that are on without a program asking for them.
const LAYERS: &str = r"SOFTWARE\Khronos\Vulkan\ImplicitLayers";
/// The layer as it ships with the app.
const BUNDLED: &str = "vulkan/crystoleum_vklayer.dll";
/// What the copies that games load are called, before the part that tells them apart.
const COPY: &str = "crystoleum_vklayer-";

/// Puts the `bundled` layer into `dir` for games to load and returns where it is.
///
/// The loader keeps it open in every running Vulkan program, where an update of the app
/// couldn't replace it. So games load a copy named after its contents, and the app's own file
/// stays free.
fn place(bundled: &Path, dir: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(bundled).map_err(|e| format!("{}: {e}", bundled.display()))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = format!("{COPY}{digest}.dll");
    let library = dir.join(&name);
    if !library.exists() {
        // Under another name until it's whole, so a copy cut short is never loaded.
        let partial = dir.join(format!("{name}.part"));
        std::fs::write(&partial, &bytes)
            .and_then(|()| std::fs::rename(&partial, &library))
            .map_err(|e| e.to_string())?;
    }
    // Copies of other versions go once no game has them open.
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let other = entry.file_name();
        if other.to_string_lossy().starts_with(COPY) && other != *name {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(library)
}

/// Registers the layer for Vulkan games started from now on, or takes it out again.
pub fn set(app: &AppHandle, on: bool) -> Result<(), String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("vulkan");
    // The layer's description, which is what gets registered.
    let manifest = dir.join("crystoleum_overlay.json");
    let name = manifest.to_string_lossy();
    let layers = CURRENT_USER.create(LAYERS).map_err(|e| e.message())?;
    if !on {
        // It may never have been registered.
        let _ = layers.remove_value(&*name);
        return Ok(());
    }
    let bundled = app
        .path()
        .resolve(BUNDLED, BaseDirectory::Resource)
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let library = place(&bundled, &dir)?;
    std::fs::write(&manifest, crystoleum_vklayer::manifest(&library)).map_err(|e| e.to_string())?;
    layers.set_u32(&*name, 0).map_err(|e| e.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_get_a_copy_named_after_its_contents() {
        let dir = std::env::temp_dir().join(format!("crystoleum-layer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bundled = dir.join("bundled.dll");

        std::fs::write(&bundled, b"one").unwrap();
        let first = place(&bundled, &dir).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(place(&bundled, &dir).unwrap(), first);

        std::fs::write(&bundled, b"two").unwrap();
        let second = place(&bundled, &dir).unwrap();
        assert_ne!(second, first);
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        assert!(!first.exists());
        assert!(bundled.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
