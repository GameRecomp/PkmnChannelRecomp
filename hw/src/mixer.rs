// SPDX-License-Identifier: MIT
//! What the sound library's DSP program does: it takes a list of commands every 5 ms, plays voices out of the
//! sound memory, mixes them, and writes 160 pairs of samples.
//!
//! The program itself is not translated. The list's commands and the voices' blocks are known from notes on
//! this family of programs, and each was compared with what the game writes (docs/RESEARCH.md, "Sound").
//! Not as the original: the filter that changes pitches has the DSP's form, four samples and 128 places between two of
//! them, but numbers we calculate, as the DSP's are in the console's own memory. The delay between the ears is left
//! out: the game does not use it.

use crate::Log;
use rc_runtime::{physical, Ram};

/// Samples in a list's time, and in one of its five parts, at which voices may be changed.
const SAMPLES: usize = 160;
const PART: usize = SAMPLES / 5;

type Bus = [i32; SAMPLES];
/// Left, right, surround.
type Buses = [Bus; 3];

/// For each of its places between two samples how much is taken of the two before and the two after it, in parts of
/// 32768.
type Filter = [[i32; 4]; PLACES_BETWEEN];
const PLACES_BETWEEN: usize = 128;

pub struct Mixer {
    main: Buses,
    aux: [Buses; 2],
    /// A voice chooses one: up to 8, 12.8 or 16 kHz goes through, of a sound with 32 kHz.
    filters: [Filter; 3],
}

/// A filter that lets `part` of all a sound can have through: the ideal one's middle, let out softly.
fn filter(part: f64) -> Filter {
    use std::f64::consts::PI;
    let weight = |x: f64| {
        let ideal = if x == 0.0 {
            1.0
        } else {
            (PI * part * x).sin() / (PI * part * x)
        };
        ideal * (PI * x / 4.0).cos().powi(2)
    };
    std::array::from_fn(|i| {
        let at = i as f64 / PLACES_BETWEEN as f64;
        let w = [-1.0, 0.0, 1.0, 2.0].map(|x| weight(x - at));
        let all: f64 = w.iter().sum();
        // (What is the same everywhere stays as it is.)
        let mut w = w.map(|w| (w / all * 32768.0).round() as i32);
        w[1] += 32768 - w.iter().sum::<i32>();
        w
    })
}

impl Default for Mixer {
    fn default() -> Self {
        let silent = [[0; SAMPLES]; 3];
        Mixer {
            main: silent,
            aux: [silent; 2],
            filters: [0.5, 0.8, 1.0].map(filter),
        }
    }
}

/// A voice's block, in halves from its begin.
mod voice {
    pub const NEXT: usize = 0;
    /// How its pitch is changed, and with which of the filters.
    pub const FILTER: usize = 4;
    pub const WHICH: usize = 5;
    pub const RUNS: usize = 7;
    pub const STREAM: usize = 8;
    /// The volumes on the nine buses, each with what is added to it for each sample: left and right
    /// of the main bus, of the first and the second other one, then the three surrounds.
    pub const VOLUMES: usize = 9;
    /// How many changes there are before each part, and where they are.
    pub const CHANGES: usize = 34;
    pub const CHANGE_LIST: usize = 39;
    pub const ENVELOPE: usize = 50;
    pub const LOOPS: usize = 55;
    pub const FORMAT: usize = 56;
    pub const LOOP: usize = 57;
    pub const END: usize = 59;
    pub const AT: usize = 61;
    pub const COEFFICIENTS: usize = 63;
    pub const GAIN: usize = 79;
    pub const SCALE: usize = 80;
    pub const BEFORE: usize = 81;
    pub const RATIO: usize = 83;
    pub const FRACTION: usize = 85;
    pub const LAST: usize = 86;
    pub const LOOP_SCALE: usize = 90;
    pub const SIZE: usize = 96;
}

