// SPDX-License-Identifier: MIT
//! The game's own pointer, the hand, taken out of its pictures, so that the system's pointer can have its look: that one
//! is where the mouse is at once, not a picture or two later.
//!
//! The hand is a flat model of a few triangles right before the camera, drawn over everything, whose middle is where the
//! game has the hand. So are menus and texts when the hand is near their middle: it is known by its texture, which is in one
//! of the disc's files for it (docs/RESEARCH.md, "The hand").

use crate::texture::About;
use crate::vertex::Vertex;
use rc_hw::gx::State;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A model's parts are at most so far from where the game has the hand, in its units.
const NEAR: f32 = 1.5;
/// So many pictures without one, and there is none.
const GONE: u32 = 3;
/// What moved less than this, in halves of the picture, looks the same: the hand is never quite still.
const SAME: f32 = 1.0 / 80.0;
/// More vertices has no draw of the hand.
const MANY: usize = 64;
/// Smaller textures, in bytes, could be in any file, and larger ones the hand does not have.
const SIZES: std::ops::RangeInclusive<usize> = 256..=64 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Corner {
    /// From the hand's place, in halves of the picture: right, and up.
    pub at: [f32; 2],
    /// In the texture: 0 to 1.
    pub coordinate: [f32; 2],
}

/// A texture as rows of red, green, blue, alpha.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    hash: u64,
}

impl Image {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Image {
        Image {
            width,
            height,
            rgba,
            hash: 0,
        }
    }
}

/// What the hand looks like: triangles, those behind first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub triangles: Vec<([Corner; 3], Arc<Image>)>,
}

/// A [`Shape`] as it is told to who shares no memory: each picture once.
#[derive(Serialize, Deserialize)]
struct Told {
    images: Vec<Image>,
    triangles: Vec<([Corner; 3], usize)>,
}

impl Shape {
    pub fn told(&self) -> String {
        let mut images: Vec<&Arc<Image>> = Vec::new();
        let mut triangles = Vec::new();
        for (corners, image) in &self.triangles {
            let known = images.iter().position(|i| Arc::ptr_eq(i, image));
            let at = known.unwrap_or_else(|| {
                images.push(image);
                images.len() - 1
            });
            triangles.push((*corners, at));
        }
        let images = images.into_iter().map(|i| (**i).clone()).collect();
        serde_json::to_string(&Told { images, triangles }).expect("it has only numbers")
    }

    /// What [`Shape::told`] told; none if it is something else.
    pub fn heard(text: &str) -> Option<Shape> {
        let told: Told = serde_json::from_str(text).ok()?;
        let images: Vec<Arc<Image>> = told.images.into_iter().map(Arc::new).collect();
        let triangles = told.triangles.into_iter();
        let triangles = triangles.map(|(corners, at)| Some((corners, images.get(at)?.clone())));
        Some(Shape {
            triangles: triangles.collect::<Option<_>>()?,
        })
    }

    /// Whether one cannot be told from the other at a glance.
    pub fn like(&self, other: &Shape) -> bool {
        let corners = |a: &[Corner; 3], b: &[Corner; 3]| {
            a.iter().zip(b).all(|(a, b)| {
                (0..2)
                    .all(|i| (a.at[i] - b.at[i]).abs() < SAME && a.coordinate[i] == b.coordinate[i])
            })
        };
        self.triangles.len() == other.triangles.len()
            && self
                .triangles
                .iter()
                .zip(&other.triangles)
                .all(|((a, x), (b, y))| corners(a, b) && x.hash == y.hash)
    }
}

/// A draw's texture: its bytes in the console's memory, their number, and how they become a picture.
pub(crate) struct Texture<'a> {
    pub about: &'a About,
    pub data: &'a [u8],
    pub palette: &'a [u8],
    pub hash: u64,
}

#[derive(Default)]
struct Inner {
    /// The files with its models, and which textures were found in them.
    files: Vec<Vec<u8>>,
    known: HashMap<u64, bool>,
    /// Where the game has it, right, up and away from the camera, and whether it is moved on from there by something else.
    place: Option<[f32; 3]>,
    moves: bool,
    hidden: bool,
    /// Of the picture that is drawn now, and how many had none.
    gathered: Shape,
    without: u32,
    shape: Option<Arc<Shape>>,
}

/// Shared by who knows where the hand is, who draws, and who shows it.
#[derive(Clone, Default)]
pub struct Hand(Arc<Mutex<Inner>>);

impl Hand {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The files that have the hand's models, with their textures as the console has them.
    pub fn files(&self, files: Vec<Vec<u8>>) {
        let mut inner = self.inner();
        inner.files = files;
        inner.known.clear();
    }

    /// The game has the hand there now, in its units, and so far from the camera.
    pub fn is_at(&self, place: [f32; 3]) {
        let inner = &mut *self.inner();
        (inner.place, inner.moves) = (Some(place), false);
    }

    /// The game is about to move it on from there: until it is told where it is again, its look stays.
    pub fn moves_on(&self) {
        self.inner().moves = true;
    }

    /// Whether it is left out of the pictures.
    pub fn hide(&self, on: bool) {
        self.inner().hidden = on;
    }

