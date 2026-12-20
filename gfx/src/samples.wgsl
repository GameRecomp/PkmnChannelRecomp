// SPDX-License-Identifier: MIT
// Added to copy.wgsl where there are several samples for each pixel: OpenGL cannot read them, so this is not made there.

@group(0) @binding(4) var samples: texture_depth_multisampled_2d;

// Depth as bytes, of the first sample.
@fragment
fn depth_of_samples(in: Corner) -> @location(0) vec4<f32> {
  let size = vec2<f32>(textureDimensions(samples));
  return depth_as_bytes(textureLoad(samples, vec2<i32>(in.uv * size), 0));
}
