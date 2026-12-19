// SPDX-License-Identifier: MIT
//! Draws with wgpu what the commands say.
//!
//! The console draws into a picture of its own, 640 by 528, and copies parts of it to textures and to the screen's
//! picture. So does this: draws are gathered until a copy, then they are one render pass. The copies stay on the
//! GPU; the console's memory does not get them.

use crate::tev::Key;
use crate::texture::{About, Reading};
use crate::transform::{Out, Transform, HEIGHT, WIDTH};
use crate::vertex;
use rc_hw::gx::{self, Draw, Drawer, State};
use rc_runtime::Ram;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A picture for the screen.
#[derive(Clone)]
pub struct Screen {
    pub texture: wgpu::Texture,
}

/// A picture's pixels.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The screen's pictures by where the console has them in memory.
#[derive(Clone, Default)]
pub struct Screens(Arc<Mutex<HashMap<u32, Screen>>>, Arc<AtomicBool>);

impl Screens {
    /// Nobody looks for now: nothing needs to be drawn. (The game draws every picture anew.)
    pub fn ignore(&self, on: bool) {
        self.1.store(on, Ordering::Relaxed);
    }

    fn ignored(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    /// The picture at this physical address.
    pub fn get(&self, address: u32) -> Option<Screen> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(&address).cloned()
    }

    fn put(&self, address: u32, screen: Screen) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // (A game has two or three.)
        if all.len() > 8 {
            all.clear();
        }
        all.insert(address, screen);
    }
}

const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes from one draw's numbers for the shader to the next one's.
const UNIFORMS: usize = 512;

/// What a render pipeline is made for.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Look {
    /// None: a plain colour, for clearing.
    shader: Option<Key>,
    /// Which side is not seen: none, the back, the front.
    cull: u32,
    /// The blending register without what does not matter.
    blend: u32,
    /// Whether it is compared, how, and whether it is written.
    depth: u32,
    /// Colour, alpha.
    write: [bool; 2],
}

/// The textures and how they are read, for the eight units.
type Bound = [(u64, Reading); 8];

#[derive(Default)]
struct Batch {
    vertices: Vec<Out>,
    indices: Vec<u32>,
    uniforms: Vec<u8>,
    draws: Vec<Step>,
}

struct Step {
    look: Look,
    bound: Bound,
    uniforms: u32,
    indices: std::ops::Range<u32>,
    /// x, y, width, height in the target's pixels.
    scissor: [u32; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Last {
    version: u64,
    epoch: u64,
    /// Lines have their own pipelines.
    flat: bool,
}

struct Cached {
    number: u64,
    /// Of the memory it was made from.
    hash: u64,
    /// When that was looked at last, and when it was used.
    looked: u64,
    used: u64,
}

/// A part of the picture as a texture.
struct Copied {
    number: u64,
    /// The memory it would have overwritten, as it was: when the game writes there, the copy is over.
    size: usize,
    hash: u64,
    looked: u64,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// How many pixels are drawn for one of the console's, each way.
    scale: u32,
    target: wgpu::TextureView,
    depth: wgpu::TextureView,
    screens: Screens,
    batch: Batch,
    /// What the last draw was made with: the next one often is the same.
    last: Option<Last>,
    /// The vertices without a position of the draw that is made.
    lost: Vec<u32>,
    modules: HashMap<Option<Key>, wgpu::ShaderModule>,
    pipelines: HashMap<Look, wgpu::RenderPipeline>,
    layout: wgpu::PipelineLayout,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    samplers: HashMap<Reading, wgpu::Sampler>,
    groups: HashMap<Bound, wgpu::BindGroup>,
    /// The textures by their numbers; number 0 is white.
    views: HashMap<u64, wgpu::TextureView>,
    next: u64,
    textures: HashMap<About, Cached>,
    copies: HashMap<u32, Copied>,
    /// Counted up whenever textures in memory may have changed.
    epoch: u64,
    copier: Copier,
}

struct Copier {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

/// A number for some bytes.
fn hash(data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let h = words
        .iter()
        .fold(data.len() as u64, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| mix(h, b.into()))
}

const USUAL: Reading = Reading {
    wrap: [0; 2],
    smooth: false,
    smooth_small: false,
    levels: false,
    smooth_levels: false,
};

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, scale: u32, screens: Screens) -> Renderer {
        let target = |label, format, usage| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(WIDTH as u32 * scale, HEIGHT as u32 * scale),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            t.create_view(&Default::default())
        };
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
        let copier = Copier::new(&device);
        let sampled = wgpu::TextureUsages::TEXTURE_BINDING;
        let mut r = Renderer {
            target: target("the console's picture", COLOUR, sampled),
            depth: target("its depth", DEPTH, wgpu::TextureUsages::empty()),
            device,
            queue,
            scale,
            screens,
            batch: Batch::default(),
            last: None,
            lost: Vec::new(),
            modules: HashMap::new(),
            pipelines: HashMap::new(),
            layout,
            uniform_layout,
            texture_layout,
            samplers: HashMap::new(),
            groups: HashMap::new(),
            views: HashMap::new(),
            next: 0,
            textures: HashMap::new(),
            copies: HashMap::new(),
            epoch: 0,
            copier,
        };
        r.texture((1, 1), &[vec![255; 4]]);
        r
    }

