// SPDX-License-Identifier: MIT
//! The painter: it has the GPU for itself, on a thread of its own, and does what the renderer orders.

use crate::batch::{Batch, Few, More};
use crate::quick::Map;
use crate::render::{target_size, Coming, Refined, Renderer, Screens};
use crate::tev::Key;
use crate::texture::Reading;
use crate::wire::{Asked, Reader};
use serde::{Deserialize, Serialize};
use std::mem::offset_of;
use std::sync::mpsc::Sender;

const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes from one draw's numbers for the shader to the next one's.
pub const UNIFORMS: usize = 768;

/// What a render pipeline is made for.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Look {
    /// None: a plain colour, for clearing.
    pub shader: Option<Key>,
    /// Which side is not seen: none, the back, the front.
    pub cull: u32,
    /// The blending register without what does not matter.
    pub blend: u32,
    /// Whether it is compared, how, and whether it is written.
    pub depth: u32,
    /// Colour, alpha.
    pub write: [bool; 2],
}

/// The textures and how they are read, for the eight units.
pub type Bound = [(u64, Reading); 8];

pub struct Step {
    pub look: Look,
    pub bound: Bound,
    pub uniforms: u32,
    pub indices: std::ops::Range<u32>,
    /// x, y, width, height in the target's pixels.
    pub scissor: [u32; 4],
}

/// A part of the console's picture, and what becomes of it.
pub struct Part {
    /// Corner and size, of 1.
    pub from: [f32; 4],
    /// In pixels.
    pub size: (u32, u32),
    /// What becomes of the colours, as copy.wgsl numbers it.
    pub how: u32,
    /// It is the depth that is copied.
    pub depth: bool,
    /// How much is taken of the line before, the line itself and the one after it: against flickering.
    pub lines: [f32; 3],
}

pub enum Order {
    Texture {
        number: u64,
        size: (u32, u32),
        levels: Vec<Vec<u8>>,
    },
    Forget(u64),
    Draw(Box<Batch>),
    /// To the texture of this number.
    Copy {
        part: Part,
        number: u64,
    },
    /// To the screen's picture at this address.
    Show {
        part: Part,
        address: u32,
    },
    /// What is in the texture of this number, in so many pixels, goes there.
    Read {
        number: u64,
        size: (u32, u32),
        to: Sender<Vec<u8>>,
    },
    /// What is drawn into has another width and height from now on, and is empty.
    /// How many pixels are drawn from now on, rarely whole numbers.
    Size([f32; 2]),
    /// The screen shows the picture at this address from now on.
    Field(u32),
    /// The pictures are so many times wider than the console's: for a painter that is not told otherwise ([`Away`]).
    Wider(f32),
    /// Draw this finely from now on.
    Refine(Refined),
}

/// A buffer that is used again for each batch, and made anew when it is too small.
struct Kept {
    usage: wgpu::BufferUsages,
    buffer: Option<wgpu::Buffer>,
}

impl Kept {
    fn new(usage: wgpu::BufferUsages) -> Kept {
        Kept {
            usage,
            buffer: None,
        }
    }

