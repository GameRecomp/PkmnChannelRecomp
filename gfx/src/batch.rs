// SPDX-License-Identifier: MIT
//! Draws on their way to the painter. Their vertices are read on the game's thread, at the time the chip would, with
//! the matrices and settings of that time; what the transform unit makes of them is done later, by several threads.

use crate::paint::Step;
use crate::transform::{Matrices, Out, Settings, Transform};
use crate::vertex::Vertex;
use rc_hw::gx::State;

/// A vertex as the GPU gets it, with all that most shaders read. (The console's colours have 8 bits here, too.)
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Few {
    pub position: [f32; 4],
    pub colours: [[u8; 4]; 2],
    pub coordinates: [[f32; 3]; 2],
}

/// The other coordinates.
pub type More = [[f32; 3]; 6];

/// Where the vertices of a piece, or of a part of one, go.
type Part<'a> = (Piece, &'a mut [Few], &'a mut [More]);

fn few(v: &Out) -> Few {
    let part = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Few {
        position: v.position,
        colours: v.colours.map(|c| c.map(part)),
        coordinates: [v.coordinates[0], v.coordinates[1]],
    }
}

fn more(v: &Out) -> More {
    std::array::from_fn(|i| v.coordinates[2 + i])
}

/// Vertices that follow each other, in the same way.
#[derive(Clone, Copy)]
pub(crate) struct Piece {
    pub count: usize,
    /// Where they are in `raw`, and the numbers of their matrices and settings; none: the next ones of `ready`.
    pub raw: Option<(usize, usize, usize)>,
    pub ready: usize,
}

#[derive(Default)]
pub struct Batch {
    pub(crate) raw: Vec<Vertex>,
    pub(crate) ready: Vec<Out>,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) matrices: Vec<Matrices>,
    pub(crate) settings: Vec<Settings>,
    /// What the last ones of both were made from.
    made_from: Option<([u64; 2], u32)>,
    pub(crate) count: usize,
    /// As many as there ever were: only the first `count` of them mean something, after `transformed`.
    vertices: Vec<Few>,
    more: Vec<More>,
    pub indices: Vec<u32>,
    pub uniforms: Vec<u8>,
    pub draws: Vec<Step>,
}

/// So few vertices are not worth another thread.
const FEW: usize = 1500;

impl Batch {
    pub fn clear(&mut self) {
        self.raw.clear();
        self.ready.clear();
        self.pieces.clear();
        self.matrices.clear();
        self.settings.clear();
        self.made_from = None;
        self.count = 0;
        self.indices.clear();
        self.uniforms.clear();
        self.draws.clear();
    }

    /// Vertices to be transformed as `state` says now: the first one's number. Those that are none are told to `lost`
    /// by their place, and have a number all the same.
    pub fn read(
        &mut self,
        state: &State,
        vertices: impl Iterator<Item = Option<Vertex>>,
        lost: &mut Vec<u32>,
    ) -> u32 {
        // (The rasteriser's offset is the one thing that is not the transform unit's.)
        let now = (state.moved, state.bp[0x59]);
        let before = self.made_from.replace(now);
        if before.is_none_or(|b| b.0[0] != now.0[0]) {
            self.matrices.push(Matrices::of(state));
        }
        if before.is_none_or(|b| (b.0[1], b.1) != (now.0[1], now.1)) {
            self.settings.push(Settings::of(state));
        }
        let from = self.raw.len();
        self.raw.extend(vertices.enumerate().map(|(i, v)| match v {
            Some(v) => v,
            None => {
                lost.push(i as u32);
                Vertex::default()
            }
        }));
        let count = self.raw.len() - from;
        let by = (self.matrices.len() - 1, self.settings.len() - 1);
        self.piece(Piece {
            count,
            raw: Some((from, by.0, by.1)),
            ready: 0,
        })
    }

    /// Vertices that are transformed already: the first one's number.
    pub fn put(&mut self, vertices: &[Out]) -> u32 {
        let ready = self.ready.len();
        self.ready.extend_from_slice(vertices);
        self.piece(Piece {
            count: vertices.len(),
            raw: None,
            ready,
        })
    }

    fn piece(&mut self, piece: Piece) -> u32 {
        let first = self.count as u32;
        self.count += piece.count;
        match self.pieces.last_mut() {
            Some(p) if follows(p, &piece) => p.count += piece.count,
            _ => self.pieces.push(piece),
        }
        first
    }

