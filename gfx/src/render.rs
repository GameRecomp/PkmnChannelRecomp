// SPDX-License-Identifier: MIT
//! Draws with wgpu what the commands say.
//!
//! The console draws into a picture of its own, 640 by 528, and copies parts of it to textures and to the screen's
//! picture. So does this: draws are gathered until a copy, then they are one render pass. The copies stay on the
//! GPU; the console's memory gets only those the game seems to look at itself.
//!
//! [`Renderer`] is the part on the game's thread: it reads what the draws need out of the console's memory, at the time the
//! chip would. What it made of it goes to a thread of its own, the [`Painter`]'s, which alone talks to the GPU.

use crate::batch::Batch;
use crate::hand::{Hand, Texture};
use crate::paint::{Look, Order, Painter, Part, Step, UNIFORMS};
use crate::quick::Map;
use crate::tev::Key;
use crate::texture::{smaller, About, Reading};
use crate::transform::{Matrices, Out, Settings, Transform, HEIGHT, WIDTH};
use crate::vertex;
use crate::wide::{self, Fit};
use crate::wire::Writer;
use rc_hw::gx::{self, Draw, Drawer, State};
use rc_runtime::Ram;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

/// A picture's pixels.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What is on the screen, for who shows it. The painter puts a picture here when it is painted and its field has come,
/// in this order: whoever asked by the address alone got the picture that was there before.
#[derive(Clone, Default)]
pub struct Screens(Arc<Mutex<Showing>>, Arc<AtomicBool>, Arc<Wanted>);

/// What makes pictures finer than the console's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refined {
    pub anisotropic: bool,
    pub edges: bool,
}

/// How the next pictures are to be drawn.
#[derive(Default)]
struct Wanted {
    /// The number's bits; 0 before somebody has said it.
    wider: AtomicU32,
    /// The numbers' bits, as below.
    scale: [AtomicU32; 2],
    whole: AtomicBool,
    smooth: AtomicBool,
    /// No anisotropic filtering (it is on unless said otherwise), and edges made smooth.
    rough: AtomicBool,
    edges: AtomicBool,
    skip: AtomicU32,
}

#[derive(Default)]
struct Showing {
    /// What the console's screen shows, and whether it is another since somebody took it.
    now: Option<wgpu::Texture>,
    new: bool,
    /// None is left out: they are taken one after the other ([`Screens::in_turn`]).
    in_turn: bool,
    waiting: VecDeque<wgpu::Texture>,
    /// What was taken last: it must not be drawn over.
    taken: Option<wgpu::Texture>,
}

impl Screens {
    /// Nobody looks for now: nothing needs to be drawn. (The game draws every picture anew.)
    pub fn ignore(&self, on: bool) {
        self.1.store(on, Ordering::Relaxed);
    }

