// Draws a picture over the whole viewport, which is set to where the picture belongs.

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
}

// One triangle that covers the viewport; the parts outside it are clipped away.
@vertex
fn vs(@builtin(vertex_index) index: u32) -> Corner {
    let at = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var corner: Corner;
    corner.position = vec4<f32>(at * 2.0 - 1.0, 0.0, 1.0);
    corner.at = at;
    return corner;
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var blur: sampler;

@fragment
fn fs(corner: Corner) -> @location(0) vec4<f32> {
    return textureSample(picture, blur, corner.at);
}