/// Which bus a volume is for: (main, first, second; left, right, surround).
const PLACES: [(usize, usize); 9] = [
    (0, 0),
    (0, 1),
    (1, 0),
    (1, 1),
    (2, 0),
    (2, 1),
    (2, 2),
    (0, 2),
    (1, 2),
];

const ADPCM: u16 = 0;
const PCM8: u16 = 25;
/// How a pitch is changed: with a filter (0), by lines from sample to sample, not at all.
const LINES: u16 = 1;
const AS_IT_IS: u16 = 2;

fn clamp(v: i32) -> i16 {
    v.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

struct Voice<'a> {
    b: [u16; voice::SIZE],
    sound: &'a [u8],
}

impl Voice<'_> {
    fn long(&self, at: usize) -> u32 {
        u32::from(self.b[at]) << 16 | u32::from(self.b[at + 1])
    }

    fn set_long(&mut self, at: usize, v: u32) {
        self.b[at] = (v >> 16) as u16;
        self.b[at + 1] = v as u16;
    }

    fn byte(&self, at: u32) -> u8 {
        self.sound.get(at as usize).copied().unwrap_or(0)
    }

    /// The next sample out of the sound memory. Places are counted in samples, in the packed format in
    /// half bytes, of which the first two of 16 say how the others are packed.
    fn fetch(&mut self) -> i16 {
        if self.b[voice::RUNS] == 0 {
            return 0;
        }
        let mut at = self.long(voice::AT);
        let gain = i32::from(self.b[voice::GAIN] as i16);
        let sample = match self.b[voice::FORMAT] {
            ADPCM => {
                if at & 15 == 0 {
                    self.b[voice::SCALE] = self.byte(at / 2).into();
                    at += 2;
                }
                let scale = self.b[voice::SCALE];
                let packed = self.byte(at / 2) >> (4 - 4 * (at & 1));
                let nibble = i32::from((packed << 4) as i8 >> 4) << (scale & 15);
                let c = voice::COEFFICIENTS + 2 * usize::from(scale >> 4 & 7);
                let [c1, c2] = [self.b[c], self.b[c + 1]].map(|v| i32::from(v as i16));
                let [y1, y2] =
                    [self.b[voice::BEFORE], self.b[voice::BEFORE + 1]].map(|v| i32::from(v as i16));
                clamp(((nibble << 11) + 1024 + c1 * y1 + c2 * y2) >> 11)
            }
            PCM8 => clamp(i32::from(self.byte(at) as i8) * gain),
            // 16 bits (`PCM16`).
            _ => {
                let v = i16::from_be_bytes([self.byte(2 * at), self.byte(2 * at + 1)]);
                clamp(i32::from(v) * gain >> 11)
            }
        };
        self.b[voice::BEFORE + 1] = self.b[voice::BEFORE];
        self.b[voice::BEFORE] = sample as u16;
        if at >= self.long(voice::END) {
            if self.b[voice::LOOPS] != 0 {
                at = self.long(voice::LOOP);
                self.b[voice::SCALE] = self.b[voice::LOOP_SCALE];
                // (What is written while it plays goes on as it was.)
                if self.b[voice::STREAM] == 0 {
                    self.b[voice::BEFORE] = self.b[voice::LOOP_SCALE + 1];
                    self.b[voice::BEFORE + 1] = self.b[voice::LOOP_SCALE + 2];
                }
            } else {
                self.b[voice::RUNS] = 0;
            }
        } else {
            at += 1;
        }
        self.set_long(voice::AT, at);
        sample
    }

    /// The next sample at the voice's pitch.
    fn pitched(&mut self, filters: &[Filter; 3]) -> i32 {
        if self.b[voice::FILTER] == AS_IT_IS {
            return self.fetch().into();
        }
        let mut at = u32::from(self.b[voice::FRACTION]) + self.long(voice::RATIO);
        while at >= 0x1_0000 {
            self.b
                .copy_within(voice::LAST + 1..voice::LAST + 4, voice::LAST);
            self.b[voice::LAST + 3] = self.fetch() as u16;
            at -= 0x1_0000;
        }
        self.b[voice::FRACTION] = at as u16;
        let last: [i32; 4] = std::array::from_fn(|i| (self.b[voice::LAST + i] as i16).into());
        if self.b[voice::FILTER] == LINES {
            return last[2] + ((last[3] - last[2]) * (at >> 1) as i32 >> 15);
        }
        let filter = &filters[usize::from(self.b[voice::WHICH]).min(2)];
        let weights = &filter[at as usize * PLACES_BETWEEN >> 16];
        let sum: i64 = (0..4)
            .map(|i| i64::from(last[i]) * i64::from(weights[i]))
            .sum();
        clamp((sum >> 15) as i32).into()
    }
}