    fn ignored(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    /// The game's cameras see a picture that is so many times wider than the console's: it gets as many more pixels.
    pub fn widen(&self, wider: f32) {
        self.2.wider.store(wider.to_bits(), Ordering::Relaxed);
    }

    pub fn wider(&self) -> f32 {
        f32::from_bits(self.2.wider.load(Ordering::Relaxed)).max(1.0)
    }

    /// So many pixels for one of the console's, across and down, and whether textures get smaller levels of ours.
    pub fn draw_as(&self, scale: [f32; 2], smooth: bool) {
        for (to, n) in self.2.scale.iter().zip(scale) {
            to.store(n.to_bits(), Ordering::Relaxed);
        }
        self.2.smooth.store(smooth, Ordering::Relaxed);
    }

    /// Textures seen from the side are filtered anisotropically; edges are made smooth (MSAA), if the GPU can.
    pub fn refine(&self, anisotropic: bool, edges: bool) {
        self.2.rough.store(!anisotropic, Ordering::Relaxed);
        self.2.edges.store(edges, Ordering::Relaxed);
    }

    pub fn refined(&self) -> Refined {
        Refined {
            anisotropic: !self.2.rough.load(Ordering::Relaxed),
            edges: self.2.edges.load(Ordering::Relaxed),
        }
    }

    /// So many pictures are left out after each that is drawn, from the next one on: for who is too slow for all of them.
    /// (The game draws every picture anew.)
    pub fn skip(&self, pictures: u32) {
        self.2.skip.store(pictures, Ordering::Relaxed);
    }

    /// The game reads its pictures back and draws with them: with whole numbers of pixels they stay sharp.
    pub fn whole(&self, on: bool) {
        self.2.whole.store(on, Ordering::Relaxed);
    }

    /// As [`Screens::draw_as`] was told, whatever is done of it now.
    pub fn drawn_as(&self) -> ([f32; 2], bool) {
        let scale = [0, 1].map(|i| f32::from_bits(self.2.scale[i].load(Ordering::Relaxed)));
        (scale, self.2.smooth.load(Ordering::Relaxed))
    }

    fn wanted(&self) -> ([f32; 2], bool) {
        let (scale, smooth) = self.drawn_as();
        let scale = if self.2.whole.load(Ordering::Relaxed) {
            [scale[0].max(scale[1]).ceil(); 2]
        } else {
            scale
        };
        (scale, smooth)
    }

    fn showing(&self) -> MutexGuard<'_, Showing> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pictures come now a little early and now a little late, but whoever shows them takes one each time: from now on one
    /// that has come too early waits, and is there when the next one is late.
    pub fn in_turn(&self) {
        self.showing().in_turn = true;
    }

    /// Whether there is a picture nobody has taken.
    pub fn is_new(&self) -> bool {
        self.showing().new
    }

    /// What is on the screen now. It stays as it is until the next one is taken.
    pub fn take(&self) -> Option<wgpu::Texture> {
        let mut s = self.showing();
        if let Some(next) = s.waiting.pop_front() {
            s.now = Some(next);
        }
        s.new = !s.waiting.is_empty();
        s.taken = s.now.clone();
        s.taken.clone()
    }

    pub(crate) fn put(&self, picture: wgpu::Texture) {
        /// More than that is too late for what the player does.
        const MOST: usize = 2;
        let mut s = self.showing();
        if s.in_turn {
            if s.waiting.len() == MOST {
                s.waiting.pop_front();
            }
            s.waiting.push_back(picture);
        } else {
            s.now = Some(picture);
        }
        s.new = true;
    }

    /// Whether a picture may be drawn over.
    pub(crate) fn is_free(&self, picture: &wgpu::Texture) -> bool {
        let s = self.showing();
        let shown = [&s.now, &s.taken].map(|t| t.as_ref() == Some(picture));
        shown == [false; 2] && !s.waiting.contains(picture)
    }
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
    /// It has smaller levels of ours.
    ours: bool,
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
    /// What it is in memory, as long as nothing was drawn with it.
    unseen: Option<(About, u32)>,
}

/// A copy that is on its way to the console's memory.
struct Awaited {
    address: u32,
    about: About,
    /// From one row to the next.
    stride: u32,
    from: Receiver<Vec<u8>>,
}

pub struct Renderer {
    refined: Refined,
    /// Textures get smaller levels the game does not have.
    smooth: bool,
    /// How many pixels are drawn for one of the console's, each way; in a wide picture there are more from side to side.
    scale: [f32; 2],
    wider: f32,
    screens: Screens,
    hand: Hand,
    batch: Batch,
    /// What the last draw was made with: the next one often is the same.
    last: Option<Last>,
    /// The vertices without a position of the draw that is made.
    lost: Vec<u32>,
    next: u64,
    textures: Map<About, Cached>,
    copies: Map<u32, Copied>,
    /// The pictures shown so far, and at which of them nothing had been drawn with the copy at an address.
    pictures: u64,
    unseen: Map<u32, u64>,
    awaited: Vec<Awaited>,
    /// Counted up whenever textures in memory may have changed.
    epoch: u64,
    /// The addresses the screen's pictures were copied to since they were shown last.
    fresh: Vec<u32>,
    /// Where there is an older picture than the game's, as that was left out.
    stale: Vec<u32>,
    /// What the screen shows.
    shown: u32,
    /// So many pictures are left out from here on.
    skips: u32,
    painter: Way,
    /// From it: batches that are painted, whose memory is used again.
    done: Receiver<Box<Batch>>,
    /// How many batches it has.
    ahead: usize,
    spare: Vec<Batch>,
}

/// To the painter.
enum Way {
    /// On a thread of its own; its orders are none once this is dropped.
    Thread(Option<Sender<Order>>, Option<JoinHandle<()>>),
    /// Somewhere else, where it is told by bytes.
    Post(Post, Sender<Box<Batch>>),
}

/// The way to a painter that shares no memory with the game ([`crate::Away`]).
#[derive(Clone)]
pub struct Post(Arc<Posted>);

struct Posted {
    way: Mutex<(Writer, Takes)>,
    /// The pictures that were ordered, and those that are done.
    ordered: AtomicU32,
    done: AtomicU32,
    /// Who waits for a texture's pixels, by the number of the question.
    asked: Mutex<Vec<(u32, Sender<Vec<u8>>)>>,
}

/// Takes the orders away.
type Takes = Box<dyn FnMut(Vec<u32>) + Send>;

impl Post {
    pub fn new(send: Takes) -> Post {
        Post(Arc::new(Posted {
            way: Mutex::new((Writer::default(), send)),
            ordered: AtomicU32::new(0),
            done: AtomicU32::new(0),
            asked: Mutex::default(),
        }))
    }

    fn asked(&self) -> MutexGuard<'_, Vec<(u32, Sender<Vec<u8>>)>> {
        self.0.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The painter has done so many pictures by now.
    pub fn done(&self, pictures: u32) {
        self.0.done.store(pictures, Ordering::Relaxed);
    }

