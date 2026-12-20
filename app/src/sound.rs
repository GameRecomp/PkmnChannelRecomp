// SPDX-License-Identifier: MIT
//! The console's sound on the way to the sound device.
//!
//! The game's thread puts in what was played in the console's time, the device takes it at its own pace. There are
//! about 60 ms between them; where the two clocks drift apart a little is left out or repeated.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Pairs of samples a second, as the device gets them.
pub const RATE: u32 = 48_000;

struct Queue {
    samples: VecDeque<f32>,
    /// It was empty: wait until there is enough again.
    filling: bool,
    /// Where between two of the console's samples the next one is, and the one before.
    at: f64,
    before: [f32; 2],
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    samples: VecDeque::new(),
    filling: true,
    at: 0.0,
    before: [0.0; 2],
});

/// How loud the player wants it, in percent.
pub static VOLUME: AtomicU32 = AtomicU32::new(100);

/// Numbers (two a pair) to begin with, and at most.
const ENOUGH: usize = RATE as usize * 2 * 60 / 1000;
const MOST: usize = ENOUGH * 4;

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the console played: left and right in turn, so many pairs a second.
pub fn put(samples: &[i16], rate: u32) {
    let mut q = queue();
    let q = &mut *q;
    // The two clocks are never quite the same: a little faster or slower, which nobody hears, keeps as much there as usual.
    let more = q.samples.len() as f64 / ENOUGH as f64 - 1.0;
    let step = f64::from(rate) / f64::from(RATE) * (1.0 + (more * 0.004).clamp(-0.004, 0.004));
    for pair in samples.as_chunks::<2>().0 {
        let now = pair.map(|s| f32::from(s) / 32768.0);
        while q.at < 1.0 {
            let t = q.at as f32;
            for side in 0..2 {
                q.samples
                    .push_back(q.before[side] + (now[side] - q.before[side]) * t);
            }
            q.at += step;
        }
        q.at -= 1.0;
        q.before = now;
    }
    // The game is ahead of the device: what is oldest goes, down to the usual.
    if q.samples.len() > MOST {
        q.samples.drain(..q.samples.len() - ENOUGH);
    }
}

/// For the device.
pub fn take(out: &mut [f32]) {
    let mut q = queue();
    if q.filling && q.samples.len() < ENOUGH {
        out.fill(0.0);
        return;
    }
    q.filling = false;
    // (Ears take half of the number for much more than half.)
    let volume = (VOLUME.load(Ordering::Relaxed) as f32 / 100.0).powi(2);
    for s in out {
        *s = volume * q.samples.pop_front().unwrap_or(0.0);
    }
    q.filling = q.samples.is_empty();
}

/// Sound as a WAV file.
pub fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for half in [1u16, 2] {
        out.extend(half.to_le_bytes());
    }
    out.extend(rate.to_le_bytes());
    out.extend((rate * 4).to_le_bytes());
    for half in [4u16, 16] {
        out.extend(half.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slower_sound_is_stretched() {
        // A steady tone of 32,000 a second is one of 48,000, and nothing comes before there is enough.
        let mut out = vec![1.0; 64];
        put(&[16384; 64], 32_000);
        take(&mut out);
        assert_eq!(out, [0.0; 64]);
        put(&vec![16384; 2 * 32_000 / 10], 32_000);
        let there = queue().samples.len();
        assert!((9_500..=9_800).contains(&there), "{there}");
        take(&mut out);
        take(&mut out);
        assert_eq!(out, [0.5; 64]);
    }

    #[test]
    fn a_wav_file_is_whole() {
        let w = wav(&[1, -1], 32_000);
        assert_eq!(
            (w.len(), &w[40..48]),
            (48, &[4, 0, 0, 0, 1, 0, 0xff, 0xff][..])
        );
    }
}