    /// True: it is another buffer now.
    fn fill(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> bool {
        let size = data.len() as u64;
        let small = self.buffer.as_ref().is_none_or(|b| b.size() < size);
        if small {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (size * 3 / 2).next_multiple_of(UNIFORMS as u64),
                usage: self.usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        queue.write_buffer(self.get(), 0, data);
        small
    }

    fn get(&self) -> &wgpu::Buffer {
        self.buffer.as_ref().expect("filled before it is used")
    }
}

pub struct Painter {
    /// So many transform the vertices: not all there are, the game and the window need theirs.
    threads: usize,
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::TextureView,
    depth: wgpu::TextureView,
    screens: Screens,
    modules: Map<Option<Key>, wgpu::ShaderModule>,
    pipelines: Map<Look, wgpu::RenderPipeline>,
    uniform_layout: wgpu::BindGroupLayout,
    /// By the units a shader reads, a bit for each: binding a texture costs, and most shaders have one of the eight.
    layouts: Map<u8, (wgpu::BindGroupLayout, wgpu::PipelineLayout)>,
    samplers: Map<Reading, wgpu::Sampler>,
    groups: Map<(u8, Bound), wgpu::BindGroup>,
    /// The textures by their numbers; number 0 is white.
    views: Map<u64, wgpu::TextureView>,
    vertices: Kept,
    /// The coordinates few shaders have.
    more: Kept,
    indices: Kept,
    uniforms: Kept,
    uniform_group: Option<wgpu::BindGroup>,
    /// The sizes of the copies among the textures.
    copies: Map<u64, (u32, u32)>,
    /// The screen's pictures by their addresses, and those that are out of use.
    shown: Map<u32, wgpu::Texture>,
    spare: Vec<wgpu::Texture>,
    copier: Copier,
    /// How many of the target's pixels are drawn to: it is a part of one larger at most.
    extent: [f32; 2],
    /// Textures seen from the side are filtered anisotropically.
    anisotropic: bool,
    /// So many samples for each pixel; with more than one, what is drawn into, whose colours end in `target` after each batch.
    samples: u32,
    many: Option<(wgpu::TextureView, wgpu::TextureView)>,
    /// Pictures on their way from the GPU, and who wants them.
    coming: Vec<(Coming, Sender<Vec<u8>>)>,
}

struct Copier {
    /// How many there are in the picture.
    lines: f32,
    pipeline: wgpu::RenderPipeline,
    /// The same for depth, and for depth with several samples for each pixel.
    deep: wgpu::RenderPipeline,
    deep_many: Option<wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
}

impl Painter {
    /// `extent`: how much is drawn into, in pixels.
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        extent: [f32; 2],
        screens: Screens,
    ) -> Painter {
        let size = target_size(extent);
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let copier = Copier::new(&device, size[1]);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
        let mut p = Painter {
            threads: threads.clamp(1, 4),
            target: target(&device, "the console's picture", COLOUR, size, 1),
            depth: target(&device, "its depth", DEPTH, size, 1),
            device,
            queue,
            screens,
            modules: Map::default(),
            pipelines: Map::default(),
            uniform_layout,
            layouts: Map::default(),
            samplers: Map::default(),
            groups: Map::default(),
            views: Map::default(),
            vertices: Kept::new(wgpu::BufferUsages::VERTEX),
            more: Kept::new(wgpu::BufferUsages::VERTEX),
            indices: Kept::new(wgpu::BufferUsages::INDEX),
            uniforms: Kept::new(wgpu::BufferUsages::UNIFORM),
            uniform_group: None,
            copies: Map::default(),
            shown: Map::default(),
            spare: Vec::new(),
            copier,
            extent,
            anisotropic: true,
            samples: 1,
            many: None,
            coming: Vec::new(),
        };
        p.texture(0, (1, 1), &[vec![255; 4]]);
        p
    }

    /// What is drawn into where there are several samples for each pixel.
    fn many(&self, size: [u32; 2]) -> Option<(wgpu::TextureView, wgpu::TextureView)> {
        let samples = self.samples;
        (samples > 1).then(|| {
            let colours = target(&self.device, "its samples", COLOUR, size, samples);
            (
                colours,
                target(&self.device, "their depth", DEPTH, size, samples),
            )
        })
    }

    /// The same part, of the whole target.
    fn within(&self, mut part: Part) -> Part {
        let whole = target_size(self.extent);
        for (i, v) in part.from.iter_mut().enumerate() {
            *v *= self.extent[i % 2] / whole[i % 2] as f32;
        }
        part
    }

    /// Do what is ordered. A batch is given back, empty.
    pub fn follow(&mut self, order: Order) -> Option<Box<Batch>> {
        match order {
            Order::Texture {
                number,
                size,
                levels,
            } => self.texture(number, size, &levels),
            Order::Forget(number) => {
                self.views.remove(&number);
                self.copies.remove(&number);
                self.groups
                    .retain(|(_, bound), _| bound.iter().all(|b| b.0 != number));
            }
            Order::Draw(mut batch) => {
                self.paint(&mut batch);
                batch.clear();
                return Some(batch);
            }
            Order::Copy { part, number } => {
                if self.copies.get(&number) != Some(&part.size) {
                    let texture = self.picture(part.size);
                    self.groups
                        .retain(|(_, bound), _| bound.iter().all(|b| b.0 != number));
                    self.views
                        .insert(number, texture.create_view(&Default::default()));
                    self.copies.insert(number, part.size);
                }
                let from = match (&self.many, part.depth) {
                    (Some((_, depth)), true) => From::Samples(depth),
                    (None, true) => From::Depth(&self.depth),
                    (_, false) => From::Colours(&self.target),
                };
                let to = &self.views[&number];
                let part = self.within(part);
                self.copier.copy(&self.device, &self.queue, from, to, &part);
            }
            Order::Show { part, address } => {
                let size = extent(part.size.0, part.size.1);
                self.spare.retain(|t| t.size() == size);
                // (The one the window still shows stays as it is.)
                let free = self.spare.iter().position(|t| self.screens.is_free(t));
                let texture = match free {
                    Some(i) => self.spare.remove(i),
                    None => self.picture(part.size),
                };
                let view = texture.create_view(&Default::default());
                let part = self.within(part);
                let from = From::Colours(&self.target);
                self.copier
                    .copy(&self.device, &self.queue, from, &view, &part);
                // (A game has two or three places.)
                if self.shown.len() > 8 {
                    self.shown.clear();
                }
                self.spare.extend(self.shown.insert(address, texture));
            }
            Order::Read { number, size, to } => {
                let texture = self.picture(size);
                let all = Part {
                    from: [0.0, 0.0, 1.0, 1.0],
                    size,
                    how: 0,
                    depth: false,
                    lines: [0.0, 1.0, 0.0],
                };
                let view = texture.create_view(&Default::default());
                let from = From::Colours(&self.views[&number]);
                self.copier
                    .copy(&self.device, &self.queue, from, &view, &all);
                if cfg!(target_family = "wasm") {
                    // A browser lets nobody wait for the GPU.
                    let coming = Coming::new(&self.device, &self.queue, &texture);
                    self.coming.push((coming, to));
                    return None;
                }
                match Renderer::pixels(&self.device, &self.queue, &texture) {
                    // (Nobody wants it any more if the renderer is gone.)
                    Ok(p) => drop(to.send(p.rgba)),
                    Err(e) => panic!("{e}"),
                }
            }
            Order::Size(extent) => {
                self.extent = extent;
                let size = target_size(extent);
                self.target = target(&self.device, "the console's picture", COLOUR, size, 1);
                self.depth = target(&self.device, "its depth", DEPTH, size, 1);
                self.copier.lines = size[1] as f32;
                self.many = self.many(size);
            }
            Order::Refine(r) => {
                if r.anisotropic != self.anisotropic {
                    self.anisotropic = r.anisotropic;
                    self.samplers.clear();
                    self.groups.clear();
                }
                // (OpenGL cannot read the depth of samples.)
                let gl = self.device.adapter_info().backend == wgpu::Backend::Gl;
                let samples = if r.edges && !gl { SAMPLES } else { 1 };
                if samples != self.samples {
                    self.samples = samples;
                    if samples > 1 {
                        self.copier.for_samples(&self.device);
                    }
                    self.pipelines.clear();
                    self.many = self.many(target_size(self.extent));
                }
            }
            Order::Wider(wider) => self.screens.widen(wider),
            Order::Field(address) => {
                if let Some(t) = self.shown.get(&address) {
                    self.screens.put(t.clone());
                }
            }
        }
        None
    }

    /// Hand over what has come from the GPU since.
    pub fn collect(&mut self) {
        // (What goes wrong is told by what is asked for.)
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.coming.retain(|(coming, to)| {
            let Ok(told) = coming.told.try_recv() else {
                return true;
            };
            match told.and_then(|()| coming.pixels()) {
                Ok(p) => drop(to.send(p.rgba)),
                Err(e) => panic!("{e}"),
            }
            false
        });
    }

    /// An empty picture a part can be copied to.
    fn picture(&self, (width, height): (u32, u32)) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("a copy"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOUR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn texture(&mut self, number: u64, (width, height): (u32, u32), levels: &[Vec<u8>]) {
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent(width, height),
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOUR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (l, data) in levels.iter().enumerate() {
            let (w, h) = ((width >> l).max(1), (height >> l).max(1));
            let to = wgpu::TexelCopyTextureInfo {
                mip_level: l as u32,
                ..t.as_image_copy()
            };
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            };
            self.queue.write_texture(to, data, layout, extent(w, h));
        }
        self.views
            .insert(number, t.create_view(&Default::default()));
    }

    /// The layouts for a shader that reads these units, a bit for each.
    fn layout(&mut self, units: u8) -> &(wgpu::BindGroupLayout, wgpu::PipelineLayout) {
        let (device, uniforms) = (&self.device, &self.uniform_layout);
        self.layouts.entry(units).or_insert_with(|| {
            let entry = |i: u32| wgpu::BindGroupLayoutEntry {
                binding: i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: if i < 8 {
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    }
                } else {
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
                },
                count: None,
            };
            let entries: Vec<_> = read(units).flat_map(|i| [i, 8 + i]).map(entry).collect();
            let textures = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("textures"),
                entries: &entries,
            });
            let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("tev"),
                bind_group_layouts: &[Some(uniforms), Some(&textures)],
                immediate_size: 0,
            });
            (textures, whole)
        })
    }

    fn group(&mut self, units: u8, bound: &Bound) -> wgpu::BindGroup {
        if let Some(g) = self.groups.get(&(units, *bound)) {
            return g.clone();
        }
        for i in read(units) {
            let (device, reading, anisotropic) =
                (&self.device, bound[i as usize].1, self.anisotropic);
            self.samplers
                .entry(reading)
                .or_insert_with(|| sampler(device, &reading, anisotropic));
        }
        let layout = self.layout(units).0.clone();
        let entries: Vec<_> = read(units)
            .flat_map(|i| {
                let (number, reading) = &bound[i as usize];
                let view = wgpu::BindingResource::TextureView(&self.views[number]);
                let sampler = wgpu::BindingResource::Sampler(&self.samplers[reading]);
                [(i, view), (8 + i, sampler)]
            })
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &entries,
        });
        self.groups.insert((units, *bound), group.clone());
        group
    }

    fn pipeline(&mut self, look: &Look) {
        if self.pipelines.contains_key(look) {
            return;
        }
        let layout = self.layout(units(look)).1.clone();
        let device = &self.device;
        let module = self.modules.entry(look.shader.clone()).or_insert_with(|| {
            let source = match &look.shader {
                Some(key) => key.shader(),
                None => include_str!("common.wgsl").into(),
            };
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("tev"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        });
        // Who has no more than two coordinates is told that the others are the second one: nobody reads them.
        let many = needs_more(look);
        let attribute = |(shader_location, format, offset): (u32, wgpu::VertexFormat, usize)| {
            wgpu::VertexAttribute {
                format,
                offset: offset as u64,
                shader_location,
            }
        };
        use wgpu::VertexFormat::{Float32x3, Float32x4, Unorm8x4};
        let mut few = vec![
            (0, Float32x4, offset_of!(Few, position)),
            (1, Unorm8x4, offset_of!(Few, colours)),
            (2, Unorm8x4, offset_of!(Few, colours) + 4),
            (3, Float32x3, offset_of!(Few, coordinates)),
            (4, Float32x3, offset_of!(Few, coordinates) + 12),
        ];
        let others = 5..11;
        if !many {
            let (_, format, at) = few[4];
            few.extend(others.clone().map(|i| (i, format, at)));
        }
        let few: Vec<_> = few.into_iter().map(attribute).collect();
        let more = others.map(|i| (i, Float32x3, 12 * (i as usize - 5)));
        let more: Vec<_> = more.map(attribute).collect();
        let buffer = |size: usize, attributes| {
            Some(wgpu::VertexBufferLayout {
                array_stride: size as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes,
            })
        };
        let buffers = [
            buffer(size_of::<Few>(), &few),
            buffer(size_of::<More>(), &more),
        ];
        let mut write = wgpu::ColorWrites::empty();
        write.set(wgpu::ColorWrites::COLOR, look.write[0]);
        write.set(wgpu::ColorWrites::ALPHA, look.write[1]);
        let fragment = if look.shader.is_some() {
            "fragment"
        } else {
            "plain"
        };
        let compare = [
            wgpu::CompareFunction::Never,
            wgpu::CompareFunction::Less,
            wgpu::CompareFunction::Equal,
            wgpu::CompareFunction::LessEqual,
            wgpu::CompareFunction::Greater,
            wgpu::CompareFunction::NotEqual,
            wgpu::CompareFunction::GreaterEqual,
            wgpu::CompareFunction::Always,
        ];
        // Without the comparison nothing is written either.
        let on = look.depth & 1 != 0;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tev"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &buffers[..if many { 2 } else { 1 }],
            },
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Cw,
                cull_mode: match look.cull {
                    1 => Some(wgpu::Face::Back),
                    2 => Some(wgpu::Face::Front),
                    _ => None,
                },
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(on && look.depth & 16 != 0),
                depth_compare: Some(if on {
                    compare[(look.depth >> 1 & 7) as usize]
                } else {
                    wgpu::CompareFunction::Always
                }),
                stencil: Default::default(),
                // What lies on something and is compared as less or equal without writing depth: the console finds the
                // same depth for the same plane, a GPU in other triangles a little more or less. So it is a little
                // nearer, as else it is now there and now not.
                bias: if on && look.depth & 16 == 0 && matches!(look.depth >> 1 & 7, 1 | 3) {
                    wgpu::DepthBiasState {
                        constant: -8,
                        slope_scale: -4.0,
                        clamp: 0.0,
                    }
                } else {
                    Default::default()
                },
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOUR,
                    blend: blend(look.blend),
                    write_mask: write,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(look.clone(), pipeline);
    }

    fn paint(&mut self, batch: &mut Batch) {
        if batch.draws.is_empty() {
            return;
        }
        for d in &batch.draws {
            self.pipeline(&d.look);
        }
        let groups: Vec<_> = batch
            .draws
            .iter()
            .map(|d| self.group(units(&d.look), &d.bound))
            .collect();
        // (Every host we know has its lowest byte first, as the GPU.)
        let many = batch.draws.iter().any(|d| needs_more(&d.look));
        let (few, more) = batch.transformed(self.threads, many);
        let few = bytemuck::cast_slice(few);
        self.vertices.fill(&self.device, &self.queue, few);
        if many {
            let more = bytemuck::cast_slice(more);
            self.more.fill(&self.device, &self.queue, more);
        }
        let indices = bytemuck::cast_slice(&batch.indices);
        self.indices.fill(&self.device, &self.queue, indices);
        if self
            .uniforms
            .fill(&self.device, &self.queue, &batch.uniforms)
        {
            self.uniform_group = None;
        }
        let uniforms = self.uniform_group.get_or_insert_with(|| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: self.uniforms.get(),
                        offset: 0,
                        size: wgpu::BufferSize::new(UNIFORMS as u64),
                    }),
                }],
            })
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let keep = wgpu::StoreOp::Store;
            // (The samples are kept for the next batch, and what they make is in the target after each.)
            let (view, resolve_target, depth) = match &self.many {
                Some((colours, depth)) => (colours, Some(&self.target), depth),
                None => (&self.target, None, &self.depth),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draws"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: keep,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: keep,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_vertex_buffer(0, self.vertices.get().slice(..));
            if many {
                pass.set_vertex_buffer(1, self.more.get().slice(..));
            }
            pass.set_index_buffer(self.indices.get().slice(..), wgpu::IndexFormat::Uint32);
            let [width, height] = self.extent;
            pass.set_viewport(0.0, 0.0, width, height, 0.0, 1.0);
            let steps = batch.draws.iter().zip(&groups);
            let mut before: Option<&Step> = None;
            for (d, group) in steps.filter(|(d, _)| !d.indices.is_empty()) {
                // (Each of these costs, in a browser above all.)
                if before.is_none_or(|b| b.look != d.look) {
                    pass.set_pipeline(&self.pipelines[&d.look]);
                }
                let same = |b: &Step| b.bound == d.bound && units(&b.look) == units(&d.look);
                if !before.is_some_and(same) {
                    pass.set_bind_group(1, group, &[]);
                }
                pass.set_bind_group(0, &*uniforms, &[d.uniforms]);
                if before.is_none_or(|b| b.scissor != d.scissor) {
                    let [x, y, w, h] = d.scissor;
                    pass.set_scissor_rect(x, y, w, h);
                }
                before = Some(d);
                pass.draw_indexed(d.indices.clone(), 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// The units a shader reads, a bit for each.
fn units(look: &Look) -> u8 {
    look.shader.as_ref().map_or(0, Key::units)
}

/// Their numbers.
fn read(units: u8) -> impl Iterator<Item = u32> {
    (0..8).filter(move |i| units >> i & 1 != 0)
}

/// Whether a shader has coordinates that are in [`More`].
fn needs_more(look: &Look) -> bool {
    let last = look.shader.as_ref().map_or(0, Key::coordinates);
    last > Few::default().coordinates.len()
}

/// What is drawn into, and copied from.
fn target(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    [width, height]: [u32; 2],
    samples: u32,
) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(width, height),
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    t.create_view(&Default::default())
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn sampler(device: &wgpu::Device, r: &Reading, anisotropic: bool) -> wgpu::Sampler {
    let wrap = |w: u32| match w {
        1 => wgpu::AddressMode::Repeat,
        2 => wgpu::AddressMode::MirrorRepeat,
        _ => wgpu::AddressMode::ClampToEdge,
    };
    let filter = |smooth| {
        if smooth {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        }
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wrap(r.wrap[0]),
        address_mode_v: wrap(r.wrap[1]),
        mag_filter: filter(r.smooth),
        min_filter: filter(r.smooth_small),
        mipmap_filter: if r.smooth_levels {
            wgpu::MipmapFilterMode::Linear
        } else {
            wgpu::MipmapFilterMode::Nearest
        },
        lod_max_clamp: if r.levels { 32.0 } else { 0.0 },
        // What is seen from the side is not only made soft. (Only where all is smooth; wgpu leaves it out where the GPU
        // cannot.)
        anisotropy_clamp: if anisotropic
            && r.smooth
            && r.smooth_small
            && (r.smooth_levels && r.levels)
        {
            16
        } else {
            1
        },
        ..Default::default()
    })
}

/// The blending register as wgpu's.
fn blend(mode: u32) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent, BlendFactor as F, BlendOperation as O, BlendState};
    let both = |src_factor, dst_factor, operation| {
        let c = BlendComponent {
            src_factor,
            dst_factor,
            operation,
        };
        Some(BlendState { color: c, alpha: c })
    };
    if mode & 1 == 0 {
        // Of the logical operations those that are factors: nothing at all; else it is as if it were written.
        return match (mode >> 1 & 1, mode >> 12 & 15) {
            (1, 0) => both(F::Zero, F::Zero, O::Add),
            (1, 5) => both(F::Zero, F::One, O::Add),
            _ => None,
        };
    }
    if mode >> 11 & 1 != 0 {
        return both(F::One, F::One, O::ReverseSubtract);
    }
    let factor = |n: u32, other: [F; 2]| match n & 7 {
        0 => F::Zero,
        1 => F::One,
        2 => other[0],
        3 => other[1],
        4 => F::SrcAlpha,
        5 => F::OneMinusSrcAlpha,
        6 => F::DstAlpha,
        _ => F::OneMinusDstAlpha,
    };
    both(
        factor(mode >> 8, [F::Dst, F::OneMinusDst]),
        factor(mode >> 5, [F::Src, F::OneMinusSrc]),
        O::Add,
    )
}

