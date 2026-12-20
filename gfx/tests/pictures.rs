// SPDX-License-Identifier: MIT
//! Draws with the GPU and looks at the pixels. Where there is no GPU (nor a program that does as if), there
//! is nothing to test. `WGPU_BACKEND` chooses the way: what Vulkan takes is not always right for OpenGL.

use rc_gfx::{Away, Hand, Pixels, Post, Renderer, Screens};
use rc_hw::gx::{Draw, Drawer, State};
use rc_runtime::Ram;
use std::sync::{Arc, OnceLock};

const SHOWN: u32 = 0x10_0000;
const TEXTURE: u32 = 0x20_0000;

/// No matrix does anything, positions are -1 to 1 over 640 by 480, one stage shows the vertices' colour.
fn plain() -> State {
    let mut s = State::default();
    let mut set = |at: usize, v: f32| s.xf[at] = v.to_bits();
    for i in 0..3 {
        set(4 * i + i, 1.0);
    }
    let viewport = [320.0, -240.0, 16_777_215.0, 662.0, 582.0, 16_777_215.0];
    for (i, v) in viewport
        .into_iter()
        .chain([1.0, 0.0, 1.0, 0.0, 1.0, 0.0])
        .enumerate()
    {
        set(0x101a + i, v);
    }
    s.xf[0x1026] = 1;
    s.xf[0x1009] = 1;
    // The colours are the vertices'.
    s.xf[0x100e] = 1;
    s.xf[0x1010] = 1;
    s.bp[0x59] = 171 | 171 << 10;
    s.bp[0x20] = 342 | 342 << 12;
    s.bp[0x21] = (342 + 479) | (342 + 639) << 12;
    // Nothing but the light, for colour and alpha; always seen; colour and alpha are written.
    s.bp[0xc0] = 15 << 12 | 15 << 8 | 15 << 4 | 10 | 1 << 19;
    s.bp[0xc1] = 7 << 13 | 7 << 10 | 7 << 7 | 5 << 4 | 1 << 19;
    (s.bp[0xf6], s.bp[0xf7]) = (4, 14);
    s.bp[0xf3] = 7 << 16 | 7 << 19;
    s.bp[0x41] = 8 | 16;
    // A vertex: three singles and four bytes.
    s.cp[0x50] = 1 << 9 | 1 << 13;
    s.cp[0x70] = 1 | 4 << 1 | 5 << 14;
    // The whole picture is copied.
    s.bp[0x4a] = 639 | 479 << 10;
    s.bp[0x4b] = SHOWN >> 5;
    s.bp[0x4e] = 256;
    s.bp[0x51] = 0xff_ffff;
    s
}

/// A rectangle's corners as the chip takes a quad, clockwise.
fn quad([l, t, r, b]: [f32; 4], z: f32, colour: u32, coordinates: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for (x, y, u, v) in [
        (l, t, 0f32, 0f32),
        (r, t, 1.0, 0.0),
        (r, b, 1.0, 1.0),
        (l, b, 0.0, 1.0),
    ] {
        for n in [x, y, z] {
            out.extend(n.to_be_bytes());
        }
        out.extend(colour.to_be_bytes());
        if coordinates {
            out.extend(u.to_be_bytes());
            out.extend(v.to_be_bytes());
        }
    }
    out
}

struct Bench {
    device: wgpu::Device,
    queue: wgpu::Queue,
    screens: Screens,
    /// Where the pictures come: the same, if not all is told by bytes.
    shown: Screens,
    renderer: Renderer,
    ram: Ram,
}