    /// All vertices as the GPU gets them, made by so many threads at most; the second part only if it is wanted.
    pub fn transformed(&mut self, threads: usize, many: bool) -> (&[Few], &[More]) {
        let others = if many { self.count } else { 0 };
        if self.vertices.len() < self.count {
            self.vertices.resize(self.count, Few::default());
        }
        if self.more.len() < others {
            self.more.resize(others, More::default());
        }
        let threads = threads.min(self.raw.len() / FEW).max(1);
        let share = self.count.div_ceil(threads).max(1);
        let mut pieces = self.pieces.iter();
        let (mut out, mut out_more) = (&mut self.vertices[..self.count], &mut self.more[..others]);
        let mut jobs: Vec<Vec<Part<'_>>> = Vec::with_capacity(threads);
        let (mut job, mut size) = (Vec::new(), 0);
        let mut rest = pieces.next().copied();
        while let Some(p) = rest {
            // (A long piece is divided.)
            let n = p.count.min(share - size);
            let (these, after) = std::mem::take(&mut out).split_at_mut(n);
            let (these_more, after_more) =
                std::mem::take(&mut out_more).split_at_mut(if many { n } else { 0 });
            (out, out_more) = (after, after_more);
            job.push((Piece { count: n, ..p }, these, these_more));
            size += n;
            rest = if n < p.count {
                Some(Piece {
                    count: p.count - n,
                    raw: p.raw.map(|(from, m, s)| (from + n, m, s)),
                    ready: p.ready + n,
                })
            } else {
                pieces.next().copied()
            };
            if size == share {
                jobs.push(std::mem::take(&mut job));
                size = 0;
            }
        }
        jobs.push(job);
        let (raw, ready) = (&self.raw, &self.ready);
        let (matrices, settings) = (&self.matrices, &self.settings);
        let work = |job: Vec<Part<'_>>| {
            for (p, out, out_more) in job {
                let mut put = |i: usize, v: &Out| {
                    out[i] = few(v);
                    if let Some(to) = out_more.get_mut(i) {
                        *to = more(v);
                    }
                };
                let Some((from, m, s)) = p.raw else {
                    let these = &ready[p.ready..p.ready + p.count];
                    these.iter().enumerate().for_each(|(i, v)| put(i, v));
                    continue;
                };
                let transform = Transform::new(&matrices[m], &settings[s]);
                for (i, v) in raw[from..from + p.count].iter().enumerate() {
                    put(i, &transform.vertex(v));
                }
            }
        };
        // (There may be no threads at all.)
        if jobs.len() == 1 {
            jobs.into_iter().for_each(work);
        } else {
            std::thread::scope(|scope| {
                let mut jobs = jobs.into_iter();
                let own = jobs.next();
                for job in jobs.filter(|j| !j.is_empty()) {
                    scope.spawn(|| work(job));
                }
                own.map(work);
            });
        }
        (&self.vertices[..self.count], &self.more[..others])
    }
}

/// Whether the second one goes on where the first one ends.
fn follows(a: &Piece, b: &Piece) -> bool {
    match (a.raw, b.raw) {
        (Some((from, m, s)), Some(b)) => (from + a.count, m, s) == b,
        (None, None) => a.ready + a.count == b.ready,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::tests::plain;

    /// Many small draws with other matrices each, some of them ready before: it does not matter how many threads make
    /// them, and each has its own.
    #[test]
    fn each_vertex_has_its_matrices() {
        let mut s = plain();
        let mut b = Batch::default();
        let mut lost = Vec::new();
        for n in 0..3000u32 {
            // Moved to the right by the draw's number; every third one has the matrices of the one before.
            if n % 3 != 0 {
                s.xf[3] = (n as f32).to_bits();
                s.moved[0] += 1;
            }
            if n % 100 == 50 {
                let ready = Out {
                    position: [-1.0, n as f32, 0.0, 1.0],
                    ..Out::default()
                };
                b.put(&[ready; 3]);
            }
            let v = (0..n % 7).map(|i| {
                (i != 5).then(|| Vertex {
                    position: [0.0, 0.5, 0.0],
                    ..Vertex::default()
                })
            });
            b.read(&s, v, &mut lost);
        }
        assert_eq!(lost.len(), 3000 / 7);
        let of = |(few, more): (&[Few], &[More])| (few.to_vec(), more.to_vec());
        let (one, more) = of(b.transformed(1, true));
        assert!((one.clone(), more) == of(b.transformed(7, true)));
        assert!((one.clone(), vec![]) == of(b.transformed(7, false)));
        let mut at = 0;
        let mut moved = 0;
        for n in 0..3000 {
            moved = if n % 3 != 0 { n } else { moved };
            if n % 100 == 50 {
                assert_eq!(one[at + 2].position[1], n as f32);
                at += 3;
            }
            if n % 7 > 0 {
                let x = one[at].position[0] - 1.0;
                // (The middle of the picture is 0.)
                assert!((x + 1.0 - moved as f32).abs() < 0.01, "{n}: {x}");
            }
            at += n % 7;
        }
        assert_eq!(at, one.len());
    }
}