impl Mixer {
    /// Do a list of commands.
    pub fn run(&mut self, ram: &Ram, sound: &[u8], list: u32, log: &mut Log) {
        let mut at = physical(list);
        let mut voices = 0;
        // (No list is as long as this: a broken one must end.)
        for _ in 0..256 {
            let half = |i: u32| ram.number(at + 2 * i, 2) as u32;
            let address = |i: u32| physical(half(i) << 16 | half(i + 1));
            let command = half(0);
            let length = match command {
                // What the buses begin with: a value, and what is added for each sample.
                0x00 => {
                    self.begin(ram, address(1));
                    3
                }
                0x02 => {
                    voices = address(1);
                    3
                }
                0x03 => {
                    self.voices(ram, sound, voices);
                    1
                }
                // One of the other buses goes to memory, where the game works on it, and what it made of it
                // the last time comes back.
                0x04 | 0x05 => {
                    write(ram, address(1), &self.aux[command as usize - 4]);
                    add(&mut self.main, ram, address(3));
                    5
                }
                0x10 => {
                    write(ram, address(1), &self.aux[1][..2]);
                    add(&mut self.main[..2], ram, address(3));
                    5
                }
                0x06 => {
                    write(ram, address(1), &self.main);
                    3
                }
                // One sound for both sides, or with one side turned around.
                0x07 | 0x11 => {
                    let mut one = [[0; SAMPLES]];
                    add(&mut one, ram, address(1));
                    let left = if command == 7 { 1 } else { -1 };
                    self.main = [one[0].map(|v| v * left), one[0], [0; SAMPLES]];
                    3
                }
                0x09 => {
                    add(&mut self.main, ram, address(1));
                    3
                }
                // Go on elsewhere.
                0x0d => {
                    at = address(1);
                    continue;
                }
                0x0e => {
                    self.finish(ram, address(1), address(3));
                    5
                }
                0x0f => return,
                _ => {
                    log.once(format!(
                        "[dsp] the sound command {command:#06x} is not known"
                    ));
                    return;
                }
            };
            at += 2 * length;
        }
    }

    fn begin(&mut self, ram: &Ram, at: u32) {
        let aux = self.aux.iter_mut().flatten();
        for (i, bus) in self.main.iter_mut().chain(aux).enumerate() {
            let at = at + 6 * i as u32;
            let mut v = ram.word(at) as i32;
            let step = i32::from(ram.number(at + 4, 2) as i16);
            for s in bus {
                *s = v;
                v = v.wrapping_add(step);
            }
        }
    }

    fn voices(&mut self, ram: &Ram, sound: &[u8], first: u32) {
        let mut at = first;
        for _ in 0..256 {
            if at == 0 {
                return;
            }
            let b = std::array::from_fn(|i| ram.number(at + 2 * i as u32, 2) as u16);
            let mut v = Voice { b, sound };
            let next = physical(v.long(voice::NEXT));
            if self.voice(ram, &mut v) {
                for (i, h) in v.b.iter().enumerate().skip(voice::RUNS) {
                    ram.set_number(at + 2 * i as u32, 2, (*h).into());
                }
            }
            at = next;
        }
    }