/// A painter that is told by bytes ([`crate::wire`]) what to do.
pub struct Away {
    painter: Painter,
    reader: Reader,
    spare: Vec<Batch>,
    /// Who asked for pixels that are not there yet.
    asked: Vec<Asked>,
    pictures: u32,
}

impl Away {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, screens: Screens) -> Away {
        // (It is told how large a picture is before the first one.)
        let least = [crate::transform::WIDTH, crate::transform::HEIGHT];
        Away {
            painter: Painter::new(device, queue, least, screens),
            reader: Reader::default(),
            spare: Vec::new(),
            asked: Vec::new(),
            pictures: 0,
        }
    }

    /// Do what is ordered: how many pictures there were so far.
    pub fn follow(&mut self, orders: &[u32]) -> u32 {
        let (painter, pictures) = (&mut self.painter, &mut self.pictures);
        let (spare, asked) = (std::cell::RefCell::new(&mut self.spare), &mut self.asked);
        self.reader.read(
            orders,
            || spare.borrow_mut().pop().unwrap_or_default(),
            |order, question| {
                *pictures += u32::from(matches!(order, Order::Show { .. }));
                asked.extend(question);
                if let Some(batch) = painter.follow(order) {
                    spare.borrow_mut().push(*batch);
                }
            },
        );
        self.pictures
    }

    /// The pixels that were asked for and are there by now, with the number of the question.
    pub fn answers(&mut self) -> Vec<(u32, Vec<u8>)> {
        if self.asked.is_empty() {
            return Vec::new();
        }
        self.painter.collect();
        let mut all = Vec::new();
        self.asked.retain(|(question, from)| match from.try_recv() {
            Ok(pixels) => {
                all.push((*question, pixels));
                false
            }
            Err(_) => true,
        });
        all
    }
}