impl Bench {
    fn new() -> Option<Bench> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let screens = Screens::default();
        let hand = Hand::default();
        let by_bytes = std::env::var_os(BY_BYTES).is_some();
        let shown = if by_bytes {
            Screens::default()
        } else {
            screens.clone()
        };
        let renderer = if by_bytes {
            screens.draw_as([1.0; 2], false);
            let mut painter = Away::new(device.clone(), queue.clone(), shown.clone());
            let back: Arc<OnceLock<Post>> = Arc::default();
            let to = back.clone();
            let post = Post::new(Box::new(move |orders| {
                let to = to.get().expect("set before the first order");
                to.done(painter.follow(&orders));
                for (question, pixels) in painter.answers() {
                    to.answer(question, pixels);
                }
            }));
            assert!(back.set(post.clone()).is_ok());
            Renderer::posting(post, screens.clone(), hand)
        } else {
            Renderer::new(
                device.clone(),
                queue.clone(),
                [1.0; 2],
                false,
                screens.clone(),
                hand,
                Box::new(|work| work()),
            )
        };
        Some(Bench {
            renderer,
            shown,
            device,
            queue,
            screens,
            ram: Ram::default(),
        })
    }

    /// (The tests set the registers themselves, so every draw is told of as if they had changed.)
    fn quad(&mut self, s: &mut State, bytes: &[u8]) {
        s.version += 1;
        s.moved = s.moved.map(|n| n + 1);
        let what = Draw {
            primitive: 0x80,
            format: 0,
            count: 4,
            bytes,
        };
        self.renderer.draw(&self.ram, s, what);
    }

    fn show(&mut self, s: &State) -> Pixels {
        self.renderer.copy(&self.ram, s, 1 << 14 | 1 << 11);
        self.renderer.field(SHOWN);
        self.renderer.finish();
        let shown = self.shown.take().expect("it was just copied there");
        Renderer::pixels(&self.device, &self.queue, &shown).unwrap()
    }
}

fn at(p: &Pixels, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    p.rgba[i..i + 3].try_into().unwrap()
}

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0x00ff_00ff;

#[test]
fn places_depth_and_clearing() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    // Cleared to blue.
    s.bp[0x50] = 0x0000_00ff;
    s.bp[0x40] = 1 | 3 << 1 | 16;
    b.show(&s);
    // The near one first: the far one is behind it.
    b.quad(&mut s, &quad([-1.0, 1.0, 0.0, 0.0], -0.9, RED, false));
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, 0.0], -0.1, GREEN, false));
    let p = b.show(&s);
    assert_eq!((p.width, p.height), (640, 480));
    assert_eq!(
        (at(&p, 10, 10), at(&p, 319, 239)),
        ([255, 0, 0], [255, 0, 0])
    );
    assert_eq!(
        (at(&p, 320, 10), at(&p, 639, 239)),
        ([0, 255, 0], [0, 255, 0])
    );
    assert_eq!(at(&p, 10, 240), [0, 0, 255]);
    // All of it was cleared behind the copy.
    assert_eq!(at(&b.show(&s), 10, 10), [0, 0, 255]);
}

#[test]
fn the_back_is_not_seen_and_scissors_cut() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    b.show(&s);
    // The same corners the other way around.
    s.bp[0] = 1 << 14;
    b.quad(&mut s, &quad([1.0, 1.0, -1.0, -1.0], -0.5, GREEN, false));
    assert_eq!(at(&b.show(&s), 320, 240), [0, 0, 0]);
    s.bp[0x21] = (342 + 99) | (342 + 49) << 12;
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, GREEN, false));
    let p = b.show(&s);
    assert_eq!(
        (at(&p, 49, 99), at(&p, 50, 99), at(&p, 49, 100)),
        ([0, 255, 0], [0; 3], [0; 3])
    );
}