    /// Read a picture back from the GPU: its size, and rows of red, green, blue, alpha.
    pub fn pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<Pixels, String> {
        let size = texture.size();
        let row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * size.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let to = wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), to, size);
        queue.submit([encoder.finish()]);
        let (tell, told) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            // (Nobody listens any more if this function is gone.)
            let _ = tell.send(r);
        });
        let failed = |e: &dyn std::fmt::Display| format!("reading the picture: {e}");
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| failed(&e))?;
        told.recv()
            .map_err(|e| failed(&e))?
            .map_err(|e| failed(&e))?;
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| failed(&e))?;
        let rows = mapped.chunks_exact(row as usize);
        let rgba = rows
            .flat_map(|r| r[..size.width as usize * 4].to_vec())
            .collect();
        Ok(Pixels {
            width: size.width,
            height: size.height,
            rgba,
        })
    }

    /// Put a texture on the GPU: its number.
    fn texture(&mut self, (width, height): (u32, u32), levels: &[Vec<u8>]) -> u64 {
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
        self.keep(t.create_view(&Default::default()))
    }

    fn keep(&mut self, view: wgpu::TextureView) -> u64 {
        let number = self.next;
        self.next += 1;
        self.views.insert(number, view);
        number
    }

    /// The number of the texture a unit is set to.
    fn unit(&mut self, ram: &Ram, state: &State, n: usize) -> u64 {
        let about = About::of(state, n);
        let epoch = self.epoch;
        let in_memory = |size: usize| {
            let mut data = vec![0; size];
            ram.read(about.address, &mut data);
            hash(&data)
        };
        if let Some(c) = self.copies.get_mut(&about.address) {
            if c.looked == epoch || in_memory(c.size) == c.hash {
                c.looked = epoch;
                return c.number;
            }
            let old = self.copies.remove(&about.address).expect("just seen");
            self.forget(old.number);
        }
        if let Some(c) = self.textures.get_mut(&about).filter(|c| c.looked == epoch) {
            return c.number;
        }
        let (data, palette) = (about.read(ram), about.palette(state));
        let hash = hash(&data) ^ hash(palette).rotate_left(1);
        if let Some(c) = self.textures.get_mut(&about).filter(|c| c.hash == hash) {
            (c.looked, c.used) = (epoch, epoch);
            return c.number;
        }
        let levels = about.unpack(&data, palette);
        let number = self.texture((about.width, about.height), &levels);
        let cached = Cached {
            number,
            hash,
            looked: epoch,
            used: epoch,
        };
        if let Some(old) = self.textures.insert(about, cached) {
            self.forget(old.number);
        }
        number
    }

    /// A texture is not used any more, but by draws that are waiting: those keep their bind groups.
    fn forget(&mut self, number: u64) {
        if self
            .batch
            .draws
            .iter()
            .any(|d| d.bound.iter().any(|b| b.0 == number))
        {
            self.flush();
        }
        self.views.remove(&number);
        self.groups
            .retain(|bound, _| bound.iter().all(|b| b.0 != number));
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

    /// Draw what was gathered.
    fn flush(&mut self) {
        self.last = None;
        let batch = std::mem::take(&mut self.batch);
        if batch.draws.is_empty() {
            return;
        }
        for d in &batch.draws {
            self.pipeline(&d.look);
        }
        let groups: Vec<_> = batch.draws.iter().map(|d| self.group(&d.bound)).collect();
        let buffer = |data: &[u8], usage| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: data.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&b, 0, data);
            b
        };
        // (Every host we know has its lowest byte first, as the GPU.)
        let vertices = buffer(
            bytemuck::cast_slice(&batch.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = buffer(
            bytemuck::cast_slice(&batch.indices),
            wgpu::BufferUsages::INDEX,
        );
        let uniforms = buffer(&batch.uniforms, wgpu::BufferUsages::UNIFORM);
        let uniforms = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniforms,
                    offset: 0,
                    size: wgpu::BufferSize::new(UNIFORMS as u64),
                }),
            }],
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
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            let steps = batch.draws.iter().zip(&groups);
            for (d, group) in steps.filter(|(d, _)| !d.indices.is_empty()) {
                pass.set_pipeline(&self.pipelines[&d.look]);
                pass.set_bind_group(0, &uniforms, &[d.uniforms]);
                pass.set_bind_group(1, group, &[]);
                let [x, y, w, h] = d.scissor;
                pass.set_scissor_rect(x, y, w, h);
                pass.draw_indexed(d.indices.clone(), 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
    }

    /// Everything about a draw but its vertices; none if nothing would be seen.
    fn step(&mut self, ram: &Ram, state: &State, flat: bool) -> Option<Step> {
        let scissor = self.scissor(state)?;
        let key = Key::of(state);
        // The textures: they may have to draw what was gathered.
        let mut bound = [(0, USUAL); 8];
        let mut scales = [[0f32; 4]; 16];
        for (stage, unit, coordinate) in key.textures() {
            if bound[unit].0 == 0 {
                bound[unit] = (self.unit(ram, state, unit), Reading::of(state, unit));
            }
            // A coordinate is in parts of the size that is set for it, which is the texture's as a rule.
            let about = About::of(state, unit);
            let size = |register: usize| ((state.bp[register] & 0xffff) + 1) as f32;
            scales[stage][0] = size(0x30 + 2 * coordinate) / about.width as f32;
            scales[stage][1] = size(0x31 + 2 * coordinate) / about.height as f32;
        }
        let (compare, bias) = (state.bp[0xf3], state.bp[0xf4]);
        let references = [compare & 0xff, compare >> 8 & 0xff, bias & 0xff_ffff, 0];
        let at = self.batch.uniforms.len();
        let uniforms = &mut self.batch.uniforms;
        uniforms.extend_from_slice(bytemuck::cast_slice(&state.colours));
        uniforms.extend_from_slice(bytemuck::cast_slice(&state.constants));
        uniforms.extend_from_slice(bytemuck::cast_slice(&scales));
        uniforms.extend_from_slice(bytemuck::cast_slice(&references));
        uniforms.resize(at + UNIFORMS, 0);
        let mode = state.bp[0x41];
        let from = self.batch.indices.len() as u32;
        Some(Step {
            look: Look {
                shader: Some(key),
                cull: if flat { 0 } else { state.bp[0] >> 14 & 3 },
                // Without blending the factors do not matter.
                blend: match mode & 3 {
                    0 => 0,
                    2 => mode & 0xf002,
                    _ => mode & 0xfe1,
                },
                depth: if state.bp[0x40] & 1 == 0 {
                    0
                } else {
                    state.bp[0x40] & 31
                },
                write: [mode & 8 != 0, mode & 16 != 0 && has_alpha(state)],
            },
            bound,
            uniforms: at as u32,
            indices: from..from,
            scissor,
        })
    }

    fn triangles(&mut self, ram: &Ram, state: &State, what: &Draw<'_>) {
        let transform = Transform::new(state);
        let first = self.batch.vertices.len() as u32;
        self.lost.clear();
        for (i, v) in vertex::read(ram, state, what).enumerate() {
            let out = match v {
                Some(v) => transform.vertex(&v),
                None => {
                    self.lost.push(i as u32);
                    Out::default()
                }
            };
            self.batch.vertices.push(out);
        }
        let (lost, indices) = (&self.lost, &mut self.batch.indices);
        triangles(what.primitive, what.count as u32, |t| {
            if lost.is_empty() || !t.iter().any(|i| lost.contains(i)) {
                indices.extend(t.map(|i| first + i));
            }
        });
    }

    fn lines(&mut self, ram: &Ram, state: &State, what: &Draw<'_>) {
        let transform = Transform::new(state);
        let read = vertex::read(ram, state, what);
        let out: Vec<Option<Out>> = read.map(|v| v.map(|v| transform.vertex(&v))).collect();
        let shift = if what.primitive == 0xb8 { 8 } else { 0 };
        let width = (state.bp[0x22] >> shift & 0xff) as f32 / 6.0;
        for [a, b] in lines(what.primitive, what.count as u32) {
            if let (Some(a), Some(b)) = (&out[a as usize], &out[b as usize]) {
                let n = self.batch.vertices.len() as u32;
                self.batch.vertices.extend(wide(a, b, width));
                self.batch.indices.extend([0, 1, 2, 2, 1, 3].map(|i| n + i));
            }
        }
    }

    /// The scissors' rectangle in the target's pixels; none if nothing is in it.
    fn scissor(&self, state: &State) -> Option<[u32; 4]> {
        let (from, to, offset) = (state.bp[0x20], state.bp[0x21], state.bp[0x59]);
        let place = |v: u32, offset: u32, most: f32| {
            (v as i32 - 2 * offset as i32).clamp(0, most as i32) as u32
        };
        let (ox, oy) = (offset & 0x3ff, offset >> 10 & 0x3ff);
        let left = place(from >> 12 & 0x7ff, ox, WIDTH);
        let top = place(from & 0x7ff, oy, HEIGHT);
        let right = place((to >> 12 & 0x7ff) + 1, ox, WIDTH);
        let low = place((to & 0x7ff) + 1, oy, HEIGHT);
        (left < right && top < low)
            .then(|| [left, top, right - left, low - top].map(|v| v * self.scale))
    }

    /// Set a part of the picture to the colour and the depth for clearing.
    fn clear(&mut self, state: &State, [x, y, w, h]: [u32; 4]) {
        let (ar, gb) = (state.bp[0x4f], state.bp[0x50]);
        let part = |v: u32| (v & 0xff) as f32 / 255.0;
        let alpha = if has_alpha(state) { part(ar >> 8) } else { 1.0 };
        let colour = [part(ar), part(gb >> 8), part(gb), alpha];
        let depth = (state.bp[0x51] & 0xff_ffff) as f32 / 16_777_215.0;
        let first = self.batch.vertices.len() as u32;
        for (cx, cy) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            let out = Out {
                position: [
                    cx as f32 / WIDTH * 2.0 - 1.0,
                    1.0 - cy as f32 / HEIGHT * 2.0,
                    depth,
                    1.0,
                ],
                colours: [colour; 2],
                coordinates: [[0.0; 3]; 8],
            };
            self.batch.vertices.push(out);
        }
        let from = self.batch.indices.len() as u32;
        self.batch
            .indices
            .extend([0, 1, 2, 2, 1, 3].map(|i| first + i));
        self.last = None;
        let mode = state.bp[0x41];
        let uniforms = self.batch.uniforms.len() as u32;
        self.batch
            .uniforms
            .resize(self.batch.uniforms.len() + UNIFORMS, 0);
        self.batch.draws.push(Step {
            look: Look {
                shader: None,
                cull: 0,
                blend: 0,
                depth: 1 | 7 << 1 | state.bp[0x40] & 16,
                write: [mode & 8 != 0, mode & 16 != 0 || !has_alpha(state)],
            },
            bound: [(0, USUAL); 8],
            uniforms,
            indices: from..from + 6,
            scissor: [0, 0, WIDTH as u32 * self.scale, HEIGHT as u32 * self.scale],
        });
    }
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

