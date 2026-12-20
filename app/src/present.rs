// SPDX-License-Identifier: MIT
//! Puts the console's picture on the window, as large as it fits, 4 to 3 as on a television, or wide.

use rc_platform::{wgpu, Gpu};

pub struct Present {
    pipeline: wgpu::RenderPipeline,
    place: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// The picture that is shown.
    group: Option<wgpu::BindGroup>,
}

/// The part of a window's width and height a picture has, whose width is so many times its height.
pub fn part((width, height): (u32, u32), ratio: f32) -> [f32; 2] {
    let [width, height] = [width, height].map(|v| v.max(1) as f32);
    // (As many pixels on both sides, whole ones: else every pixel would lie on two.)
    let of = |all: f32, wanted: f32| (all - 2.0 * ((all - wanted) / 2.0).round()) / all;
    if width / height > ratio {
        [of(width, height * ratio), 1.0]
    } else {
        [1.0, of(height, width / ratio)]
    }
}

impl Present {
    pub fn new(gpu: &Gpu) -> Present {
        let shader = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("present.wgsl"));
        let pipeline = gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("present"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("corner"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("colour"),
                    compilation_options: Default::default(),
                    targets: &[Some(gpu.format.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
        let place = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("place"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Present {
            pipeline,
            place,
            sampler,
            group: None,
        }
    }

    /// Show this picture from now on.
    pub fn take(&mut self, gpu: &Gpu, picture: &wgpu::Texture) {
        let view = picture.create_view(&Default::default());
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, self.place.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&view)),
                entry(2, wgpu::BindingResource::Sampler(&self.sampler)),
            ],
        }));
    }

    pub fn draw(&self, gpu: &Gpu, view: &wgpu::TextureView, window: (u32, u32), ratio: f32) {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some(group) = &self.group {
                let [w, h] = part(window, ratio);
                let place = [w, h, 0.0, 0.0];
                let bytes: Vec<u8> = place.iter().flat_map(|v| v.to_le_bytes()).collect();
                gpu.queue.write_buffer(&self.place, 0, &bytes);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..4, 0..1);
            }
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn bars_at_the_sides_or_above() {
        let usual = 4.0 / 3.0;
        assert_eq!(part((960, 720), usual), [1.0, 1.0]);
        assert_eq!(part((1920, 720), usual), [0.5, 1.0]);
        assert_eq!(part((960, 1440), usual), [1.0, 0.5]);
        assert_eq!(part((1280, 720), 16.0 / 9.0), [1.0, 1.0]);
        // Nothing between the pixels: 911 of 1001, with 45 on each side.
        assert_eq!(part((1001, 683), usual), [911.0 / 1001.0, 1.0]);
    }
}