/// A texture of 8 by 8: left red, right white; times the light; then blended half.
#[test]
fn textures_light_and_blending() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    for block in 0..4 {
        let colour: u16 = if block % 2 == 0 { 0xf800 } else { 0xffff };
        for i in 0..16 {
            let to = TEXTURE + block * 32 + i * 2;
            b.ram.set_number(to, 2, colour.into());
        }
    }
    s.cp[0x60] = 1;
    s.cp[0x70] |= 1 << 21 | 4 << 22;
    s.xf[0x103f] = 1;
    s.xf[0x1040] = 5 << 7;
    s.bp[0] = 1;
    s.bp[0x28] = 0x40;
    s.bp[0x88] = 7 | 7 << 10 | 4 << 20;
    s.bp[0x94] = TEXTURE >> 5;
    (s.bp[0x30], s.bp[0x31]) = (7, 7);
    s.bp[0xc0] = 15 << 12 | 8 << 8 | 10 << 4 | 15 | 1 << 19;
    b.show(&s);
    b.quad(
        &mut s,
        &quad([-1.0, 1.0, 1.0, -1.0], -0.5, 0x8080_ffff, true),
    );
    let p = b.show(&s);
    assert_eq!(
        (at(&p, 100, 100), at(&p, 500, 400)),
        ([128, 0, 0], [128, 128, 255])
    );
    // Source alpha and the rest of it.
    s.bp[0x41] |= 1 | 4 << 8 | 5 << 5;
    b.quad(
        &mut s,
        &quad([-1.0, 1.0, 1.0, -1.0], -0.5, 0xffff_ff80, true),
    );
    let [r, g, _] = at(&b.show(&s), 100, 100);
    assert!((127..=129).contains(&r) && g == 0, "{r} {g}");
    // Other texels at the same place are seen once the game says so.
    b.ram.write(TEXTURE, &[0; 128]);
    b.renderer.changed();
    s.bp[0x41] = 8;
    b.quad(
        &mut s,
        &quad([-1.0, 1.0, 1.0, -1.0], -0.5, 0xffff_ffff, true),
    );
    assert_eq!(at(&b.show(&s), 500, 400), [0; 3]);
}

/// What was drawn is a texture then, until the game writes over it.
#[test]
fn a_copy_is_a_texture() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    b.show(&s);
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, GREEN, false));
    s.bp[0x4b] = TEXTURE >> 5;
    b.renderer.copy(&b.ram, &s, 4 << 4 | 1 << 11);
    s.bp[0x4b] = SHOWN >> 5;
    s.cp[0x60] = 1;
    s.cp[0x70] |= 1 << 21 | 4 << 22;
    s.xf[0x103f] = 1;
    s.xf[0x1040] = 5 << 7;
    s.bp[0] = 1;
    s.bp[0x28] = 0x40;
    s.bp[0x88] = 639 | 479 << 10 | 4 << 20;
    s.bp[0x94] = TEXTURE >> 5;
    (s.bp[0x30], s.bp[0x31]) = (639, 479);
    s.bp[0xc0] = 15 << 12 | 15 << 8 | 15 << 4 | 8 | 1 << 19;
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true));
    assert_eq!(at(&b.show(&s), 320, 240), [0, 255, 0]);
    b.ram.write(TEXTURE, &[0xff; 64]);
    b.renderer.changed();
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true));
    assert_eq!(at(&b.show(&s), 1, 1), [255; 3]);
}

/// Two places take turns, as games do it, and nobody waits for the painter: what is seen is never older than what was seen
/// before, and stays as it is while it is looked at.
#[test]
fn pictures_come_in_their_order() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    let mut last = 0;
    for n in 1..=60u32 {
        // Each picture has its number as its colour.
        b.quad(
            &mut s,
            &quad([-1.0, 1.0, 1.0, -1.0], -0.5, n << 26 | 0xff, false),
        );
        let place = SHOWN + (n & 1) * 0x10_0000;
        s.bp[0x4b] = place >> 5;
        b.renderer.copy(&b.ram, &s, 1 << 14 | 1 << 11);
        b.renderer.field(place);
        if n % 3 == 0 && b.screens.is_new() {
            let seen = b.shown.take().unwrap();
            let look =
                |b: &Bench| at(&Renderer::pixels(&b.device, &b.queue, &seen).unwrap(), 5, 5)[0];
            let first = look(&b);
            assert!(first >= last, "{first} after {last}");
            last = first;
            assert_eq!(look(&b), first);
        }
    }
    b.renderer.finish();
    let seen = b.shown.take().unwrap();
    assert_eq!(
        at(&Renderer::pixels(&b.device, &b.queue, &seen).unwrap(), 5, 5)[0],
        60 << 2
    );
}

