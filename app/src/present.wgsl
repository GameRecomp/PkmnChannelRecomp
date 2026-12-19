// SPDX-License-Identifier: MIT
// The console's picture on the window.

struct Place {
    // The half size of the picture in the window, of 1.
    half: vec2<f32>,
    unused: vec2<f32>,
}

@group(0) @binding(0) var<uniform> place: Place;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;

struct Corner {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Corner {
    let p = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    var out: Corner;
    out.at = vec4<f32>((p * 2.0 - 1.0) * place.half * vec2<f32>(1.0, -1.0), 0.0, 1.0);
    out.uv = p;
    return out;
}

@fragment
fn colour(in: Corner) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(picture, smooth_sampler, in.uv).rgb, 1.0);
}
