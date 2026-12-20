// SPDX-License-Identifier: MIT
//! What the painter is told, as bytes: for a browser, where it is in another worker than the game and shares no memory with it.
//!
//! A picture's draws would be some 12 MB as they are in memory. But from one draw to the next few of the numbers change, and
//! of many vertices most fields are the same: only what differs is written. Both ends are the same version of the program, so
//! nothing here says which version it is.

use crate::batch::{Batch, Piece};
use crate::paint::{Look, Order, Part, Step, UNIFORMS};
use crate::quick::Map;
use crate::render::{Refined, USUAL};
use crate::texture::Reading;
use crate::transform::{Matrices, Out, Settings};
use crate::vertex::Vertex;
use bytemuck::Pod;
use std::borrow::Cow;

/// So many vertices are looked at together.
const TOGETHER: usize = 256;

/// The game's end.
#[derive(Default)]
pub struct Writer {
    out: Vec<u32>,
    /// The numbers of the looks that were told already.
    looks: Map<Look, u32>,
    /// The number of the next question for a texture's pixels.
    questions: u32,
}

impl Writer {
    /// What was written since the last time.
    pub fn take(&mut self) -> Vec<u32> {
        let size = self.out.len();
        std::mem::replace(&mut self.out, Vec::with_capacity(size + size / 8))
    }

    /// In numbers of 32 bits.
    pub fn size(&self) -> usize {
        self.out.len()
    }

    fn put(&mut self, v: u32) {
        self.out.push(v);
    }

    fn all(&mut self, v: &[u32]) {
        self.put(v.len() as u32);
        self.out.extend_from_slice(v);
    }

    fn bytes(&mut self, v: &[u8]) {
        self.put(v.len() as u32);
        let (words, rest) = v.as_chunks::<4>();
        self.out
            .extend(words.iter().map(|w| u32::from_le_bytes(*w)));
        if !rest.is_empty() {
            let mut last = [0; 4];
            last[..rest.len()].copy_from_slice(rest);
            self.put(u32::from_le_bytes(last));
        }
    }

    fn number(&mut self, v: u64) {
        self.put(v as u32);
        self.put((v >> 32) as u32);
    }

