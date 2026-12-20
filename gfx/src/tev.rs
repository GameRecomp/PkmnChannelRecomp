// SPDX-License-Identifier: MIT
//! The TEV's settings as a fragment shader: up to 16 stages, each of which mixes colours in whole numbers.

use rc_hw::gx::State;
use std::fmt::Write;

/// Everything of the registers the shader depends on: one shader for each of these.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    stages: Vec<Stage>,
    /// The swap tables: which of red, green, blue and alpha goes where.
    swaps: [[u8; 4]; 4],
    /// The two comparisons of alpha, and how they are put together.
    alpha: [u8; 3],
    /// How a texture changes the depth (0: not, 1: added, 2: instead), and its kind.
    depth: [u8; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Stage {
    /// (the texture unit, the coordinate).
    texture: Option<(u8, u8)>,
    channel: u8,
    /// The settings for colour and alpha, as in the registers.
    colour: u32,
    alpha: u32,
    /// Which constants.
    constants: [u8; 2],
}

impl Key {
    pub fn of(state: &State) -> Key {
        let bp = &state.bp;
        let count = (bp[0] >> 10 & 15) as usize + 1;
        let coordinates = bp[0] & 15;
        let stage = |i: usize| {
            let order = bp[0x28 + i / 2] >> (12 * (i & 1));
            let constants = bp[0xf6 + i / 2] >> (4 + 10 * (i & 1));
            let (unit, coordinate) = ((order & 7) as u8, (order >> 3 & 7) as u8);
            let on = order & 0x40 != 0 && u32::from(coordinate) < coordinates;
            Stage {
                texture: on.then_some((unit, coordinate)),
                channel: (order >> 7 & 7) as u8,
                colour: bp[0xc0 + 2 * i] & 0xff_ffff,
                alpha: bp[0xc1 + 2 * i] & 0xff_ffff,
                constants: [(constants & 31) as u8, (constants >> 5 & 31) as u8],
            }
        };
        let swap = |i: usize| {
            let (first, second) = (bp[0xf6 + 2 * i], bp[0xf7 + 2 * i]);
            [first & 3, first >> 2 & 3, second & 3, second >> 2 & 3].map(|v| v as u8)
        };
        let compare = bp[0xf3];
        let depth = bp[0xf5];
        Key {
            stages: (0..count).map(stage).collect(),
            swaps: std::array::from_fn(swap),
            alpha: [compare >> 16 & 7, compare >> 19 & 7, compare >> 22 & 3].map(|v| v as u8),
            depth: [(depth >> 2 & 3) as u8, (depth & 3) as u8],
        }
    }

    /// The texture unit and the coordinate of each stage.
    pub fn textures(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        let stages = self.stages.iter().enumerate();
        stages.filter_map(|(i, s)| s.texture.map(|(u, c)| (i, u.into(), c.into())))
    }

    /// Whether the shader says the depth: it must not be compared before.
    fn says_depth(&self) -> bool {
        self.depth[0] != 0 && self.textures().next().is_some()
    }

    pub fn shader(&self) -> String {
        let mut s = String::from(include_str!("common.wgsl"));
        s.push_str("struct Pixel {\n  @location(0) colour: vec4<f32>,\n");
        if self.says_depth() {
            s.push_str("  @builtin(frag_depth) depth: f32,\n");
        }
        s.push_str("}\n\n@fragment\nfn fragment(in: Vertex) -> Pixel {\n");
        s.push_str("  var r0 = u.colours[0]; var r1 = u.colours[1]; var r2 = u.colours[2]; var r3 = u.colours[3];\n");
        s.push_str("  let lit0 = whole(in.colour0); let lit1 = whole(in.colour1);\n  var t = vec4<i32>(0);\n");
        for (i, stage) in self.stages.iter().enumerate() {
            self.stage(&mut s, i, stage);
        }
        // What the last stage made is the pixel, wherever it put it.
        let last = self.stages.last().expect("there is one");
        let (colour, alpha) = (last.colour >> 22 & 3, last.alpha >> 22 & 3);
        let _ = writeln!(
            s,
            "  let out = vec4<i32>(r{colour}.rgb, r{alpha}.a) & vec4<i32>(255);"
        );
        let test = |how: u8, n: &str| match how {
            0 => "false".into(),
            7 => "true".into(),
            n2 => format!(
                "out.a {} u.references.{n}",
                ["", "<", "==", "<=", ">", "!=", ">="][usize::from(n2)]
            ),
        };
        let (x, y) = (test(self.alpha[0], "x"), test(self.alpha[1], "y"));
        let how = ["&&", "||", "!=", "=="][usize::from(self.alpha[2])];
        if !(self.alpha[0] == 7 && (self.alpha[1] == 7 || self.alpha[2] == 1)) {
            let _ = writeln!(s, "  if !(({x}) {how} ({y})) {{ discard; }}");
        }
        s.push_str("  var p: Pixel;\n  p.colour = vec4<f32>(out) / 255.0;\n");
        if self.says_depth() {
            let value = match self.depth[1] {
                0 => "t.r",
                1 => "(t.a << 8u) + t.r",
                _ => "(t.r << 16u) + (t.g << 8u) + t.b",
            };
            let own = if self.depth[0] == 1 {
                " + i32(in.position.z * 16777215.0)"
            } else {
                ""
            };
            let _ = writeln!(
                s,
                "  p.depth = f32(({value} + u.references.z{own}) & 0xffffff) / 16777215.0;"
            );
        }
        s.push_str("  return p;\n}\n");
        s
    }

    fn swap(&self, which: u32) -> String {
        let of = |&v: &u8| b"rgba"[usize::from(v)] as char;
        self.swaps[which as usize].iter().map(of).collect()
    }

    fn stage(&self, s: &mut String, i: usize, stage: &Stage) {
        let (c, a) = (stage.colour, stage.alpha);
        let _ = writeln!(s, "  {{ // {i}");
        if let Some((unit, coordinate)) = stage.texture {
            let _ = writeln!(
                s,
                "    t = whole(textureSampleBias(texture{unit}, sampler{unit}, in.coordinate{coordinate}.xy / in.coordinate{coordinate}.z * u.scales[{i}].xy, u.scales[{i}].z)).{};",
                self.swap(a >> 2 & 3)
            );
        }
        let lit = match stage.channel {
            0 => "lit0",
            1 => "lit1",
            _ => "vec4<i32>(0)",
        };
        let _ = writeln!(s, "    let l = {lit}.{};", self.swap(a & 3));
        let _ = writeln!(
            s,
            "    let k = vec4<i32>({}, {});",
            constant(stage.constants[0], true),
            constant(stage.constants[1], false)
        );
        let colour = |n: u32| {
            [
                "r0.rgb",
                "r0.aaa",
                "r1.rgb",
                "r1.aaa",
                "r2.rgb",
                "r2.aaa",
                "r3.rgb",
                "r3.aaa",
                "t.rgb",
                "t.aaa",
                "l.rgb",
                "l.aaa",
                "vec3<i32>(255)",
                "vec3<i32>(128)",
                "k.rgb",
                "vec3<i32>(0)",
            ][(n & 15) as usize]
        };
        let alpha =
            |n: u32| ["r0.a", "r1.a", "r2.a", "r3.a", "t.a", "l.a", "k.a", "0"][(n & 7) as usize];
        // (Three of the four are taken as 8 bits, the fourth with its sign.)
        let _ = writeln!(
            s,
            "    let a = vec4<i32>({}, {}) & vec4<i32>(255);\n    let b = vec4<i32>({}, {}) & vec4<i32>(255);\n    let c = vec4<i32>({}, {}) & vec4<i32>(255);\n    let d = vec4<i32>({}, {});",
            colour(c >> 12),
            alpha(a >> 13),
            colour(c >> 8),
            alpha(a >> 10),
            colour(c >> 4),
            alpha(a >> 7),
            colour(c),
            alpha(a >> 4),
        );
        let to = |w: u32| w >> 22 & 3;
        let _ = writeln!(
            s,
            "    let x = {};\n    let y = {};",
            mix(c, "rgb", "vec3<i32>"),
            mix(a, "a", "i32")
        );
        let _ = writeln!(s, "    r{} = vec4<i32>(x, r{}.a);", to(c), to(c));
        let _ = writeln!(s, "    r{}.a = y;\n  }}", to(a));
    }
}

/// A stage's calculation for colour (`rgb`) or alpha (`a`).
fn mix(w: u32, part: &str, kind: &str) -> String {
    let (bias, subtract, clamp, scale) = (w >> 16 & 3, w >> 18 & 1, w >> 19 & 1, w >> 20 & 3);
    let v = if bias == 3 {
        // A comparison: `c` is added if it holds.
        let sign = if subtract != 0 { "==" } else { ">" };
        let sum = |v: &str| match scale {
            0 => format!("{v}.r"),
            1 => format!("({v}.r + ({v}.g << 8u))"),
            _ => format!("({v}.r + ({v}.g << 8u) + ({v}.b << 16u))"),
        };
        let holds = if scale == 3 {
            format!("a.{part} {sign} b.{part}")
        } else {
            format!("{} {sign} {}", sum("a"), sum("b"))
        };
        format!("d.{part} + select({kind}(0), c.{part}, {holds})")
    } else {
        let bias = ["", " + 128", " - 128"][bias as usize];
        let (up, round, down) = match scale {
            1 => (" * 2", " + 128", ""),
            2 => (" * 4", " + 128", ""),
            3 => ("", "", " / 2"),
            _ => ("", " + 128", ""),
        };
        let sign = if subtract != 0 { "-" } else { "+" };
        let parts = format!("mixed(a.{part}, b.{part}, c.{part})");
        let one = |v: &str| {
            if kind == "i32" {
                v.to_string()
            } else {
                format!("vec3<i32>({v})")
            }
        };
        let eight = if kind == "i32" { "8u" } else { "vec3<u32>(8u)" };
        let (bias, round) = (
            if bias.is_empty() {
                String::new()
            } else {
                format!("{}{}", &bias[..3], one(&bias[3..]))
            },
            if round.is_empty() {
                String::new()
            } else {
                format!(" + {}", one("128"))
            },
        );
        let parts = if kind == "i32" {
            parts
        } else {
            format!("mixed3(a.{part}, b.{part}, c.{part})")
        };
        let sum = format!("(d.{part}{bias}){up} {sign} (({parts}{up}{round}) >> {eight})");
        if down.is_empty() {
            sum
        } else if kind == "i32" {
            format!("({sum}) >> 1u")
        } else {
            format!("({sum}) >> vec3<u32>(1u)")
        }
    };
    let (least, most) = if clamp != 0 { (0, 255) } else { (-1024, 1023) };
    format!("clamp({v}, {kind}({least}), {kind}({most}))")
}

/// A stage's constant: a part of one, or one of the four registers or of their parts.
fn constant(n: u8, colour: bool) -> String {
    let all = |v: String| if colour { format!("vec3<i32>({v})") } else { v };
    match n {
        0..=7 => all([255, 223, 191, 159, 128, 96, 64, 32][usize::from(n)].to_string()),
        12..=15 if colour => format!("u.constants[{}].rgb", n - 12),
        16..=31 => {
            let part = b"rgba"[usize::from(n - 16) / 4] as char;
            all(format!("u.constants[{}].{part}", (n - 16) % 4))
        }
        _ => all("0".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One stage: the texture times the light, as the SDK's usual setting has it.
    pub fn times(state: &mut State) {
        state.bp[0] = 1;
        state.bp[0x28] = 0x40;
        // zero, texture, light, zero; 8 bits; to the first register
        state.bp[0xc0] = 15 << 12 | 8 << 8 | 10 << 4 | 15 | 1 << 19;
        state.bp[0xc1] = 7 << 13 | 4 << 10 | 5 << 7 | 7 << 4 | 1 << 19;
        state.bp[0xf3] = 7 << 16 | 7 << 19;
        (state.bp[0xf6], state.bp[0xf7]) = (4, 14);
    }

    #[test]
    fn the_key_has_what_the_shader_needs() {
        let mut s = State::default();
        times(&mut s);
        let key = Key::of(&s);
        assert_eq!(key.textures().collect::<Vec<_>>(), [(0, 0, 0)]);
        let shader = key.shader();
        assert!(!shader.contains("discard"), "{shader}");
        assert_eq!(key, Key::of(&s));
        // Only pixels with more alpha than the first reference.
        s.bp[0xf3] = 4 << 16 | 7 << 19 | 10;
        assert!(Key::of(&s).shader().contains("discard"));
    }
}