/// The filter against flickering, as the game sets it: a quarter of each line's neighbours, and none from outside.
#[test]
fn lines_are_mixed() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    (s.bp[0x53], s.bp[0x54]) = (0x30_a208, 0x820a);
    b.show(&s);
    // White down to line 240, which is the first black one.
    b.quad(
        &mut s,
        &quad([-1.0, 1.0, 1.0, 0.0], -0.5, 0xffff_ffff, false),
    );
    let p = b.show(&s);
    let line = |y| at(&p, 100, y)[0];
    assert_eq!([0, 238, 241, 479].map(line), [255, 255, 0, 0]);
    assert!(
        (190..=192).contains(&line(239)) && (63..=65).contains(&line(240)),
        "{} {}",
        line(239),
        line(240)
    );
}

/// A coordinate from the vertices, and a stage that reads its texture with it.
fn with_coordinates(s: &mut State) {
    s.cp[0x60] = 1;
    s.cp[0x70] |= 1 << 21 | 4 << 22;
    s.xf[0x103f] = 1;
    s.xf[0x1040] = 5 << 7;
    s.bp[0] = 1;
    s.bp[0x28] = 0x40;
}

/// In the middle of the fog a colour is half its own; with the steeper curve nearly nothing is left.
#[test]
fn fog_hides_what_is_far() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    b.show(&s);
    // The depth itself, from 0 to 1: the number it is taken times is 1, and it begins at 0.
    s.bp[0xee] = 127 << 11;
    s.bp[0xf2] = 0x00_00ff;
    let mut seen = |how: u32| {
        s.bp[0xf1] = how << 21 | 1 << 20;
        // (-1 is near, 0 far.)
        b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, false));
        at(&b.show(&s), 320, 240)
    };
    assert_eq!(seen(0), [255, 0, 0]);
    let [r, g, blue] = seen(2);
    assert!(
        (126..=128).contains(&r) && g == 0 && (126..=128).contains(&blue),
        "{r} {blue}"
    );
    assert!(seen(4)[0] < 20);
    assert!(seen(6)[0] > 235);
}

/// A texture moves another one's coordinate by four texels: what was red is white.
#[test]
fn a_texture_moves_another_ones_coordinate() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    with_coordinates(&mut s);
    const MOVER: u32 = TEXTURE + 0x1000;
    for block in 0..4 {
        let colour: u16 = if block % 2 == 0 { 0xf800 } else { 0xffff };
        for i in 0..16 {
            let to = TEXTURE + block * 32 + i * 2;
            b.ram.set_number(to, 2, colour.into());
        }
    }
    // Intensity and alpha of 8 bits each, alpha first: the first number is 4.
    for i in 0..64 {
        b.ram.set_number(MOVER + 2 * i, 2, 0x0400);
    }
    for (unit, place, format) in [(0, TEXTURE, 4), (1, MOVER, 3)] {
        s.bp[0x80 + unit] = 1 | 1 << 2;
        s.bp[0x88 + unit] = 7 | 7 << 10 | format << 20;
        s.bp[0x94 + unit] = place >> 5;
    }
    (s.bp[0x30], s.bp[0x31]) = (7, 7);
    s.bp[0xc0] = 15 << 12 | 15 << 8 | 15 << 4 | 8 | 1 << 19;
    b.show(&s);
    let all = quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true);
    b.quad(&mut s, &all);
    let p = b.show(&s);
    assert_eq!(
        (at(&p, 100, 100), at(&p, 500, 100)),
        ([255, 0, 0], [255; 3])
    );
    // One such texture, in unit 1, with the same coordinate. The matrix has a half at its first place, times 2.
    s.bp[0] |= 1 << 16;
    s.bp[0x27] = 1;
    (s.bp[0x06], s.bp[0x07], s.bp[0x08]) = (0x200 | 2 << 22, 0, 1 << 22);
    s.bp[0x10] = 1 << 9;
    b.quad(&mut s, &all);
    let p = b.show(&s);
    assert_eq!(
        (at(&p, 100, 100), at(&p, 500, 100)),
        ([255; 3], [255, 0, 0])
    );
}