    /// Records that are like the one before, but for some numbers.
    fn changes<T: Pod>(&mut self, all: &[T]) {
        self.put(all.len() as u32);
        let size = size_of::<T>() / 4;
        // (Bytes may begin anywhere.)
        let words: Cow<'_, [u32]> = match bytemuck::try_cast_slice(all) {
            Ok(words) => words.into(),
            Err(_) => bytemuck::pod_collect_to_vec(all).into(),
        };
        let zeros = vec![0; size];
        let mut before = &zeros[..];
        for now in words.chunks_exact(size) {
            let count = self.out.len();
            self.put(0);
            let mut at = 0;
            while at < size {
                // (Eight at once, as most are the same.)
                if at + 8 <= size && now[at..at + 8] == before[at..at + 8] {
                    at += 8;
                    continue;
                }
                if now[at] == before[at] {
                    at += 1;
                    continue;
                }
                // Two that are the same cost no more than beginning anew.
                let from = at;
                let mut to = at + 1;
                while at < size && at < to + 2 {
                    if now[at] != before[at] {
                        to = at + 1;
                    }
                    at += 1;
                }
                at = to;
                self.put((from as u32) << 16 | (to - from) as u32);
                self.out.extend_from_slice(&now[from..to]);
                self.out[count] += 1;
            }
            before = now;
        }
    }

    /// Records of which many have the same in some places.
    fn columns<T: Pod>(&mut self, all: &[T]) {
        self.put(all.len() as u32);
        let size = size_of::<T>() / 4;
        for some in all.chunks(TOGETHER) {
            let words: &[u32] = bytemuck::cast_slice(some);
            let (first, rest) = words.split_at(size);
            let mut differs = vec![0; size];
            for now in rest.chunks_exact(size) {
                for ((d, n), f) in differs.iter_mut().zip(now).zip(first) {
                    *d |= n ^ f;
                }
            }
            let places: Vec<u32> = (0..size as u32)
                .filter(|&i| differs[i as usize] != 0)
                .collect();
            self.out.extend_from_slice(first);
            self.all(&places);
            self.out.reserve(places.len() * some.len());
            for now in rest.chunks_exact(size) {
                self.out.extend(places.iter().map(|&i| now[i as usize]));
            }
        }
    }

    fn part(&mut self, p: &Part) {
        self.out.extend(p.from.map(f32::to_bits));
        self.out.extend([p.size.0, p.size.1, p.how, p.depth.into()]);
        self.out.extend(p.lines.map(f32::to_bits));
    }

    /// The number of the question, if it is one.
    pub fn order(&mut self, order: &Order) -> Option<u32> {
        match order {
            Order::Texture {
                number,
                size,
                levels,
            } => {
                self.put(1);
                self.number(*number);
                self.out.extend([size.0, size.1, levels.len() as u32]);
                for l in levels {
                    self.bytes(l);
                }
            }
            Order::Forget(number) => {
                self.put(2);
                self.number(*number);
            }
            Order::Draw(batch) => {
                self.put(3);
                self.batch(batch);
            }
            Order::Copy { part, number } => {
                self.put(4);
                self.part(part);
                self.number(*number);
            }
            Order::Show { part, address } => {
                self.put(5);
                self.part(part);
                self.put(*address);
            }
            Order::Read { number, size, .. } => {
                self.put(6);
                self.number(*number);
                self.out.extend([size.0, size.1, self.questions]);
                self.questions += 1;
                return Some(self.questions - 1);
            }
            Order::Size(extent) => {
                self.put(7);
                self.out.extend(extent.map(f32::to_bits));
            }
            Order::Field(address) => self.out.extend([8, *address]),
            Order::Wider(wider) => self.out.extend([9, wider.to_bits()]),
            Order::Refine(r) => self
                .out
                .extend([10, u32::from(r.anisotropic) | u32::from(r.edges) << 1]),
        }
        None
    }

    fn batch(&mut self, b: &Batch) {
        self.columns(&b.raw);
        self.columns(&b.ready);
        self.changes(&b.matrices);
        self.changes(&b.settings);
        let uniforms = b.uniforms.as_chunks::<UNIFORMS>().0;
        self.changes(uniforms);
        self.put(b.pieces.len() as u32);
        for p in &b.pieces {
            let (from, m, s) = p.raw.unwrap_or((p.ready, usize::MAX, 0));
            self.out
                .extend([p.count as u32, from as u32, m as u32, s as u32]);
        }
        self.all(&b.indices);
        self.put(b.draws.len() as u32);
        for d in &b.draws {
            let look = match self.looks.get(&d.look) {
                Some(&n) => n,
                None => {
                    let n = self.looks.len() as u32;
                    self.looks.insert(d.look.clone(), n);
                    // (Told with the first draw that has it.)
                    let text = serde_json::to_vec(&d.look).expect("it has only numbers");
                    self.put(u32::MAX);
                    self.bytes(&text);
                    n
                }
            };
            self.put(look);
            let used = |i: &usize| d.bound[*i] != (0, USUAL);
            let units = (0..8).filter(used).fold(0, |u, i| u | 1 << i);
            self.out
                .extend([units, d.uniforms, d.indices.start, d.indices.end]);
            self.out.extend(d.scissor);
            for i in (0..8).filter(used) {
                let (number, reading) = d.bound[i];
                self.number(number);
                self.put(packed(&reading));
            }
        }
    }
}

fn packed(r: &Reading) -> u32 {
    let flags = [r.smooth, r.smooth_small, r.levels, r.smooth_levels, r.ours];
    let flags = flags
        .iter()
        .rev()
        .fold(0, |all, &f| all << 1 | u32::from(f));
    r.wrap[0] | r.wrap[1] << 2 | flags << 4
}

