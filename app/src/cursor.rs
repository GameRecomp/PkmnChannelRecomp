// SPDX-License-Identifier: MIT
//! The look of the game's hand as a picture for the system's pointer, as large as the hand is in the window.

use rc_gfx::{Corner, Image, Shape};
use rc_platform::PointerPicture;

/// So many samples a pixel, each way.
const FINE: i32 = 4;
/// Systems do not take any size.
const MOST: i32 = 384;

/// `size`: of the game's picture in the window, in the pixels the pointer is to have. None: there is nothing to see, or too much.
pub fn picture(shape: &Shape, size: [f32; 2]) -> Option<PointerPicture> {
    // In pixels from the hand's place, downwards.
    let place = |c: &Corner| [c.at[0] * size[0] / 2.0, -c.at[1] * size[1] / 2.0];
    let triangles: Vec<_> = shape
        .triangles
        .iter()
        .map(|(corners, image)| (corners.each_ref().map(place), corners, image))
        .collect();
    let (mut from, mut to) = ([0i32; 2], [1i32; 2]);
    for p in triangles.iter().flat_map(|t| t.0) {
        for i in 0..2 {
            from[i] = from[i].min(p[i].floor() as i32);
            to[i] = to[i].max(p[i].ceil() as i32);
        }
    }
    let [width, height] = [0, 1].map(|i| to[i].saturating_sub(from[i]));
    if triangles.is_empty() || width > MOST || height > MOST {
        return None;
    }
    let mut rgba = Vec::with_capacity((4 * width * height) as usize);
    for y in from[1]..to[1] {
        for x in from[0]..to[0] {
            // Colours count by how much of them there is.
            let mut sum = [0f32; 4];
            for n in 0..FINE * FINE {
                let fine = |at: i32, n: i32| at as f32 + (n as f32 + 0.5) / FINE as f32;
                let at = [fine(x, n % FINE), fine(y, n / FINE)];
                let mut seen = [0f32; 4];
                for (places, corners, image) in &triangles {
                    if let Some(parts) = inside(places, at) {
                        let on =
                            |i: usize| (0..3).map(|c| parts[c] * corners[c].coordinate[i]).sum();
                        let [r, g, b, a] = sample(image, [on(0), on(1)]);
                        for (s, c) in seen.iter_mut().zip([r, g, b, a]) {
                            *s = c + *s * (1.0 - a);
                        }
                    }
                }
                for (s, c) in sum.iter_mut().zip(seen) {
                    *s += c;
                }
            }
            let alpha = sum[3] / (FINE * FINE) as f32;
            let colour = |c: f32| (c / sum[3].max(1e-6) * 255.0).round().min(255.0) as u8;
            rgba.extend([colour(sum[0]), colour(sum[1]), colour(sum[2])]);
            rgba.push((alpha * 255.0).round().min(255.0) as u8);
        }
    }
    Some(PointerPicture {
        width: width as u32,
        height: height as u32,
        hot: [-from[0], -from[1]],
        rgba,
    })
}

/// How much each corner counts at a place; none outside of the triangle.
fn inside(t: &[[f32; 2]; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let area = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let whole = area(t[0], t[1], t[2]);
    if whole == 0.0 {
        return None;
    }
    let parts = [
        area(at, t[1], t[2]) / whole,
        area(t[0], at, t[2]) / whole,
        area(t[0], t[1], at) / whole,
    ];
    parts.iter().all(|p| *p >= 0.0).then_some(parts)
}

/// The colour at a place in the texture, between its pixels, each part times the alpha.
fn sample(image: &Image, at: [f32; 2]) -> [f32; 4] {
    let (w, h) = (image.width as i32, image.height as i32);
    let (x, y) = (at[0] * w as f32 - 0.5, at[1] * h as f32 - 0.5);
    let mut out = [0f32; 4];
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (px, py) = (x.floor() as i32 + dx, y.floor() as i32 + dy);
        let much = (1.0 - (x - px as f32).abs()) * (1.0 - (y - py as f32).abs());
        let p = 4 * (py.clamp(0, h - 1) * w + px.clamp(0, w - 1)) as usize;
        let c: [f32; 4] = std::array::from_fn(|i| f32::from(image.rgba[p + i]) / 255.0);
        for i in 0..3 {
            out[i] += c[i] * c[3] * much;
        }
        out[3] += c[3] * much;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A square of 2 by 2 coloured pixels, whose place is the middle of its upper edge.
    fn shape() -> Shape {
        let rgba = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 0, 0],
        ]
        .concat();
        let image = Arc::new(Image::new(2, 2, rgba));
        let corner = |x: f32, y: f32| Corner {
            at: [(x - 0.5) / 10.0, -y / 10.0],
            coordinate: [x, y],
        };
        let [a, b, c, d] =
            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|p| corner(p.0, p.1));
        Shape {
            triangles: vec![([a, b, c], image.clone()), ([b, d, c], image)],
        }
    }

    #[test]
    fn as_large_as_in_the_window() {
        let p = picture(&shape(), [400.0, 400.0]).unwrap();
        assert_eq!((p.width, p.height, p.hot), (20, 20, [10, 0]));
        let at = |x: usize, y: usize| &p.rgba[4 * (20 * y + x)..][..4];
        assert_eq!(at(0, 0), [255, 0, 0, 255]);
        assert_eq!(at(19, 0), [0, 255, 0, 255]);
        assert_eq!(at(0, 19), [0, 0, 255, 255]);
        assert_eq!(at(19, 19)[3], 0);
        // What cannot be seen gives no colour to what is beside it.
        let [r, g, b, a] = at(19, 10) else { panic!() };
        assert!(
            *r < 3 && *g > 250 && *b < 3 && (100..150).contains(a),
            "{r} {g} {b} {a}"
        );
    }

    #[test]
    fn not_any_size() {
        assert!(picture(&shape(), [40_000.0, 40_000.0]).is_none());
        assert!(picture(&Shape::default(), [400.0, 400.0]).is_none());
    }
}
