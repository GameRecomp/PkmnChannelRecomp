// SPDX-License-Identifier: MIT
// What every shader of the TEV's has (gfx/src/tev.rs writes the rest).

struct Uniforms {
  colours: array<vec4<i32>, 4>,
  constants: array<vec4<i32>, 4>,
  // For each stage: from its coordinate to a part of its texture; how much sharper or softer it is read.
  scales: array<vec4<f32>, 16>,
  // What alpha is compared with, twice; what is added to a texture's depth.
  references: vec4<i32>,
  // For each coordinate: the size that is set for it, in texels.
  sizes: array<vec4<f32>, 8>,
  // For each texture that moves coordinates: from its coordinate to a part of it.
  movers: array<vec4<f32>, 4>,
  // Three matrices for that, two lines each; behind the first one how far the result goes down.
  matrices: array<vec4<i32>, 6>,
  // Its colour; then what depth is subtracted from, and how far it goes down before.
  fog_colour: vec4<i32>,
  fog_depth: vec4<i32>,
  // What is divided by that, and where the fog begins.
  fog_numbers: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

@group(1) @binding(0) var texture0: texture_2d<f32>;
@group(1) @binding(1) var texture1: texture_2d<f32>;
@group(1) @binding(2) var texture2: texture_2d<f32>;
@group(1) @binding(3) var texture3: texture_2d<f32>;
@group(1) @binding(4) var texture4: texture_2d<f32>;
@group(1) @binding(5) var texture5: texture_2d<f32>;
@group(1) @binding(6) var texture6: texture_2d<f32>;
@group(1) @binding(7) var texture7: texture_2d<f32>;
@group(1) @binding(8) var sampler0: sampler;
@group(1) @binding(9) var sampler1: sampler;
@group(1) @binding(10) var sampler2: sampler;
@group(1) @binding(11) var sampler3: sampler;
@group(1) @binding(12) var sampler4: sampler;
@group(1) @binding(13) var sampler5: sampler;
@group(1) @binding(14) var sampler6: sampler;
@group(1) @binding(15) var sampler7: sampler;

struct Vertex {
  @builtin(position) position: vec4<f32>,
  @location(0) colour0: vec4<f32>,
  @location(1) colour1: vec4<f32>,
  @location(2) coordinate0: vec3<f32>,
  @location(3) coordinate1: vec3<f32>,
  @location(4) coordinate2: vec3<f32>,
  @location(5) coordinate3: vec3<f32>,
  @location(6) coordinate4: vec3<f32>,
  @location(7) coordinate5: vec3<f32>,
  @location(8) coordinate6: vec3<f32>,
  @location(9) coordinate7: vec3<f32>,
}

@vertex
fn vertex(
  @location(0) position: vec4<f32>,
  @location(1) colour0: vec4<f32>,
  @location(2) colour1: vec4<f32>,
  @location(3) coordinate0: vec3<f32>,
  @location(4) coordinate1: vec3<f32>,
  @location(5) coordinate2: vec3<f32>,
  @location(6) coordinate3: vec3<f32>,
  @location(7) coordinate4: vec3<f32>,
  @location(8) coordinate5: vec3<f32>,
  @location(9) coordinate6: vec3<f32>,
  @location(10) coordinate7: vec3<f32>,
) -> Vertex {
  return Vertex(
    position, colour0, colour1, coordinate0, coordinate1, coordinate2, coordinate3, coordinate4, coordinate5,
    coordinate6, coordinate7
  );
}

// 0 to 1 as 0 to 255.
fn whole(v: vec4<f32>) -> vec4<i32> {
  return vec4<i32>(round(clamp(v, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
}

// From a to b by c, where 255 is all of it; 256 times as large.
fn mixed(a: i32, b: i32, c: i32) -> i32 {
  let part = c + (c >> 7u);
  return a * (256 - part) + b * part;
}

fn mixed3(a: vec3<i32>, b: vec3<i32>, c: vec3<i32>) -> vec3<i32> {
  let part = c + (c >> vec3<u32>(7u));
  return a * (256 - part) + b * part;
}

fn shifted(v: vec2<i32>, down: i32) -> vec2<i32> {
  if down >= 0 {
    return v >> vec2<u32>(u32(min(down, 31)));
  }
  return v << vec2<u32>(u32(min(-down, 31)));
}

// A colour in the fog at this depth (24 bits).
fn fog(colour: vec3<i32>, depth: i32, how: u32, flat_depth: bool) -> vec3<i32> {
  var far: f32;
  if flat_depth {
    far = u.fog_numbers.x * f32(depth) / 16777216.0;
  } else {
    let below = u.fog_depth.x - (depth >> u32(u.fog_depth.y));
    far = u.fog_numbers.x * 16777216.0 / f32(select(below, 1, below == 0));
  }
  let x = clamp(far - u.fog_numbers.y, 0.0, 1.0);
  var thick = x;
  switch how {
    case 4u: { thick = 1.0 - exp2(-8.0 * x); }
    case 5u: { thick = 1.0 - exp2(-8.0 * x * x); }
    case 6u: { thick = exp2(-8.0 * (1.0 - x)); }
    case 7u: { thick = exp2(-8.0 * (1.0 - x) * (1.0 - x)); }
    default: {}
  }
  let part = i32(round(thick * 256.0));
  return (colour * (256 - part) + u.fog_colour.rgb * part) >> vec3<u32>(8u);
}

// For clearing: the colour alone.
@fragment
fn plain(in: Vertex) -> @location(0) vec4<f32> {
  return in.colour0;
}
