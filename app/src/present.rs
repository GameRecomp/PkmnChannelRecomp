// SPDX-License-Identifier: MIT
//! Puts the console's picture on the window, as large as it fits, 4 to 3 as on a television.

use rc_hw::Picture;
use rc_platform::{wgpu, Gpu};

pub struct Present {
    pipeline: wgpu::RenderPipeline,
    place: wgpu::Buffer,
    shown: Option<Shown>,
}

/// A picture on the GPU.
struct Shown {
    size: (u32, u32),
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
}

const ASPECT: f32 = 4.0 / 3.0;

/// The picture's part of a window's width and height.
fn part((width, height): (u32, u32)) -> [f32; 2] {
    let window = width as f32 / height.max(1) as f32;
    if window > ASPECT {
        [ASPECT / window, 1.0]
    } else {
        [1.0, window / ASPECT]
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
        Present {
            pipeline,
            place,
            shown: None,
        }
    }

    /// Show this picture from now on.
    pub fn take(&mut self, gpu: &Gpu, about: Picture, bytes: &[u8]) {
        let size = (about.width, about.height);
        let extent = wgpu::Extent3d {
            width: about.width / 2,
            height: about.height,
            depth_or_array_layers: 1,
        };
        if self.shown.as_ref().is_none_or(|s| s.size != size) {
            self.shown = Some(self.texture(gpu, size, extent));
        }
        let shown = self.shown.as_ref().expect("just made");
        gpu.queue.write_texture(
            shown.texture.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(about.stride),
                rows_per_image: None,
            },
            extent,
        );
    }

    fn texture(&self, gpu: &Gpu, size: (u32, u32), extent: wgpu::Extent3d) -> Shown {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.place.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        Shown {
            size,
            texture,
            group,
        }
    }

    pub fn draw(&self, gpu: &Gpu, view: &wgpu::TextureView, window: (u32, u32)) {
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
            if let Some(shown) = &self.shown {
                let [w, h] = part(window);
                let place = [w, h, shown.size.0 as f32, shown.size.1 as f32];
                let bytes: Vec<u8> = place.iter().flat_map(|v| v.to_le_bytes()).collect();
                gpu.queue.write_buffer(&self.place, 0, &bytes);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &shown.group, &[]);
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
        assert_eq!(part((960, 720)), [1.0, 1.0]);
        assert_eq!(part((1920, 720)), [0.5, 1.0]);
        assert_eq!(part((960, 1440)), [1.0, 0.5]);
    }
}