    /// It has read the pixels of a texture, as it was asked.
    pub fn answer(&self, question: u32, pixels: Vec<u8>) {
        let mut asked = self.asked();
        if let Some(i) = asked.iter().position(|a| a.0 == question) {
            // (Nobody may want them any more.)
            let _ = asked.swap_remove(i).1.send(pixels);
        }
    }

    fn behind(&self) -> u32 {
        let [ordered, done] = [&self.0.ordered, &self.0.done].map(|n| n.load(Ordering::Relaxed));
        ordered.wrapping_sub(done)
    }

    fn order(&self, order: &Order) {
        /// Numbers. More than that is not gathered.
        const MANY: usize = 1 << 20;
        let mut way = self.0.way.lock().unwrap_or_else(PoisonError::into_inner);
        let (writer, send) = &mut *way;
        let question = writer.order(order);
        if let (Some(question), Order::Read { to, .. }) = (question, order) {
            self.asked().push((question, to.clone()));
        }
        let shown = matches!(order, Order::Show { .. });
        self.0.ordered.fetch_add(shown.into(), Ordering::Relaxed);
        // (As seldom as can be: each time costs a browser a millisecond, however little it is.)
        let now = matches!(order, Order::Field(_) | Order::Read { .. });
        if now || writer.size() > MANY {
            send(writer.take());
        }
    }
}

impl Way {
    fn order(&self, order: Order) {
        let done = match self {
            Way::Thread(orders, _) => {
                let orders = orders.as_ref().expect("only dropping takes it");
                orders.send(order).is_ok()
            }
            Way::Post(post, finished) => {
                post.order(&order);
                match order {
                    Order::Draw(mut batch) => {
                        batch.clear();
                        finished.send(batch).is_ok()
                    }
                    _ => true,
                }
            }
        };
        assert!(done, "the painter has stopped");
    }
}

/// Runs what is given to it, which gives the GPU work: for a device that others must be able to bring to rest.
pub type Work = Box<dyn Fn(&mut dyn FnMut()) + Send>;

/// So many batches may wait for the painter: about two pictures'.
const AHEAD: usize = 4;

/// So many pictures a painter elsewhere may have before it.
const FAR: u32 = 2;

/// A copy that comes again before so many pictures comes often.
const OFTEN: u64 = 8;

/// A number for some bytes.
fn hash(data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let h = words
        .iter()
        .fold(data.len() as u64, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| mix(h, b.into()))
}

pub(crate) const USUAL: Reading = Reading {
    wrap: [0; 2],
    smooth: false,
    smooth_small: false,
    levels: false,
    smooth_levels: false,
    ours: false,
};

impl Renderer {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        scale: [f32; 2],
        smooth: bool,
        screens: Screens,
        hand: Hand,
        work: Work,
    ) -> Renderer {
        let wider = screens.wider();
        screens.draw_as(scale, smooth);
        let (finished, done) = channel();
        let shown = screens.clone();
        let size = extent(scale, wider);
        let (orders, to_do) = channel::<Order>();
        let paint = move || {
            let mut painter = Painter::new(device, queue, size, shown);
            for order in to_do {
                let (mut order, mut done) = (Some(order), None);
                work(&mut || done = order.take().and_then(|o| painter.follow(o)));
                if let Some(batch) = done {
                    // (Nobody wants it any more if the renderer is gone.)
                    let _ = finished.send(batch);
                }
            }
        };
        let painter = Way::Thread(Some(orders), Some(std::thread::spawn(paint)));
        Renderer::on(painter, done, (scale, wider, smooth), screens, hand)
    }

    /// One whose painter is elsewhere. How it is to draw is what `screens` say.
    pub fn posting(post: Post, screens: Screens, hand: Hand) -> Renderer {
        let (finished, done) = channel();
        let ((scale, smooth), wider) = (screens.wanted(), screens.wider());
        let how = (scale, wider, smooth);
        let painter = Way::Post(post, finished);
        painter.order(Order::Wider(wider));
        painter.order(Order::Size(extent(scale, wider)));
        Renderer::on(painter, done, how, screens, hand)
    }

    fn on(
        painter: Way,
        done: Receiver<Box<Batch>>,
        (scale, wider, smooth): ([f32; 2], f32, bool),
        screens: Screens,
        hand: Hand,
    ) -> Renderer {
        let refined = screens.refined();
        painter.order(Order::Refine(refined));
        Renderer {
            refined,
            smooth,
            scale,
            wider,
            screens,
            hand,
            batch: Batch::default(),
            last: None,
            lost: Vec::new(),
            // (0 is the painter's: white.)
            next: 1,
            textures: Map::default(),
            copies: Map::default(),
            pictures: 0,
            unseen: Map::default(),
            awaited: Vec::new(),
            epoch: 0,
            fresh: Vec::new(),
            stale: Vec::new(),
            shown: 0,
            skips: 0,
            painter,
            done,
            ahead: 0,
            spare: Vec::new(),
        }
    }

    fn order(&self, order: Order) {
        self.painter.order(order);
    }

