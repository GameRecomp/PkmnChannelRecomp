// SPDX-License-Identifier: MIT
// A part of the picture as a texture, or as what the screen shows.

struct Copy {
  // The part's corner and size, of 1.
  part: vec4<f32>,
  // What becomes of the colours (gfx/src/render.rs, `Copied`).
  how: vec4<u32>,
  // How much is taken of the line before, the line itself and the one after it, and how far they are apart.
  lines: vec4<f32>,
}

@group(0) @binding(0) var<uniform> copy: Copy;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var depths: texture_2d<f32>;

struct Corner {
  @builtin(position) at: vec4<f32>,
  @location(0) uv: vec2<f32>,
}

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Corner {
  let p = vec2<f32>(f32(i & 1u), f32(i >> 1u));
  var out: Corner;
  out.at = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
  out.uv = copy.part.xy + p * copy.part.zw;
  return out;
}

@fragment
fn colour(in: Corner) -> @location(0) vec4<f32> {
  // The console's filter against flickering. (The lines are those of the part only.)
  let first = copy.part.y + copy.lines.w * 0.5;
  let last = copy.part.y + copy.part.w - copy.lines.w * 0.5;
  let before = vec2<f32>(in.uv.x, max(in.uv.y - copy.lines.w, min(first, in.uv.y)));
  let after = vec2<f32>(in.uv.x, min(in.uv.y + copy.lines.w, max(last, in.uv.y)));
  let c = textureSample(picture, smooth_sampler, before) * copy.lines.x
    + textureSample(picture, smooth_sampler, in.uv) * copy.lines.y
    + textureSample(picture, smooth_sampler, after) * copy.lines.z;
  let grey = 0.0627 + dot(c.rgb, vec3<f32>(0.257, 0.504, 0.098));
  switch copy.how.x {
    case 1u: { return vec4<f32>(c.rgb, 1.0); }
    case 2u: { return vec4<f32>(grey); }
    case 3u: { return vec4<f32>(vec3<f32>(grey), c.a); }
    case 4u: { return vec4<f32>(c.r); }
    case 5u: { return vec4<f32>(vec3<f32>(c.r), c.a); }
    case 6u: { return vec4<f32>(c.a); }
    case 7u: { return vec4<f32>(c.g); }
    case 8u: { return vec4<f32>(c.b); }
    case 9u: { return vec4<f32>(vec3<f32>(c.r), c.g); }
    case 10u: { return vec4<f32>(vec3<f32>(c.g), c.b); }
    default: { return c; }
  }
}

// Depth as bytes, the highest one red.
@fragment
fn depth(in: Corner) -> @location(0) vec4<f32> {
  let size = vec2<f32>(textureDimensions(depths));
  return depth_as_bytes(textureLoad(depths, vec2<i32>(in.uv * size), 0).r);
}

fn depth_as_bytes(depth: f32) -> vec4<f32> {
  let z = u32(round(depth * 16777215.0));
  let b = vec3<f32>(f32(z >> 16u), f32((z >> 8u) & 255u), f32(z & 255u)) / 255.0;
  switch copy.how.x {
    case 1u: { return vec4<f32>(b.x); }
    case 2u: { return vec4<f32>(b.y); }
    case 3u: { return vec4<f32>(b.z); }
    case 4u: { return vec4<f32>(b.yyy, b.x); }
    case 5u: { return vec4<f32>(b.zzz, b.y); }
    default: { return vec4<f32>(b, 1.0); }
  }
}