    /// Mix a voice's 5 ms; false if it did nothing.
    fn voice(&mut self, ram: &Ram, v: &mut Voice<'_>) -> bool {
        let mut changes = physical(v.long(voice::CHANGE_LIST));
        let mut did = false;
        for part in 0..5 {
            for _ in 0..v.b[voice::CHANGES + part] {
                let (place, value) = (ram.number(changes, 2) as usize, ram.number(changes + 2, 2));
                if let Some(p) = v.b.get_mut(place) {
                    *p = value as u16;
                }
                changes += 4;
                did = true;
            }
            if v.b[voice::RUNS] == 0 {
                continue;
            }
            did = true;
            for i in part * PART..(part + 1) * PART {
                let envelope = v.b[voice::ENVELOPE];
                let sample = v.pitched(&self.filters) * i32::from(envelope) >> 15;
                v.b[voice::ENVELOPE] = envelope.wrapping_add(v.b[voice::ENVELOPE + 1]);
                for (k, &(bus, side)) in PLACES.iter().enumerate() {
                    let at = voice::VOLUMES + 2 * k;
                    let (volume, step) = (v.b[at], v.b[at + 1]);
                    if volume | step != 0 {
                        let to = match bus {
                            0 => &mut self.main,
                            n => &mut self.aux[n - 1],
                        };
                        to[side][i] += sample * i32::from(volume) >> 15;
                        v.b[at] = volume.wrapping_add(step);
                    }
                }
            }
        }
        did
    }

    /// The surround goes to memory for the next time, left and right as 16 bits to where they are played from.
    fn finish(&self, ram: &Ram, surround: u32, to: u32) {
        write(ram, surround, &self.main[2..]);
        let mut out = Vec::with_capacity(SAMPLES * 4);
        for (l, r) in self.main[0].iter().zip(&self.main[1]) {
            out.extend(clamp(*r).to_be_bytes());
            out.extend(clamp(*l).to_be_bytes());
        }
        ram.write(to, &out);
    }
}

fn write(ram: &Ram, at: u32, buses: &[Bus]) {
    let bytes: Vec<u8> = buses
        .iter()
        .flatten()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    ram.write(at, &bytes);
}