    /// Wait until the painter has no more than `left` batches.
    fn wait(&mut self, left: usize) {
        while self.ahead > left {
            let Ok(batch) = self.done.recv() else {
                panic!("the painter has stopped");
            };
            self.ahead -= 1;
            self.spare.push(*batch);
        }
    }

    fn texture(&mut self, size: (u32, u32), levels: Vec<Vec<u8>>) -> u64 {
        let number = self.number();
        self.order(Order::Texture {
            number,
            size,
            levels,
        });
        number
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Give away what was gathered.
    fn flush(&mut self) {
        self.last = None;
        if self.batch.draws.is_empty() {
            return;
        }
        while let Ok(batch) = self.done.try_recv() {
            self.ahead -= 1;
            self.spare.push(*batch);
        }
        self.wait(AHEAD - 1);
        // (Its memory is as large as it was needed before: growing it anew each time took longer than all else.)
        let empty = self.spare.pop().unwrap_or_default();
        let batch = std::mem::replace(&mut self.batch, empty);
        self.order(Order::Draw(Box::new(batch)));
        self.ahead += 1;
    }

    /// The number of the texture a unit is set to, and how it is read.
    fn unit(&mut self, ram: &Ram, state: &State, n: usize) -> (u64, Reading) {
        let reading = Reading::of(state, n);
        let with_ours = |ours: bool| Reading {
            levels: reading.levels || ours,
            smooth_levels: reading.smooth_levels || ours,
            ours,
            ..reading
        };
        let about = About::of(state, n);
        let epoch = self.epoch;
        let in_memory = |size: usize| {
            let mut data = vec![0; size];
            ram.read(about.address, &mut data);
            hash(&data)
        };
        if let Some(c) = self.copies.get_mut(&about.address) {
            if c.looked == epoch || in_memory(c.size) == c.hash {
                (c.looked, c.unseen) = (epoch, None);
                return (c.number, reading);
            }
            let old = self.copies.remove(&about.address).expect("just seen");
            self.forget(old.number);
        }
        if let Some(c) = self.textures.get_mut(&about).filter(|c| c.looked == epoch) {
            return (c.number, with_ours(c.ours));
        }
        let (data, palette) = (about.read(ram), about.palette(state));
        let hash = hash(&data) ^ hash(palette).rotate_left(1);
        if let Some(c) = self.textures.get_mut(&about).filter(|c| c.hash == hash) {
            (c.looked, c.used) = (epoch, epoch);
            return (c.number, with_ours(c.ours));
        }
        let mut levels = about.unpack(&data, palette);
        // (Not for the videos' pictures, which are new each time and never seen small.)
        let pixels = about.width * about.height;
        let ours = self.smooth
            && about.levels == 1
            && reading.smooth_small
            && (64..=1 << 18).contains(&pixels);
        if ours {
            // (In the two formats of intensity alone that is the alpha too.)
            let first = levels.pop().expect("one level");
            levels = smaller((about.width, about.height), first, about.format > 1);
        }
        let number = self.texture((about.width, about.height), levels);
        let cached = Cached {
            number,
            ours,
            hash,
            looked: epoch,
            used: epoch,
        };
        if let Some(old) = self.textures.insert(about, cached) {
            self.forget(old.number);
        }
        (number, with_ours(ours))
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
        self.order(Order::Forget(number));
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
                bound[unit] = self.unit(ram, state, unit);
            }
            // A coordinate is in parts of the size that is set for it, which is the texture's as a rule.
            let about = About::of(state, unit);
            let [width, height] = coordinate_size(state, coordinate);
            scales[stage][0] = width / about.width as f32;
            scales[stage][1] = height / about.height as f32;
            // (Ours a little later than usual: sharp is nearer to the original.)
            scales[stage][2] = if bound[unit].1.ours { -0.5 } else { 0.0 };
        }
        let mut movers = [[0f32; 4]; 4];
        for (i, (unit, coordinate, smaller)) in key.movers().enumerate() {
            if bound[unit].0 == 0 {
                bound[unit] = self.unit(ram, state, unit);
            }
            let about = About::of(state, unit);
            let size = coordinate_size(state, coordinate);
            for (k, texels) in [about.width, about.height].into_iter().enumerate() {
                movers[i][k] = size[k] / texels as f32 / (1u32 << smaller[k]) as f32;
            }
        }
        let sizes: [[f32; 4]; 8] = std::array::from_fn(|c| {
            let [w, h] = coordinate_size(state, c);
            [w, h, 0.0, 0.0]
        });
        let (compare, bias) = (state.bp[0xf3], state.bp[0xf4]);
        let references = [compare & 0xff, compare >> 8 & 0xff, bias & 0xff_ffff, 0];
        let at = self.batch.uniforms.len();
        let uniforms = &mut self.batch.uniforms;
        uniforms.extend_from_slice(bytemuck::cast_slice(&state.colours));
        uniforms.extend_from_slice(bytemuck::cast_slice(&state.constants));
        uniforms.extend_from_slice(bytemuck::cast_slice(&scales));
        uniforms.extend_from_slice(bytemuck::cast_slice(&references));
        uniforms.extend_from_slice(bytemuck::cast_slice(&sizes));
        uniforms.extend_from_slice(bytemuck::cast_slice(&movers));
        uniforms.extend_from_slice(bytemuck::cast_slice(&matrices(state)));
        let (whole, parts) = fog(state);
        uniforms.extend_from_slice(bytemuck::cast_slice(&whole));
        uniforms.extend_from_slice(bytemuck::cast_slice(&parts));
        debug_assert!(uniforms.len() <= at + UNIFORMS);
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

