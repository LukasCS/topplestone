// Stretches a picture that was drawn into the upper left part of the target over the whole
// target. Catmull-Rom weights in 5 reads: sharper than the plain linear filter.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> drawn: vec4<f32>; // xy = drawn pixels, zw = 1 / full size

fn at(p: vec2<f32>) -> vec3<f32> {
    // Never read past the edge of the drawn part.
    let q = clamp(p, vec2(0.5), drawn.xy - 0.5) * drawn.zw;
    return min(textureSampleLevel(picture, smooth_sampler, q, 0.0).rgb, vec3(60.0));
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * drawn.xy;
    let c = floor(p - 0.5) + 0.5;
    let k = p - c;
    let w0 = k * (-0.5 + k * (1.0 - 0.5 * k));
    let w1 = 1.0 + k * k * (-2.5 + 1.5 * k);
    let w2 = k * (0.5 + k * (2.0 - 1.5 * k));
    let w3 = k * k * (-0.5 + 0.5 * k);
    let w12 = w1 + w2;
    let mid = c + w2 / w12;
    var col = at(mid) * w12.x * w12.y;
    col += at(vec2(c.x - 1.0, mid.y)) * w0.x * w12.y;
    col += at(vec2(c.x + 2.0, mid.y)) * w3.x * w12.y;
    col += at(vec2(mid.x, c.y - 1.0)) * w12.x * w0.y;
    col += at(vec2(mid.x, c.y + 2.0)) * w12.x * w3.y;
    let sum = w12.x * w12.y + (w0.x + w3.x) * w12.y + w12.x * (w0.y + w3.y);
    return vec4(max(col / sum, vec3(0.0)), 1.0);
}