/// Whether the picture has alpha: else it is 1 everywhere.
fn has_alpha(state: &State) -> bool {
    state.bp[0x43] & 7 == 1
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

/// Give the triangles of `count` vertices to `to`, in the order the chip takes them.
fn triangles(primitive: u8, count: u32, mut to: impl FnMut([u32; 3])) {
    match primitive {
        0x80 | 0x88 => {
            for i in (0..count / 4).map(|q| 4 * q) {
                to([i, i + 1, i + 2]);
                to([i, i + 2, i + 3]);
            }
        }
        0x90 => (0..count / 3).for_each(|t| to([3 * t, 3 * t + 1, 3 * t + 2])),
        // (Every second one is turned around.)
        0x98 => {
            (0..count.saturating_sub(2)).for_each(|t| to([t, t + 1 + (t & 1), t + 2 - (t & 1)]))
        }
        0xa0 => (0..count.saturating_sub(2)).for_each(|t| to([0, t + 1, t + 2])),
        _ => {}
    }
}

/// The lines, or points as lines without length.
fn lines(primitive: u8, count: u32) -> Vec<[u32; 2]> {
    match primitive {
        0xa8 => (0..count / 2).map(|l| [2 * l, 2 * l + 1]).collect(),
        0xb0 => (1..count).map(|l| [l - 1, l]).collect(),
        0xb8 => (0..count).map(|p| [p, p]).collect(),
        _ => Vec::new(),
    }
}

/// A line as four corners, so wide in pixels.
fn wide(a: &Out, b: &Out, width: f32) -> [Out; 4] {
    let pixel = |o: &Out| {
        let w = if o.position[3] == 0.0 {
            1.0
        } else {
            o.position[3]
        };
        [
            o.position[0] / w * WIDTH / 2.0,
            o.position[1] / w * HEIGHT / 2.0,
        ]
    };
    let (p, q) = (pixel(a), pixel(b));
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let length = (dx * dx + dy * dy).sqrt();
    // A point is a square.
    let (along, ahead) = if length > 0.0 {
        ([dx / length * width / 2.0, dy / length * width / 2.0], 0.0)
    } else {
        ([width / 2.0, 0.0], 1.0)
    };
    let moved = |o: &Out, end: f32, side: f32| {
        let x = along[0] * end * ahead - along[1] * side;
        let y = along[1] * end * ahead + along[0] * side;
        let mut o = *o;
        o.position[0] += x / (WIDTH / 2.0) * o.position[3];
        o.position[1] += y / (HEIGHT / 2.0) * o.position[3];
        o
    };
    [
        moved(a, -1.0, 1.0),
        moved(a, -1.0, -1.0),
        moved(b, 1.0, 1.0),
        moved(b, 1.0, -1.0),
    ]
}

impl Drawer for Renderer {
    fn draw(&mut self, ram: &Ram, state: &State, what: Draw<'_>) {
        let flat = what.primitive >= 0xa8;
        let cull = state.bp[0] >> 14 & 3;
        if cull == 3 && !flat || self.screens.ignored() {
            return;
        }
        let now = Last {
            version: state.version,
            epoch: self.epoch,
            flat,
        };
        if self.last != Some(now) {
            let Some(step) = self.step(ram, state, flat) else {
                return;
            };
            self.batch.draws.push(step);
            self.last = Some(now);
        }
        if flat {
            self.lines(ram, state, &what);
        } else {
            self.triangles(ram, state, &what);
        }
        let last = self
            .batch
            .draws
            .last_mut()
            .expect("just pushed, or there already");
        last.indices.end = self.batch.indices.len() as u32;
    }

    fn copy(&mut self, ram: &Ram, state: &State, control: u32) {
        self.flush();
        if self.screens.ignored() {
            return;
        }
        let (corner, size) = (state.bp[0x49], state.bp[0x4a]);
        let (x, y) = (corner & 0x3ff, corner >> 10 & 0x3ff);
        let (w, h) = ((size & 0x3ff) + 1, (size >> 10 & 0x3ff) + 1);
        let address = gx::address(state.bp[0x4b]);
        let shown = control & 1 << 14 != 0;
        let (width, height, how) = if shown {
            // Lines may be added on the way to the screen.
            let lines = state.bp[0x4e] & 0x1ff;
            (w, (h * 256).checked_div(lines).unwrap_or(h), 1)
        } else {
            let half = if control & 1 << 9 != 0 { 2 } else { 1 };
            let format = control >> 4 & 7 | control & 8;
            (
                (w / half).max(1),
                (h / half).max(1),
                becomes(format, control & 1 << 15 != 0),
            )
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("a copy"),
            size: extent(width * self.scale, height * self.scale),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOUR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let part = [
            x as f32 / WIDTH,
            y as f32 / HEIGHT,
            w as f32 / WIDTH,
            h as f32 / HEIGHT,
        ];
        self.copier
            .copy(&self.device, &self.queue, &self.target, &view, part, how);
        if shown {
            self.screens.put(address, Screen { texture });
            self.epoch += 1;
            self.tidy();
        } else {
            let format = control >> 4 & 7 | control & 8;
            // The formats that are only copied to are read as the one of their size.
            let about = About {
                address,
                width,
                height,
                format: match format {
                    7..=10 => 1,
                    11 | 12 => 3,
                    f => f,
                },
                levels: 1,
                palette: (0, 0),
            };
            let data = about.read(ram);
            let number = self.keep(view);
            let copied = Copied {
                number,
                size: data.len(),
                hash: hash(&data),
                looked: self.epoch,
            };
            if let Some(old) = self.copies.insert(address, copied) {
                self.forget(old.number);
            }
        }
        if control & 1 << 11 != 0 {
            self.clear(state, [x, y, w, h]);
        }
    }

    fn changed(&mut self) {
        self.epoch += 1;
    }
}

impl Renderer {
    /// Give up textures that were not used for long.
    fn tidy(&mut self) {
        const LONG: u64 = 2_000;
        let epoch = self.epoch;
        let old: Vec<About> = self
            .textures
            .iter()
            .filter(|(_, c)| c.used + LONG < epoch)
            .map(|(a, _)| *a)
            .collect();
        for a in old {
            let c = self.textures.remove(&a).expect("just seen");
            self.forget(c.number);
        }
    }
}

/// What a copy to a texture format makes of the colours, as copy.wgsl numbers it.
fn becomes(format: u32, intensity: bool) -> u32 {
    match (format, intensity) {
        (0 | 1, true) => 2,
        (2 | 3, true) => 3,
        (0 | 1 | 8, _) => 4,
        (2 | 3, _) => 5,
        (4, _) => 1,
        (7, _) => 6,
        (9, _) => 7,
        (10, _) => 8,
        (11, _) => 9,
        (12, _) => 10,
        _ => 0,
    }
}

impl Copier {
    fn new(device: &wgpu::Device) -> Copier {
        let module = device.create_shader_module(wgpu::include_wgsl!("copy.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                entry_point: Some("colour"),
                compilation_options: Default::default(),
                targets: &[Some(COLOUR.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Copier { pipeline, sampler }
    }

    fn copy(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        from: &wgpu::TextureView,
        to: &wgpu::TextureView,
        part: [f32; 4],
        how: u32,
    ) {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let numbers = part.map(f32::to_bits).into_iter().chain([how, 0, 0, 0]);
        let bytes: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
        queue.write_buffer(&uniforms, 0, &bytes);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, uniforms.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(from)),
                entry(2, wgpu::BindingResource::Sampler(&self.sampler)),
            ],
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..4, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_of_strips_and_quads() {
        let all = |primitive, count| {
            let mut out = Vec::new();
            triangles(primitive, count, |t| out.push(t));
            out
        };
        assert_eq!(all(0x98, 5), [[0, 1, 2], [1, 3, 2], [2, 3, 4]]);
        assert_eq!(all(0x80, 4), [[0, 1, 2], [0, 2, 3]]);
        assert_eq!(all(0xa0, 4), [[0, 1, 2], [0, 2, 3]]);
        assert_eq!(all(0x98, 2).len(), 0);
        assert_eq!(lines(0xb0, 3), [[0, 1], [1, 2]]);
    }
}