/// Depth becomes a texture, its upper byte as intensity.
#[test]
fn a_copy_of_depth() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    s.bp[0x40] = 1 | 7 << 1 | 16;
    b.show(&s);
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, GREEN, false));
    s.bp[0x43] = 3;
    s.bp[0x4b] = TEXTURE >> 5;
    b.renderer.copy(&b.ram, &s, 1 << 4 | 1 << 11);
    s.bp[0x43] = 0;
    s.bp[0x4b] = SHOWN >> 5;
    with_coordinates(&mut s);
    s.bp[0x88] = 639 | 479 << 10 | 1 << 20;
    s.bp[0x94] = TEXTURE >> 5;
    (s.bp[0x30], s.bp[0x31]) = (639, 479);
    s.bp[0xc0] = 15 << 12 | 15 << 8 | 15 << 4 | 8 | 1 << 19;
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true));
    let [r, g, blue] = at(&b.show(&s), 320, 240);
    assert!(
        (127..=128).contains(&r) && r == g && g == blue,
        "{r} {g} {blue}"
    );
}

/// The game waits for a copy nobody draws with: it is in memory then, and still a texture.
#[test]
fn a_copy_for_the_game_itself() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    b.show(&s);
    b.quad(&mut s, &quad([-1.0, 1.0, 0.0, -1.0], -0.5, GREEN, false));
    s.bp[0x4b] = TEXTURE >> 5;
    // Rows of 160 blocks of 32 bytes.
    s.bp[0x4d] = 160;
    b.renderer.copy(&b.ram, &s, 4 << 4 | 1 << 11);
    assert_eq!(b.ram.word(TEXTURE), 0);
    assert_eq!(b.renderer.awaited(), 1);
    assert!(b.renderer.arrived(&b.ram));
    assert_eq!(b.renderer.awaited(), 0);
    // Green at the left, black from the 80th block on; the last row too.
    let last = TEXTURE + 119 * 160 * 32;
    for (block, want) in [(0, 0x07e0_07e0), (79, 0x07e0_07e0), (80, 0)] {
        assert_eq!(b.ram.word(TEXTURE + block * 32), want);
        assert_eq!(b.ram.word(last + block * 32 + 28), want);
    }
    s.bp[0x4b] = SHOWN >> 5;
    with_coordinates(&mut s);
    s.bp[0x88] = 639 | 479 << 10 | 4 << 20;
    s.bp[0x94] = TEXTURE >> 5;
    (s.bp[0x30], s.bp[0x31]) = (639, 479);
    s.bp[0xc0] = 15 << 12 | 15 << 8 | 15 << 4 | 8 | 1 << 19;
    b.renderer.changed();
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true));
    let p = b.show(&s);
    assert_eq!((at(&p, 100, 100), at(&p, 500, 100)), ([0, 255, 0], [0; 3]));
    // Nor what comes with every picture, until it has not come for a while.
    s.bp[0x4b] = TEXTURE >> 5;
    b.renderer.copy(&b.ram, &s, 4 << 4);
    assert_eq!(b.renderer.awaited(), 0);
    s.bp[0x4b] = SHOWN >> 5;
    for _ in 0..10 {
        b.show(&s);
    }
    // What something was drawn with is not for the game.
    s.bp[0x4b] = TEXTURE >> 5;
    b.renderer.copy(&b.ram, &s, 4 << 4);
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, true));
    assert_eq!(b.renderer.awaited(), 0);
    b.renderer.copy(&b.ram, &s, 4 << 4);
    assert_eq!(b.renderer.awaited(), 1);
    assert!(b.renderer.arrived(&b.ram));
}