    /// It looks so: told by who draws it, where this is not where it is drawn.
    pub fn looks(&self, shape: Option<Arc<Shape>>) {
        self.inner().shape = shape;
    }

    /// What it looks like; none if it was not drawn lately. The same one as long as nothing changes that can be seen.
    pub fn shape(&self) -> Option<Arc<Shape>> {
        self.inner().shape.clone()
    }

    /// A draw of `count` vertices may be one of the hand: only then they need to be read for it.
    pub(crate) fn may_be(&self, state: &State, count: usize) -> bool {
        // (Whatever is there already is drawn over.)
        if count > MANY || state.bp[0x40] & 15 != 7 {
            return false;
        }
        let Some(place) = self.inner().place else {
            return false;
        };
        // The vertices' matrix, if they do not name their own.
        let own = state.cp[0x50] & 1 != 0;
        own || is_near(middle(state, state.cp[0x30] & 63), place)
    }

    /// Whether a texture of so many bytes may be the hand's.
    pub(crate) fn may_have(size: usize) -> bool {
        SIZES.contains(&size)
    }

    /// Whether these vertices are the hand's; then they are noted, and left out if the result says so.
    pub(crate) fn take(
        &self,
        state: &State,
        vertices: &[Vertex],
        triangles: &[[u32; 3]],
        texture: Texture<'_>,
    ) -> bool {
        let Some(first) = vertices.first() else {
            return false;
        };
        let f = |at: usize| f32::from_bits(state.xf[at]);
        let matrix = 4 * usize::from(first.matrix.min(61));
        let eye = |v: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|r| {
                let m = matrix + 4 * r;
                f(m) * v[0] + f(m + 1) * v[1] + f(m + 2) * v[2] + f(m + 3)
            })
        };
        let inner = &mut *self.inner();
        let near = inner
            .place
            .filter(|p| is_near(middle(state, first.matrix.into()), *p));
        let (Some(place), true) = (near, vertices.iter().all(|v| v.matrix == first.matrix)) else {
            return false;
        };
        let Texture {
            about,
            data,
            palette,
            hash,
        } = texture;
        let files = &inner.files;
        let in_file = |f: &Vec<u8>| f.windows(data.len()).any(|w| w == data);
        let ours = || files.iter().any(in_file);
        if !*inner.known.entry(hash).or_insert_with(ours) {
            return false;
        }
        // Where it is in the picture: the projection, without the part of the drawn area the picture has.
        const PROJECTION: usize = 0x1020;
        let on = |v: [f32; 3]| {
            [0, 2].map(|i| {
                let side = f(PROJECTION + i) * v[i / 2] + f(PROJECTION + i + 1) * v[2];
                side / -v[2]
            })
        };
        let middle = on([place[0], place[1], -place[2]]);
        let corners: Vec<Corner> = vertices
            .iter()
            .map(|v| {
                let at = on(eye(v.position));
                Corner {
                    at: [at[0] - middle[0], at[1] - middle[1]],
                    coordinate: v.coordinates[0],
                }
            })
            .collect();
        let known = inner
            .shape
            .iter()
            .flat_map(|s| &s.triangles)
            .chain(&inner.gathered.triangles)
            .find(|t| t.1.hash == hash)
            .map(|t| t.1.clone());
        let image = known.unwrap_or_else(|| {
            let rgba = about.unpack(data, palette).swap_remove(0);
            let image = Image::new(about.width, about.height, rgba);
            Arc::new(Image { hash, ..image })
        });
        let triangles = triangles
            .iter()
            .map(|t| (t.map(|i| corners[i as usize]), image.clone()));
        inner.gathered.triangles.extend(triangles);
        inner.hidden
    }

    /// A picture is drawn.
    pub(crate) fn drawn(&self) {
        let mut inner = self.inner();
        let new = std::mem::take(&mut inner.gathered);
        if new.triangles.is_empty() {
            inner.without += 1;
            if inner.without > GONE {
                inner.shape = None;
            }
            return;
        }
        inner.without = 0;
        let same = |s: &Arc<Shape>| {
            let images = |s: &Shape| -> Vec<u64> { s.triangles.iter().map(|t| t.1.hash).collect() };
            s.like(&new) || inner.moves && images(s) == images(&new)
        };
        if !inner.shape.as_ref().is_some_and(same) {
            inner.shape = Some(Arc::new(new));
        }
    }
}

/// Where the matrix of this number puts the middle of a model, from the camera.
fn middle(state: &State, matrix: u32) -> [f32; 3] {
    let at = 4 * matrix.min(61) as usize;
    std::array::from_fn(|r| f32::from_bits(state.xf[at + 4 * r + 3]))
}

