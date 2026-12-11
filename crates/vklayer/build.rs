use std::path::PathBuf;

use naga::back::spv;
use naga::valid::{Capabilities, ValidationFlags, Validator};

/// Compiles the overlay's shader to SPIR-V, which is what Vulkan takes.
fn main() {
    println!("cargo:rerun-if-changed=src/overlay.wgsl");
    let source = std::fs::read_to_string("src/overlay.wgsl").expect("read the shader");
    let module = naga::front::wgsl::parse_str(&source).expect("parse the shader");
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .expect("validate the shader");

    // The shader is written for Vulkan's own coordinates and binds what it says it binds.
    let mut options = spv::Options {
        flags: spv::WriterFlags::empty(),
        fake_missing_bindings: false,
        ..Default::default()
    };
    for binding in 0..2 {
        options.binding_map.insert(
            naga::ResourceBinding { group: 0, binding },
            spv::BindingInfo {
                descriptor_set: 0,
                binding,
                binding_array_size: None,
                external_texture: false,
            },
        );
    }
    let words = spv::write_vec(&module, &info, &options, None).expect("write the shader");
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("overlay.spv");
    std::fs::write(out, bytes).expect("save the shader");
}