    /// Whether a draw is of the game's hand, and left out.
    fn is_hand(&self, ram: &Ram, state: &State, what: &Draw<'_>) -> bool {
        let mut all = Vec::new();
        triangles(what.primitive, what.count as u32, |t| all.push(t));
        let about = About {
            levels: 1,
            ..About::of(state, 0)
        };
        if !Hand::may_have(about.size(0)) {
            return false;
        }
        let Some(vertices) = vertex::read(ram, state, what).collect::<Option<Vec<_>>>() else {
            return false;
        };
        let (data, palette) = (about.read(ram), about.palette(state));
        let texture = Texture {
            about: &about,
            data: &data,
            palette,
            hash: hash(&data) ^ hash(palette).rotate_left(1),
        };
        self.hand.take(state, &vertices, &all, texture)
    }

    fn triangles(&mut self, ram: &Ram, state: &State, what: &Draw<'_>) {
        self.lost.clear();
        let vertices = vertex::read(ram, state, what);
        let first = self.batch.read(state, vertices, &mut self.lost);
        self.indices(what, first);
    }

    /// The triangles of vertices that begin with this one, without those that were lost.
    fn indices(&mut self, what: &Draw<'_>, first: u32) {
        let (lost, indices) = (&self.lost, &mut self.batch.indices);
        triangles(what.primitive, what.count as u32, |t| {
            if lost.is_empty() || !t.iter().any(|i| lost.contains(i)) {
                indices.extend(t.map(|i| first + i));
            }
        });
    }

    /// The same, but fitted into a wide picture.
    fn fitted(&mut self, ram: &Ram, state: &State, what: &Draw<'_>, fit: Fit) {
        let (matrices, settings) = (Matrices::of(state), Settings::of(state));
        let transform = Transform::new(&matrices, &settings);
        self.lost.clear();
        let rows = wide::rows(state);
        let mut out = Vec::with_capacity(what.count);
        for (i, v) in vertex::read(ram, state, what).enumerate() {
            out.push(match v {
                Some(v) => {
                    let mut o = transform.vertex(&v);
                    fit.apply(&mut o, wide::middle(state, v.matrix), rows, self.wider);
                    o
                }
                None => {
                    self.lost.push(i as u32);
                    Out::default()
                }
            });
        }
        let first = self.batch.put(&out);
        self.indices(what, first);
    }