fn unpacked(v: u32) -> Reading {
    let flag = |n: u32| v >> (4 + n) & 1 != 0;
    Reading {
        wrap: [v & 3, v >> 2 & 3],
        smooth: flag(0),
        smooth_small: flag(1),
        levels: flag(2),
        smooth_levels: flag(3),
        ours: flag(4),
    }
}

/// A question that came: the order has who is to answer it.
pub type Asked = (u32, std::sync::mpsc::Receiver<Vec<u8>>);

/// The painter's end.
#[derive(Default)]
pub struct Reader {
    looks: Vec<Look>,
}

struct Words<'a>(&'a [u32]);

impl<'a> Words<'a> {
    fn some(&mut self, n: usize) -> &'a [u32] {
        let (these, rest) = self.0.split_at(n);
        self.0 = rest;
        these
    }

    fn one(&mut self) -> u32 {
        self.some(1)[0]
    }

    fn three<const N: usize>(&mut self) -> [u32; N] {
        self.some(N).try_into().expect("as many as asked for")
    }

    fn number(&mut self) -> u64 {
        u64::from(self.one()) | u64::from(self.one()) << 32
    }

    fn bytes(&mut self) -> Vec<u8> {
        let size = self.one() as usize;
        let words = self.some(size.div_ceil(4));
        // (Every host we know has its lowest byte first.)
        bytemuck::cast_slice::<u32, u8>(words)[..size].to_vec()
    }

    fn changes<T: Pod>(&mut self, out: &mut Vec<T>) {
        let count = self.one();
        let mut now = T::zeroed();
        out.reserve(count as usize);
        for _ in 0..count {
            for _ in 0..self.one() {
                let place = self.one();
                let (from, size) = ((place >> 16) as usize, (place & 0xffff) as usize);
                let all: &mut [u8] = bytemuck::bytes_of_mut(&mut now);
                let these: &[u8] = bytemuck::cast_slice(self.some(size));
                all[4 * from..4 * (from + size)].copy_from_slice(these);
            }
            out.push(now);
        }
    }

    fn columns<T: Pod>(&mut self, out: &mut Vec<T>) {
        let mut left = self.one() as usize;
        let size = size_of::<T>() / 4;
        out.reserve(left);
        while left > 0 {
            let count = left.min(TOGETHER);
            left -= count;
            let mut now = self.some(size).to_vec();
            let places = self.one() as usize;
            let places = self.some(places);
            out.push(*bytemuck::from_bytes(bytemuck::cast_slice(&now)));
            for _ in 1..count {
                for (&to, &v) in places.iter().zip(self.some(places.len())) {
                    now[to as usize] = v;
                }
                out.push(bytemuck::pod_read_unaligned(bytemuck::cast_slice(&now)));
            }
        }
    }

    fn part(&mut self) -> Part {
        let from = self.three::<4>().map(f32::from_bits);
        let [width, height, how, depth] = self.three();
        Part {
            from,
            size: (width, height),
            how,
            depth: depth != 0,
            lines: self.three::<3>().map(f32::from_bits),
        }
    }
}

