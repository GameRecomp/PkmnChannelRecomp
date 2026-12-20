// SPDX-License-Identifier: MIT
//! The painter: it has the GPU for itself, on a thread of its own, and does what the renderer orders.

use crate::batch::Batch;
use crate::render::{target_size, Coming, Renderer, Screens};
use crate::tev::Key;
use crate::texture::Reading;
use std::collections::HashMap;
use std::sync::mpsc::Sender;

const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes from one draw's numbers for the shader to the next one's.
pub const UNIFORMS: usize = 768;

/// What a render pipeline is made for.
#[derive(Clone, PartialEq, Eq, Hash)]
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
    modules: HashMap<Option<Key>, wgpu::ShaderModule>,
    pipelines: HashMap<Look, wgpu::RenderPipeline>,
    layout: wgpu::PipelineLayout,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    samplers: HashMap<Reading, wgpu::Sampler>,
    groups: HashMap<Bound, wgpu::BindGroup>,
    /// The textures by their numbers; number 0 is white.
    views: HashMap<u64, wgpu::TextureView>,
    vertices: Kept,
    indices: Kept,
    uniforms: Kept,
    uniform_group: Option<wgpu::BindGroup>,
    /// The sizes of the copies among the textures.
    copies: HashMap<u64, (u32, u32)>,
    /// The screen's pictures by their addresses, and those that are out of use.
    shown: HashMap<u32, wgpu::Texture>,
    spare: Vec<wgpu::Texture>,
    copier: Copier,
    /// How many of the target's pixels are drawn to: it is a part of one larger at most.
    extent: [f32; 2],
    /// Pictures on their way from the GPU, and who wants them.
    coming: Vec<(Coming, Sender<Vec<u8>>)>,
}

struct Copier {
    /// How many there are in the picture.
    lines: f32,
    pipeline: wgpu::RenderPipeline,
    /// The same for depth.
    deep: wgpu::RenderPipeline,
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
        let entries: Vec<_> = (0..16).map(entry).collect();
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("textures"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tev"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let copier = Copier::new(&device, size[1]);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
        let mut p = Painter {
            threads: threads.clamp(1, 4),
            target: target(&device, "the console's picture", COLOUR, size),
            depth: target(&device, "its depth", DEPTH, size),
            device,
            queue,
            screens,
            modules: HashMap::new(),
            pipelines: HashMap::new(),
            layout,
            uniform_layout,
            texture_layout,
            samplers: HashMap::new(),
            groups: HashMap::new(),
            views: HashMap::new(),
            vertices: Kept::new(wgpu::BufferUsages::VERTEX),
            indices: Kept::new(wgpu::BufferUsages::INDEX),
            uniforms: Kept::new(wgpu::BufferUsages::UNIFORM),
            uniform_group: None,
            copies: HashMap::new(),
            shown: HashMap::new(),
            spare: Vec::new(),
            copier,
            extent,
            coming: Vec::new(),
        };
        p.texture(0, (1, 1), &[vec![255; 4]]);
        p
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
                    .retain(|bound, _| bound.iter().all(|b| b.0 != number));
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
                        .retain(|bound, _| bound.iter().all(|b| b.0 != number));
                    self.views
                        .insert(number, texture.create_view(&Default::default()));
                    self.copies.insert(number, part.size);
                }
                let from = if part.depth {
                    &self.depth
                } else {
                    &self.target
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
                self.copier
                    .copy(&self.device, &self.queue, &self.target, &view, &part);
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
                let from = &self.views[&number];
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
                self.target = target(&self.device, "the console's picture", COLOUR, size);
                self.depth = target(&self.device, "its depth", DEPTH, size);
                self.copier.lines = size[1] as f32;
            }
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

    fn group(&mut self, bound: &Bound) -> wgpu::BindGroup {
        if let Some(g) = self.groups.get(bound) {
            return g.clone();
        }
        for &(_, reading) in bound {
            let device = &self.device;
            self.samplers
                .entry(reading)
                .or_insert_with(|| sampler(device, &reading));
        }
        let views = bound
            .iter()
            .enumerate()
            .map(|(i, (number, _))| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(&self.views[number]),
            });
        let samplers = bound
            .iter()
            .enumerate()
            .map(|(i, (_, reading))| wgpu::BindGroupEntry {
                binding: 8 + i as u32,
                resource: wgpu::BindingResource::Sampler(&self.samplers[reading]),
            });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.texture_layout,
            entries: &views.chain(samplers).collect::<Vec<_>>(),
        });
        self.groups.insert(*bound, group.clone());
        group
    }

    fn pipeline(&mut self, look: &Look) {
        if self.pipelines.contains_key(look) {
            return;
        }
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
        let formats = [wgpu::VertexFormat::Float32x4; 3].into_iter();
        let formats = formats.chain([wgpu::VertexFormat::Float32x3; 8]);
        let mut offset = 0;
        let attributes: Vec<_> = formats
            .enumerate()
            .map(|(i, format)| {
                let at = offset;
                offset += format.size();
                wgpu::VertexAttribute {
                    format,
                    offset: at,
                    shader_location: i as u32,
                }
            })
            .collect();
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
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: offset,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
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
                bias: Default::default(),
            }),
            multisample: Default::default(),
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
        let groups: Vec<_> = batch.draws.iter().map(|d| self.group(&d.bound)).collect();
        // (Every host we know has its lowest byte first, as the GPU.)
        let vertices = bytemuck::cast_slice(batch.transformed(self.threads));
        self.vertices.fill(&self.device, &self.queue, vertices);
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
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draws"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: keep,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: keep,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_vertex_buffer(0, self.vertices.get().slice(..));
            pass.set_index_buffer(self.indices.get().slice(..), wgpu::IndexFormat::Uint32);
            let [width, height] = self.extent;
            pass.set_viewport(0.0, 0.0, width, height, 0.0, 1.0);
            let steps = batch.draws.iter().zip(&groups);
            for (d, group) in steps.filter(|(d, _)| !d.indices.is_empty()) {
                pass.set_pipeline(&self.pipelines[&d.look]);
                pass.set_bind_group(0, &*uniforms, &[d.uniforms]);
                pass.set_bind_group(1, group, &[]);
                let [x, y, w, h] = d.scissor;
                pass.set_scissor_rect(x, y, w, h);
                pass.draw_indexed(d.indices.clone(), 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// What is drawn into, and copied from.
fn target(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    [width, height]: [u32; 2],
) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(width, height),
        mip_level_count: 1,
        sample_count: 1,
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

fn sampler(device: &wgpu::Device, r: &Reading) -> wgpu::Sampler {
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
        // What is seen from the side is not only made soft. (wgpu leaves it out where the GPU cannot.)
        anisotropy_clamp: if r.ours && r.smooth { 4 } else { 1 },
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

impl Copier {
    fn new(device: &wgpu::Device, lines: u32) -> Copier {
        let module = device.create_shader_module(wgpu::include_wgsl!("copy.wgsl"));
        let pipeline = |fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("copy"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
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
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(COLOUR.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Copier {
            lines: lines as f32,
            pipeline: pipeline("colour"),
            deep: pipeline("depth"),
            sampler,
        }
    }

    fn copy(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        from: &wgpu::TextureView,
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
        let from = wgpu::BindingResource::TextureView(from);
        let mut entries = vec![entry(0, uniforms.as_entire_binding())];
        let pipeline = if part.depth {
            entries.push(entry(3, from));
            &self.deep
        } else {
            entries.push(entry(1, from));
            entries.push(entry(2, wgpu::BindingResource::Sampler(&self.sampler)));
            &self.pipeline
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
