//! Drawing inside games that put their picture on screen past the Windows desktop, where the
//! overlay's own windows can't be seen.
//!
//! For Vulkan games that's done by a layer the Vulkan loader puts into the game. It has to be
//! registered with Windows, which makes the loader offer it to every Vulkan program, so it's
//! only registered while the setting is on.

use std::path::PathBuf;

use tauri::{AppHandle, Manager};
use windows_registry::CURRENT_USER;

/// Where Vulkan looks for layers that are on without a program asking for them.
const LAYERS: &str = r"SOFTWARE\Khronos\Vulkan\ImplicitLayers";
const LIBRARY: &str = "crystoleum_vklayer.dll";

/// The layer's description, which is what gets registered.
fn manifest(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("vulkan").join("crystoleum_overlay.json"))
}

/// Registers the layer for Vulkan games started from now on, or takes it out again.
pub fn set(app: &AppHandle, on: bool) -> Result<(), String> {
    let manifest = manifest(app)?;
    let name = manifest.to_string_lossy();
    let layers = CURRENT_USER.create(LAYERS).map_err(|e| e.message())?;
    if !on {
        // It may never have been registered.
        let _ = layers.remove_value(&*name);
        return Ok(());
    }
    let library = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(LIBRARY);
    if !library.exists() {
        return Err(format!("{LIBRARY} is missing"));
    }
    if let Some(dir) = manifest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&manifest, crystoleum_vklayer::manifest(&library)).map_err(|e| e.to_string())?;
    layers.set_u32(&*name, 0).map_err(|e| e.message())
}