fn is_near(middle: [f32; 3], place: [f32; 3]) -> bool {
    (middle[0] - place[0]).abs() < NEAR
        && (middle[1] - place[1]).abs() < NEAR
        && (middle[2] + place[2]).abs() < 0.3 * place[2].abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: [f32; 3] = [-1.4375, -2.125, 7.91];

    /// A draw as the game makes it: before the camera at `at`, half as large as it is.
    fn state(at: [f32; 3]) -> State {
        let mut s = State::default();
        for r in 0..3 {
            s.xf[4 * r + r] = 0.5f32.to_bits();
            s.xf[4 * r + 3] = at[r].to_bits();
        }
        s.xf[0x1020] = 2f32.to_bits();
        s.xf[0x1022] = 2.5f32.to_bits();
        s.bp[0x40] = 7;
        s
    }

    fn vertices(wide: f32) -> Vec<Vertex> {
        [[0.0, 0.0], [wide, 0.0], [0.0, -1.0]]
            .map(|[x, y]| Vertex {
                unused: [0; 3],
                matrix: 0,
                texture_matrix: [0; 8],
                position: [x, y, 0.0],
                normals: [[0.0; 3]; 3],
                colours: [[1.0; 4]; 2],
                coordinates: [[if x > 0.0 { 1.0 } else { 0.0 }, -y]; 8],
            })
            .to_vec()
    }

    /// The texture is all of `colour`.
    fn draw_of(h: &Hand, at: [f32; 3], wide: f32, colour: u8) -> bool {
        let s = state([at[0], at[1], -at[2]]);
        assert!(h.may_be(&s, 3));
        // 16 by 16 of 8 bits.
        let about = About {
            address: 0,
            width: 16,
            height: 16,
            format: 1,
            levels: 1,
            palette: (0, 0),
        };
        let texture = Texture {
            about: &about,
            data: &[colour; 256],
            palette: &[],
            hash: colour.into(),
        };
        let out = h.take(&s, &vertices(wide), &[[0, 1, 2]], texture);
        h.drawn();
        out
    }

    fn draw(h: &Hand, at: [f32; 3], wide: f32) -> bool {
        draw_of(h, at, wide, 7)
    }

    fn hand() -> Hand {
        let h = Hand::default();
        h.files(vec![
            vec![1; 1000],
            [[0; 100].as_slice(), &[7; 256], &[0; 9]].concat(),
        ]);
        h
    }

    #[test]
    fn the_hand_is_known_by_its_place_and_texture() {
        let h = hand();
        assert!(!h.may_be(&state(PLACE), 3));
        h.is_at(PLACE);
        assert!(!h.may_be(&state([PLACE[0], PLACE[1], -PLACE[2]]), 1000));
        assert!(!h.may_be(&state([1.0, 1.0, -7.91]), 3));
        assert!(!draw_of(&h, PLACE, 1.0, 8));
        assert!(h.shape().is_none());
        // It is noted, and left out only when that is wanted.
        assert!(!draw(&h, PLACE, 1.0));
        let shape = h.shape().unwrap();
        let [tip, right, down] = shape.triangles[0].0;
        assert_eq!((tip.at, right.coordinate), ([0.0; 2], [1.0, 0.0]));
        assert!((right.at[0] - 0.5 * 2.0 / 7.91).abs() < 1e-5 && right.at[1] == 0.0);
        assert!((down.at[1] + 0.5 * 2.5 / 7.91).abs() < 1e-5);
        h.hide(true);
        assert!(draw(&h, PLACE, 1.0));
        // A part that is not in the middle: where it is counts from the hand's place.
        draw(&h, [PLACE[0] + 0.25, PLACE[1], PLACE[2]], 1.0);
        let tip = h.shape().unwrap().triangles[0].0[0];
        assert!((tip.at[0] - 0.25 * 2.0 / 7.91).abs() < 1e-5, "{tip:?}");
    }

    #[test]
    fn another_shape_only_if_it_looks_so() {
        let h = hand();
        h.is_at(PLACE);
        draw(&h, PLACE, 1.0);
        let first = h.shape().unwrap();
        draw(&h, PLACE, 1.001);
        assert!(Arc::ptr_eq(&first, &h.shape().unwrap()));
        draw(&h, PLACE, 1.2);
        assert!(!Arc::ptr_eq(&first, &h.shape().unwrap()));
        // Where it is when the game moves it on is not known: that is no other look.
        let now = h.shape().unwrap();
        h.moves_on();
        draw(&h, [PLACE[0] + 0.3, PLACE[1], PLACE[2]], 1.2);
        assert!(Arc::ptr_eq(&now, &h.shape().unwrap()));
        for _ in 0..=GONE {
            h.drawn();
        }
        assert!(h.shape().is_none());
    }

    #[test]
    fn a_shape_is_told() {
        let image = |v: u8| Arc::new(Image::new(1, 1, vec![v; 4]));
        let corner = |x: f32| Corner {
            at: [x, 0.1],
            coordinate: [0.25, x],
        };
        let (a, b) = (image(1), image(2));
        let triangles =
            [(0.3, &a), (0.1, &b), (-0.7, &a)].map(|(x, i)| ([corner(x); 3], i.clone()));
        let shape = Shape {
            triangles: triangles.to_vec(),
        };
        let heard = Shape::heard(&shape.told()).unwrap();
        assert_eq!(heard, shape);
        assert!(Arc::ptr_eq(&heard.triangles[0].1, &heard.triangles[2].1));
        assert_eq!(Shape::heard("{}"), None);
    }
}
