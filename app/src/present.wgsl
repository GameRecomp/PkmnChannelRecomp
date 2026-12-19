// SPDX-License-Identifier: MIT
// The console's picture on the window. In memory two pixels are four bytes, Y U Y V: here one texel.

struct Place {
    // The half size of the picture in the window, of 1.
    half: vec2<f32>,
    // The picture's size in pixels.
    size: vec2<f32>,
}

@group(0) @binding(0) var<uniform> place: Place;
@group(0) @binding(1) var picture: texture_2d<f32>;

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

// A pixel in red, green and blue (BT.601, 16 to 235).
fn pixel(p: vec2<i32>) -> vec3<f32> {
    let q = clamp(p, vec2<i32>(0), vec2<i32>(place.size) - 1);
    let t = textureLoad(picture, vec2<i32>(q.x / 2, q.y), 0);
    let y = 1.164 * (select(t.x, t.z, (q.x & 1) == 1) - 0.0627);
    let u = t.y - 0.502;
    let v = t.w - 0.502;
    return vec3<f32>(y + 1.596 * v, y - 0.392 * u - 0.813 * v, y + 2.017 * u);
}

@fragment
fn colour(in: Corner) -> @location(0) vec4<f32> {
    let at = in.uv * place.size - 0.5;
    let p = vec2<i32>(floor(at));
    let f = fract(at);
    let top = mix(pixel(p), pixel(p + vec2<i32>(1, 0)), f.x);
    let low = mix(pixel(p + vec2<i32>(0, 1)), pixel(p + vec2<i32>(1, 1)), f.x);
    return vec4<f32>(clamp(mix(top, low, f.y), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