/// A pipeline that copies with this function of the module.
fn copying(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    fragment: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("copy"),
        layout: None,
        vertex: wgpu::VertexState {
            module,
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
            module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(COLOUR.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// What is copied.
#[derive(Clone, Copy)]
enum From<'a> {
    Colours(&'a wgpu::TextureView),
    Depth(&'a wgpu::TextureView),
    /// Depth with several samples for each pixel: the first is taken.
    Samples(&'a wgpu::TextureView),
}

/// So many for each pixel where edges are made smooth: what every GPU has.
const SAMPLES: u32 = 4;

impl Copier {
    fn new(device: &wgpu::Device, lines: u32) -> Copier {
        let module = device.create_shader_module(wgpu::include_wgsl!("copy.wgsl"));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Copier {
            lines: lines as f32,
            pipeline: copying(device, &module, "colour"),
            deep: copying(device, &module, "depth"),
            deep_many: None,
            sampler,
        }
    }

    /// Ready for depth with several samples for each pixel.
    fn for_samples(&mut self, device: &wgpu::Device) {
        if self.deep_many.is_none() {
            let source = [include_str!("copy.wgsl"), include_str!("samples.wgsl")].concat();
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("copy of samples"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            self.deep_many = Some(copying(device, &module, "depth_of_samples"));
        }
    }

    fn copy(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        from: From<'_>,
        to: &wgpu::TextureView,
        part: &Part,
    ) {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let [before, line, after] = part.lines.map(f32::to_bits);
        // (The lines that are drawn: with more of them than the console has, its own distance would show everything
        // three times.)
        let apart = (1.0 / self.lines).to_bits();
        let numbers = part.from.map(f32::to_bits).into_iter();
        let numbers = numbers.chain([part.how, 0, 0, 0, before, line, after, apart]);
        let bytes: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
        queue.write_buffer(&uniforms, 0, &bytes);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let view = wgpu::BindingResource::TextureView;
        let mut entries = vec![entry(0, uniforms.as_entire_binding())];
        let pipeline = match from {
            From::Depth(depth) => {
                entries.push(entry(3, view(depth)));
                &self.deep
            }
            From::Samples(depth) => {
                entries.push(entry(4, view(depth)));
                self.deep_many.as_ref().expect("made with the samples")
            }
            From::Colours(colours) => {
                entries.push(entry(1, view(colours)));
                entries.push(entry(2, wgpu::BindingResource::Sampler(&self.sampler)));
                &self.pipeline
            }
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..4, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}
