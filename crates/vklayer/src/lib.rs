//! Crystoleum's overlay for games that put their picture on screen past the Windows desktop,
//! where a window on top can't be seen. It's a Vulkan layer: the official way for a program to
//! take part in how a Vulkan game draws, and what Steam's and OBS's overlays are.
//!
//! The app registers the layer with Windows and hands it pictures through [`surface`]. The layer
//! draws them onto the game's frames. It reads nothing from the game.

mod draw;
mod layer;
pub mod surface;

use std::path::Path;

/// The name the layer is registered under.
pub const NAME: &str = "VK_LAYER_CRYSTOLEUM_overlay";
/// Setting this in a game's environment keeps the layer out of it.
pub const DISABLE: &str = "DISABLE_CRYSTOLEUM_OVERLAY";

/// The description of the layer the Vulkan loader reads, for the library at `library`.
pub fn manifest(library: &Path) -> String {
    let library = library.to_string_lossy().replace('\\', "\\\\");
    format!(
        r#"{{
  "file_format_version": "1.2.1",
  "layer": {{
    "name": "{NAME}",
    "type": "GLOBAL",
    "library_path": "{library}",
    "library_arch": "64",
    "api_version": "1.3.281",
    "implementation_version": "1",
    "description": "Crystoleum overlay",
    "functions": {{
      "vkNegotiateLoaderLayerInterfaceVersion": "vkNegotiateLoaderLayerInterfaceVersion"
    }},
    "disable_environment": {{
      "{DISABLE}": "1"
    }}
  }}
}}
"#
    )
}