    fn lines(&mut self, ram: &Ram, state: &State, what: &Draw<'_>) {
        let (matrices, settings) = (Matrices::of(state), Settings::of(state));
        let transform = Transform::new(&matrices, &settings);
        let read = vertex::read(ram, state, what);
        let out: Vec<Option<Out>> = read.map(|v| v.map(|v| transform.vertex(&v))).collect();
        let shift = if what.primitive == 0xb8 { 8 } else { 0 };
        let width = (state.bp[0x22] >> shift & 0xff) as f32 / 6.0;
        // (As thick from side to side as from top to bottom.)
        let across = WIDTH * self.wider;
        for [a, b] in lines(what.primitive, what.count as u32) {
            if let (Some(a), Some(b)) = (&out[a as usize], &out[b as usize]) {
                let n = self.batch.put(&thick(a, b, width, across));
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
        (left < right && top < low).then(|| {
            let (from, to) = (self.across(left), self.across(right));
            let (top, low) = (self.down(top), self.down(low));
            [from, top, to - from, low - top]
        })
    }

    /// So many of the console's pixels from side to side in the target's.
    fn across(&self, pixels: u32) -> u32 {
        (pixels as f32 * self.wider * self.scale[0]).round() as u32
    }

    fn down(&self, pixels: u32) -> u32 {
        (pixels as f32 * self.scale[1]).round() as u32
    }

    /// Set a part of the picture to the colour and the depth for clearing.
    fn clear(&mut self, state: &State, [x, y, w, h]: [u32; 4]) {
        let (ar, gb) = (state.bp[0x4f], state.bp[0x50]);
        let part = |v: u32| (v & 0xff) as f32 / 255.0;
        let alpha = if has_alpha(state) { part(ar >> 8) } else { 1.0 };
        let colour = [part(ar), part(gb >> 8), part(gb), alpha];
        let depth = (state.bp[0x51] & 0xff_ffff) as f32 / 16_777_215.0;
        let mode = state.bp[0x41];
        let look = Look {
            shader: None,
            cull: 0,
            blend: 0,
            depth: 1 | 7 << 1 | state.bp[0x40] & 16,
            write: [mode & 8 != 0, mode & 16 != 0 || !has_alpha(state)],
        };
        self.plain(look, colour, depth, [x, y, w, h]);
    }

    /// A rectangle of one colour, in the console's pixels.
    fn plain(&mut self, look: Look, colour: [f32; 4], depth: f32, [x, y, w, h]: [u32; 4]) {
        // (A pixel larger all around: the scissors say where it ends.)
        let [x0, y0, x1, y1] = [
            x as f32 - 1.0,
            y as f32 - 1.0,
            (x + w) as f32 + 1.0,
            (y + h) as f32 + 1.0,
        ];
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(cx, cy)| Out {
            position: [cx / WIDTH * 2.0 - 1.0, 1.0 - cy / HEIGHT * 2.0, depth, 1.0],
            colours: [colour; 2],
            coordinates: [[0.0; 3]; 8],
        });
        let first = self.batch.put(&corners);
        let from = self.batch.indices.len() as u32;
        self.batch
            .indices
            .extend([0, 1, 2, 2, 1, 3].map(|i| first + i));
        self.last = None;
        let [width, height] = target_size(extent(self.scale, self.wider));
        let uniforms = self.batch.uniforms.len() as u32;
        self.batch
            .uniforms
            .resize(self.batch.uniforms.len() + UNIFORMS, 0);
        self.batch.draws.push(Step {
            look,
            bound: [(0, USUAL); 8],
            uniforms,
            indices: from..from + 6,
            // Its sides where the scissors' and the copies' are: rarely whole pixels are else divided otherwise.
            scissor: {
                let (left, right) = (self.across(x).min(width), self.across(x + w).min(width));
                let (top, low) = (self.down(y).min(height), self.down(y + h).min(height));
                [left, top, right - left, low - top]
            },
        });
    }
}

/// The width and the height in pixels of what is drawn: rarely whole numbers.
fn extent(scale: [f32; 2], wider: f32) -> [f32; 2] {
    [WIDTH * wider * scale[0], HEIGHT * scale[1]]
}

/// The target's, where there is room for that.
pub(crate) fn target_size(extent: [f32; 2]) -> [u32; 2] {
    extent.map(|v| (v - 0.01).ceil() as u32)
}

/// The size in texels that is set for a texture coordinate.
fn coordinate_size(state: &State, n: usize) -> [f32; 2] {
    [0x30, 0x31].map(|r| ((state.bp[r + 2 * n] & 0xffff) + 1) as f32)
}

/// The three matrices for moving coordinates: two lines of three numbers with 10 bits behind the point, each in
/// columns over three registers, and two bits in each for a power of two.
fn matrices(state: &State) -> [[i32; 4]; 6] {
    std::array::from_fn(|line| {
        let r: [u32; 3] = std::array::from_fn(|c| state.bp[6 + 3 * (line / 2) + c]);
        let power = r.iter().rev().fold(0, |p, r| p << 2 | r >> 22 & 3);
        let part = |r: u32| (r >> (11 * (line & 1)) << 21) as i32 >> 21;
        [part(r[0]), part(r[1]), part(r[2]), 17 - power as i32]
    })
}

/// The fog's registers: its colour and how depth is changed, what is divided by that and where it begins.
fn fog(state: &State) -> ([[i32; 4]; 2], [f32; 4]) {
    let bp = &state.bp;
    let colour = [16, 8, 0].map(|s| (bp[0xf2] >> s & 0xff) as i32);
    // (A float of 20 bits: the lower ones of the fraction are left out.)
    let float = |r: u32| f32::from_bits((r >> 19 & 1) << 31 | (r & 0x7_ffff) << 12);
    (
        [
            [colour[0], colour[1], colour[2], 0],
            [(bp[0xef] & 0xff_ffff) as i32, (bp[0xf0] & 31) as i32, 0, 0],
        ],
        [float(bp[0xee]), float(bp[0xf1]), 0.0, 0.0],
    )
}

/// Whether the picture has alpha: else it is 1 everywhere.
fn has_alpha(state: &State) -> bool {
    state.bp[0x43] & 7 == 1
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

/// A line as four corners, so wide in pixels, of which there are `across` from side to side.
fn thick(a: &Out, b: &Out, width: f32, across: f32) -> [Out; 4] {
    let pixel = |o: &Out| {
        let w = if o.position[3] == 0.0 {
            1.0
        } else {
            o.position[3]
        };
        [
            o.position[0] / w * across / 2.0,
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
        o.position[0] += x / (across / 2.0) * o.position[3];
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

impl Renderer {
    /// The next picture begins: what is wanted now is done from here on.
    fn begin(&mut self) {
        let refined = self.screens.refined();
        if refined != self.refined {
            self.refined = refined;
            self.order(Order::Refine(refined));
        }
        let ((scale, smooth), wider) = (self.screens.wanted(), self.screens.wider());
        if (self.scale, self.wider) != (scale, wider) {
            if let (Way::Post(..), true) = (&self.painter, self.wider != wider) {
                self.order(Order::Wider(wider));
            }
            (self.scale, self.wider) = (scale, wider);
            self.order(Order::Size(extent(scale, wider)));
        }
        if self.smooth != smooth {
            self.smooth = smooth;
            for old in std::mem::take(&mut self.textures).into_values() {
                self.forget(old.number);
            }
        }
    }
}

impl Drawer for Renderer {
    fn draw(&mut self, ram: &Ram, state: &State, what: Draw<'_>) {
        let flat = what.primitive >= 0xa8;
        let cull = state.bp[0] >> 14 & 3;
        // (A picture that is left out is drawn all the same, but not painted: the game may copy a part of it to a
        // texture, which it keeps.)
        if cull == 3 && !flat || self.screens.ignored() {
            return;
        }
        if !flat && self.hand.may_be(state, what.count) && self.is_hand(ram, state, &what) {
            return;
        }
        // (What is to cover the picture is a little too small for that everywhere.)
        let fit = Fit::of(state).filter(|f| self.wider > 1.0 || *f == Fit::Across);
        if fit == Some(Fit::Film) {
            let look = Look {
                shader: None,
                cull: 0,
                blend: 0,
                depth: 0,
                write: [true, false],
            };
            let whole = [0, 0, WIDTH as u32, HEIGHT as u32];
            self.plain(look, [0.0, 0.0, 0.0, 1.0], 0.0, whole);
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
        } else if let Some(fit) = fit {
            self.fitted(ram, state, &what, fit);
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
        if self.screens.ignored() {
            return;
        }
        let shown = control & 1 << 14 != 0;
        if self.skips > 0 && shown {
            // What was drawn since the last copy is seen by nobody.
            self.batch.clear();
            self.last = None;
            self.skips -= 1;
            let address = gx::address(state.bp[0x4b]);
            self.fresh.retain(|&a| a != address);
            if !self.stale.contains(&address) {
                self.stale.push(address);
            }
            let corner = state.bp[0x49];
            let size = state.bp[0x4a];
            if control & 1 << 11 != 0 {
                let (x, y) = (corner & 0x3ff, corner >> 10 & 0x3ff);
                let (w, h) = ((size & 0x3ff) + 1, (size >> 10 & 0x3ff) + 1);
                self.clear(state, [x, y, w, h]);
            }
            self.begin();
            return;
        }
        self.flush();
        if shown {
            self.skips = self.screens.2.skip.load(Ordering::Relaxed);
            // (Nobody waits for a painter elsewhere: it gets the next picture but one.)
            let whole = self.screens.2.whole.load(Ordering::Relaxed);
            if matches!(&self.painter, Way::Post(p, _) if p.behind() >= FAR && !whole) {
                self.skips = self.skips.max(1);
            }
        }
        let (corner, size) = (state.bp[0x49], state.bp[0x4a]);
        let (x, y) = (corner & 0x3ff, corner >> 10 & 0x3ff);
        let (w, h) = ((size & 0x3ff) + 1, (size >> 10 & 0x3ff) + 1);
        let address = gx::address(state.bp[0x4b]);
        // (The pixels' format says it: there is none for pictures that is depth alone.)
        let depth = !shown && state.bp[0x43] & 7 == 3;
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
                if depth {
                    depth_becomes(format)
                } else {
                    becomes(format, control & 1 << 15 != 0)
                },
            )
        };
        let part = Part {
            from: [
                x as f32 / WIDTH,
                y as f32 / HEIGHT,
                w as f32 / WIDTH,
                h as f32 / HEIGHT,
            ],
            size: (self.across(width).max(1), self.down(height).max(1)),
            how,
            depth,
            lines: lines_of(state),
        };
        if shown {
            self.hand.drawn();
            self.order(Order::Show { part, address });
            self.stale.retain(|&a| a != address);
            if !self.fresh.contains(&address) {
                self.fresh.push(address);
            }
            self.epoch += 1;
            self.pictures += 1;
            self.tidy();
            self.begin();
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
            // The texture that is there already is drawn over: who used it has been drawn.
            let there = self.copies.get(&address).map(|c| c.number);
            let number = there.unwrap_or_else(|| self.number());
            self.order(Order::Copy { part, number });
            let copied = Copied {
                number,
                size: data.len(),
                hash: hash(&data),
                looked: self.epoch,
                // (In the chip's own words: so many bytes from a row of blocks to the next one.)
                unseen: (!depth).then_some((about, (state.bp[0x4d] & 0x3ff) << 5)),
            };
            self.copies.insert(address, copied);
        }
        if control & 1 << 11 != 0 {
            self.clear(state, [x, y, w, h]);
        }
    }

    fn changed(&mut self) {
        self.epoch += 1;
    }

    fn field(&mut self, address: u32) {
        let fresh = self.fresh.iter().position(|&a| a == address);
        if let Some(i) = fresh {
            self.fresh.remove(i);
        }
        // (What is on the screen is newer than what was there before.)
        if self.stale.contains(&address) {
            return;
        }
        if fresh.is_some() || address != self.shown {
            self.shown = address;
            self.order(Order::Field(address));
        }
    }

    /// A copy that nothing was drawn with may be for the game itself, which looks at it now: the painting program does so.
    /// One that comes with every picture is not: the game makes those of its television whether it shows it or not.
    fn awaited(&mut self) -> u32 {
        let mut count = 0;
        for (&address, c) in &mut self.copies {
            let Some((about, stride)) = c.unseen.take() else {
                continue;
            };
            let before = self.unseen.insert(address, self.pictures);
            if before.is_some_and(|b| self.pictures < b + OFTEN) {
                continue;
            }
            let (to, from) = channel();
            self.painter.order(Order::Read {
                number: c.number,
                size: (about.width, about.height),
                to,
            });
            self.awaited.push(Awaited {
                address,
                about,
                stride,
                from,
            });
            count += 1;
        }
        count
    }

    fn arrived(&mut self, ram: &Ram) -> bool {
        while let Some(a) = self.awaited.last() {
            let rgba = match &self.painter {
                Way::Thread(..) => a.from.recv().expect("the painter has stopped"),
                Way::Post(..) => {
                    let Ok(rgba) = a.from.try_recv() else {
                        return false;
                    };
                    rgba
                }
            };
            let a = self.awaited.pop().expect("it was there");
            for (i, row) in a.about.pack(&rgba).iter().enumerate() {
                ram.write(a.address + i as u32 * a.stride, row);
            }
            // (That was not the game: the copy still is what is there.)
            if let Some(c) = self.copies.get_mut(&a.address) {
                let mut data = vec![0; c.size];
                ram.read(a.address, &mut data);
                c.hash = hash(&data);
            }
        }
        true
    }

    fn finish(&mut self) {
        self.flush();
        self.wait(0);
        // (Copies come without a batch: the answer to this one comes after them.)
        self.order(Order::Draw(Box::default()));
        self.ahead += 1;
        self.wait(0);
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

/// The weights of the copies' filter for the line before, the line itself and the one after it. The chip has seven: two, three and
/// two for samples within each, which are one here. Not set at all they are all of the line.
fn lines_of(state: &State) -> [f32; 3] {
    let (first, second) = (state.bp[0x53], state.bp[0x54]);
    let w = |r: u32, i: u32| (r >> (6 * i) & 63) as f32 / 64.0;
    let lines = [
        w(first, 0) + w(first, 1),
        w(first, 2) + w(first, 3) + w(second, 0),
        w(second, 1) + w(second, 2),
    ];
    if lines == [0.0; 3] {
        [0.0, 1.0, 0.0]
    } else {
        lines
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

/// The same for a copy of depth: which of its three bytes, the highest first, become intensity and alpha.
fn depth_becomes(format: u32) -> u32 {
    match format {
        0 | 1 | 8 => 1,
        9 => 2,
        10 => 3,
        3 | 11 => 4,
        12 => 5,
        _ => 0,
    }
}

impl Renderer {
    /// Read a picture back from the GPU: its size, and rows of red, green, blue, alpha.
    pub fn pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<Pixels, String> {
        let coming = Coming::new(device, queue, texture);
        let failed = |e: &dyn std::fmt::Display| format!("reading the picture: {e}");
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| failed(&e))?;
        coming.told.recv().map_err(|e| failed(&e))??;
        coming.pixels()
    }
}

/// A picture on its way from the GPU.
pub(crate) struct Coming {
    buffer: wgpu::Buffer,
    size: wgpu::Extent3d,
    /// The bytes of a row.
    row: u32,
    /// Says when it is there.
    pub told: Receiver<Result<(), String>>,
}

impl Coming {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Coming {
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
        let (tell, told) = channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            // (Nobody listens any more if what asked is gone.)
            let _ = tell.send(r.map_err(|e| format!("reading the picture: {e}")));
        });
        Coming {
            buffer,
            size,
            row,
            told,
        }
    }

    /// What it is, once that was told.
    pub fn pixels(&self) -> Result<Pixels, String> {
        let mapped = self.buffer.slice(..).get_mapped_range();
        let mapped = mapped.map_err(|e| format!("reading the picture: {e}"))?;
        let rows = mapped.chunks_exact(self.row as usize);
        let rgba = rows
            .flat_map(|r| r[..self.size.width as usize * 4].to_vec())
            .collect();
        Ok(Pixels {
            width: self.size.width,
            height: self.size.height,
            rgba,
        })
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if let Way::Thread(orders, painter) = &mut self.painter {
            *orders = None;
            if let Some(p) = painter.take() {
                // (If it has panicked it has said so.)
                let _ = p.join();
            }
        }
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
