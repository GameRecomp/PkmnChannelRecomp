// SPDX-License-Identifier: MIT
// What every shader of the TEV's has (gfx/src/tev.rs writes the rest).

struct Uniforms {
  colours: array<vec4<i32>, 4>,
  constants: array<vec4<i32>, 4>,
  // For each stage: from its coordinate to a part of its texture; how much sharper or softer it is read.
  scales: array<vec4<f32>, 16>,
  // What alpha is compared with, twice; what is added to a texture's depth.
  references: vec4<i32>,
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

// For clearing: the colour alone.
@fragment
fn plain(in: Vertex) -> @location(0) vec4<f32> {
  return in.colour0;
}