fn add(buses: &mut [Bus], ram: &Ram, at: u32) {
    let mut bytes = vec![0; buses.len() * SAMPLES * 4];
    ram.read(at, &mut bytes);
    for (v, b) in buses.iter_mut().flatten().zip(bytes.as_chunks::<4>().0) {
        *v = v.wrapping_add(i32::from_be_bytes(*b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCM16: u16 = 10;

    const LIST: u32 = 0x1000;
    const VOICE: u32 = 0x2000;
    const OUT: u32 = 0x3000;

    fn set(ram: &Ram, at: u32, halves: &[u16]) {
        for (i, h) in halves.iter().enumerate() {
            ram.set_number(at + 2 * i as u32, 2, (*h).into());
        }
    }

    /// A voice of 16 bits from sample 16 to 31, left loud, right half.
    fn playing(ram: &Ram) -> Vec<u8> {
        set(
            ram,
            LIST,
            &[
                0,
                0,
                0x4000,
                2,
                0,
                VOICE as u16,
                3,
                0xe,
                0,
                0x5000,
                0,
                OUT as u16,
                0xf,
            ],
        );
        let mut b = [0; voice::SIZE];
        b[voice::FILTER] = AS_IT_IS;
        b[voice::RUNS] = 1;
        (b[voice::VOLUMES], b[voice::VOLUMES + 2]) = (0x8000, 0x4000);
        b[voice::ENVELOPE] = 0x8000;
        b[voice::FORMAT] = PCM16;
        b[voice::GAIN] = 0x800;
        (b[voice::LOOP + 1], b[voice::END + 1], b[voice::AT + 1]) = (20, 31, 16);
        set(ram, VOICE, &b);
        (0..64u16).flat_map(|i| (i * 100).to_be_bytes()).collect()
    }

    fn sample(ram: &Ram, i: u32) -> (i16, i16) {
        let at = OUT + 4 * i;
        (ram.number(at + 2, 2) as i16, ram.number(at, 2) as i16)
    }

    #[test]
    fn a_voice_plays_and_ends() {
        let (ram, mut log) = (Ram::default(), Log::default());
        let sound = playing(&ram);
        Mixer::default().run(&ram, &sound, LIST, &mut log);
        assert_eq!(sample(&ram, 0), (1600, 800));
        assert_eq!(sample(&ram, 15), (3100, 1550));
        assert_eq!(sample(&ram, 16), (0, 0));
        assert_eq!(ram.number(VOICE + 2 * voice::RUNS as u32, 2), 0);
    }

    #[test]
    fn a_loop_goes_on_where_it_was() {
        let (ram, mut log) = (Ram::default(), Log::default());
        let sound = playing(&ram);
        ram.set_number(VOICE + 2 * voice::LOOPS as u32, 2, 1);
        let mut m = Mixer::default();
        m.run(&ram, &sound, LIST, &mut log);
        assert_eq!(sample(&ram, 16).0, 2000);
        // 160 samples: 16, then 12 times 12.
        assert_eq!(ram.word(VOICE + 2 * voice::AT as u32), 20);
        m.run(&ram, &sound, LIST, &mut log);
        assert_eq!(sample(&ram, 0).0, 2000);
    }

    #[test]
    fn half_the_pitch_is_between_the_samples() {
        let (ram, mut log) = (Ram::default(), Log::default());
        let sound = playing(&ram);
        set(&ram, VOICE + 2 * voice::FILTER as u32, &[LINES]);
        set(&ram, VOICE + 2 * voice::RATIO as u32, &[0, 0x8000]);
        Mixer::default().run(&ram, &sound, LIST, &mut log);
        assert_eq!([4, 5, 6].map(|i| sample(&ram, i).0), [1650, 1700, 1750]);
    }

    #[test]
    fn the_filter_lets_low_sounds_through_and_not_high_ones() {
        for (f, part) in [0.5, 0.8, 1.0].map(filter).iter().zip([0.22, 0.62, 1.0]) {
            for w in f {
                assert_eq!(w.iter().sum::<i32>(), 32768);
            }
            // The same both ways.
            assert!((0..4).all(|i| (f[32][i] - f[96][3 - i]).abs() <= 3));
            // The highest a sound can have: one up, one down.
            let high = f64::from(f[0][1] - f[0][0] - f[0][2] + f[0][3]) / 32768.0;
            assert!((high - part).abs() < 0.01, "{high}");
        }
        // All of it, at a sample itself.
        assert_eq!(filter(1.0)[0], [0, 32768, 0, 0]);
    }

    #[test]
    fn half_the_pitch_through_the_filter() {
        let (ram, mut log) = (Ram::default(), Log::default());
        let sound = playing(&ram);
        set(&ram, VOICE + 2 * voice::FILTER as u32, &[0, 1]);
        set(&ram, VOICE + 2 * voice::RATIO as u32, &[0, 0x8000]);
        Mixer::default().run(&ram, &sound, LIST, &mut log);
        // As by lines, a sample later: it knows two samples ahead.
        let got = [8, 9, 10].map(|i| sample(&ram, i).0);
        assert!(
            got.iter()
                .zip([1750, 1800, 1850])
                .all(|(g, w)| (g - w).abs() <= 1),
            "{got:?}"
        );
    }

    #[test]
    fn packed_samples() {
        // One block: shifted by 8, the first pair of coefficients; nibbles 1, -1, 0.
        let sound = [0x08, 0x1f, 0, 0, 0, 0, 0, 0];
        let mut b = [0; voice::SIZE];
        (b[voice::RUNS], b[voice::FORMAT], b[voice::END + 1]) = (1, ADPCM, 15);
        b[voice::COEFFICIENTS] = 0x800;
        let mut v = Voice { b, sound: &sound };
        // Each adds to the one before.
        assert_eq!([0; 3].map(|_: i32| v.fetch()), [256, 0, 0]);
        assert_eq!(v.long(voice::AT), 5);
    }
}