#[test]
fn a_wide_picture() {
    let Some(mut b) = Bench::new() else { return };
    b.screens.widen(4.0 / 3.0);
    let mut s = plain();
    b.show(&s);
    // Cameras see more to the sides by themselves: their half is half, with a third more pixels.
    let see = |s: &mut State, kind: u32, scale: f32| {
        s.xf[0x1026] = kind;
        s.xf[0x1020] = scale.to_bits();
    };
    see(&mut s, 0, 1.0);
    s.bp[0x50] = 0x0000_00ff;
    b.quad(&mut s, &quad([-1.0, 1.0, 0.0, -1.0], -1.0, RED, false));
    let p = b.show(&s);
    assert_eq!((p.width, p.height), (853, 480));
    assert_eq!([at(&p, 2, 100), at(&p, 420, 100)], [[255, 0, 0]; 2]);
    assert_eq!(at(&p, 432, 100), [0, 0, 0]);
    // A film has its width, and black beside it instead of what was there (blue, as it was cleared).
    see(&mut s, 1, 1.0);
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, 0.0], -0.5, GREEN, false));
    // A text too, with nothing beside it.
    see(&mut s, 1, 2.0 / 640.0);
    b.quad(&mut s, &quad([-320.0, 0.0, 320.0, -1.0], -0.5, RED, false));
    let p = b.show(&s);
    assert_eq!((at(&p, 50, 100), at(&p, 800, 100)), ([0; 3], [0; 3]));
    assert_eq!(
        (at(&p, 112, 100), at(&p, 740, 100)),
        ([0, 255, 0], [0, 255, 0])
    );
    assert_eq!(
        (at(&p, 50, 300), at(&p, 112, 300), at(&p, 740, 300)),
        ([0; 3], [255, 0, 0], [255, 0, 0])
    );
    // And back: the next picture but one is as it was.
    b.screens.widen(1.0);
    b.show(&s);
    assert_eq!(b.show(&s).width, 640);
}

#[test]
fn more_pixels_while_it_runs() {
    let Some(mut b) = Bench::new() else { return };
    let mut s = plain();
    b.show(&s);
    b.screens.draw_as([3.0; 2], true);
    b.show(&s);
    b.quad(&mut s, &quad([-1.0, 1.0, 0.0, 0.0], -0.5, RED, false));
    let p = b.show(&s);
    assert_eq!((p.width, p.height), (1920, 1440));
    assert_eq!(
        (at(&p, 959, 719), at(&p, 960, 719), at(&p, 959, 720)),
        ([255, 0, 0], [0; 3], [0; 3])
    );
}

#[test]
fn what_was_left_out_shows_nothing_old() {
    let Some(mut b) = Bench::new() else { return };
    let other = SHOWN + 0x10_0000;
    let mut s = plain();
    // Two places in turn, red in the second one; from then on every other picture is left out: always that place's.
    b.show(&s);
    b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, RED, false));
    s.bp[0x4b] = other >> 5;
    b.renderer.copy(&b.ram, &s, 1 << 14 | 1 << 11);
    b.renderer.field(other);
    b.renderer.finish();
    let of = |b: &Bench| {
        let shown = b.shown.take().unwrap();
        at(
            &Renderer::pixels(&b.device, &b.queue, &shown).unwrap(),
            9,
            9,
        )
    };
    assert_eq!(of(&b), [255, 0, 0]);
    b.screens.skip(1);
    for _ in 0..3 {
        b.quad(&mut s, &quad([-1.0, 1.0, 1.0, -1.0], -0.5, GREEN, false));
        for place in [SHOWN, other] {
            s.bp[0x4b] = place >> 5;
            b.renderer.copy(&b.ram, &s, 1 << 14 | 1 << 11);
            b.renderer.field(place);
            b.renderer.finish();
            assert_eq!(of(&b), [0, 255, 0]);
        }
    }
}

const BY_BYTES: &str = "PICTURES_BY_BYTES";

/// All of this again, with a painter that is told by bytes what to do, as in a browser.
#[test]
fn the_same_by_bytes() {
    if std::env::var_os(BY_BYTES).is_some() {
        return;
    }
    let this = std::env::current_exe().unwrap();
    let run = std::process::Command::new(this)
        .env(BY_BYTES, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{said}");
}