impl Reader {
    /// Each order in `all`; `batch` gives one that is empty.
    pub fn read(
        &mut self,
        all: &[u32],
        mut batch: impl FnMut() -> Batch,
        mut then: impl FnMut(Order, Option<Asked>),
    ) {
        let mut w = Words(all);
        while !w.0.is_empty() {
            let mut asked = None;
            let order = match w.one() {
                1 => {
                    let number = w.number();
                    let [width, height, levels] = w.three();
                    Order::Texture {
                        number,
                        size: (width, height),
                        levels: (0..levels).map(|_| w.bytes()).collect(),
                    }
                }
                2 => Order::Forget(w.number()),
                3 => {
                    let mut b = batch();
                    self.batch(&mut w, &mut b);
                    Order::Draw(Box::new(b))
                }
                4 => Order::Copy {
                    part: w.part(),
                    number: w.number(),
                },
                5 => Order::Show {
                    part: w.part(),
                    address: w.one(),
                },
                6 => {
                    let number = w.number();
                    let [width, height, question] = w.three();
                    let (to, from) = std::sync::mpsc::channel();
                    asked = Some((question, from));
                    Order::Read {
                        number,
                        size: (width, height),
                        to,
                    }
                }
                7 => Order::Size(w.three::<2>().map(f32::from_bits)),
                8 => Order::Field(w.one()),
                9 => Order::Wider(f32::from_bits(w.one())),
                10 => {
                    let bits = w.one();
                    Order::Refine(Refined {
                        anisotropic: bits & 1 != 0,
                        edges: bits & 2 != 0,
                    })
                }
                n => unreachable!("{n} is no order"),
            };
            then(order, asked);
        }
    }

    fn batch(&mut self, w: &mut Words<'_>, b: &mut Batch) {
        w.columns::<Vertex>(&mut b.raw);
        w.columns::<Out>(&mut b.ready);
        w.changes::<Matrices>(&mut b.matrices);
        w.changes::<Settings>(&mut b.settings);
        let mut uniforms: Vec<[u8; UNIFORMS]> = Vec::new();
        w.changes(&mut uniforms);
        b.uniforms.extend_from_slice(uniforms.as_flattened());
        for _ in 0..w.one() {
            let [count, from, m, s] = w.three::<4>().map(|v| v as usize);
            let ready = m == u32::MAX as usize;
            b.pieces.push(Piece {
                count,
                raw: (!ready).then_some((from, m, s)),
                ready: if ready { from } else { 0 },
            });
            b.count += count;
        }
        let indices = w.one() as usize;
        b.indices.extend_from_slice(w.some(indices));
        for _ in 0..w.one() {
            let mut look = w.one();
            if look == u32::MAX {
                let text = w.bytes();
                let new = serde_json::from_slice(&text).expect("the other end wrote it");
                self.looks.push(new);
                look = w.one();
            }
            let [units, uniforms, from, to] = w.three();
            let scissor = w.three();
            let mut bound = [(0, USUAL); 8];
            for b in bound
                .iter_mut()
                .enumerate()
                .filter(|(i, _)| units >> i & 1 != 0)
            {
                *b.1 = (w.number(), unpacked(w.one()));
            }
            b.draws.push(Step {
                look: self.looks[look as usize].clone(),
                bound,
                uniforms,
                indices: from..to,
                scissor,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_come_back() {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        // Few numbers change, now and then all of them.
        let mut now = [0u32; 96];
        let some: Vec<[u32; 96]> = (0..700)
            .map(|i| {
                for _ in 0..if i % 50 == 49 { 400 } else { next() % 5 } {
                    now[next() as usize % 96] = next() % 3;
                }
                now
            })
            .collect();
        let mut w = Writer::default();
        w.changes(&some);
        let changes = w.out.len();
        w.columns(&some);
        w.changes::<[u32; 96]>(&[]);
        w.columns::<[u32; 96]>(&[]);
        w.bytes(b"seven b");
        assert!(changes < 700 * 96 / 4, "{changes}");
        let all = w.take();
        assert_eq!(w.size(), 0);
        let mut r = Words(&all);
        let [mut a, mut b, mut none] = [const { Vec::<[u32; 96]>::new() }; 3];
        r.changes(&mut a);
        r.columns(&mut b);
        r.changes::<[u32; 96]>(&mut none);
        r.columns(&mut none);
        assert!(a == some && b == some && none.is_empty());
        assert_eq!((r.bytes(), r.0.len()), (b"seven b".to_vec(), 0));
    }

    #[test]
    fn readings_come_back() {
        for v in 0..1 << 9 {
            assert_eq!(packed(&unpacked(v)), v);
        }
    }
}
