// SPDX-License-Identifier: MIT
//! The sound on the Switch, through libnx's audout: 48 kHz stereo of 16 bits in buffers of whole
//! pages. A thread of its own asks for the samples, brings them to that rate and keeps three buffers
//! queued.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Gives the device its samples: stereo, interleaved, -1 to 1.
type Source = fn(&mut [f32]);

/// libnx's `AudioOutBuffer` (services/audout.h).
#[repr(C)]
struct AudioOutBuffer {
    next: *mut AudioOutBuffer,
    buffer: *mut c_void,
    buffer_size: u64,
    data_size: u64,
    data_offset: u64,
}

unsafe extern "C" {
    fn audoutInitialize() -> u32;
    fn audoutExit();
    fn audoutStartAudioOut() -> u32;
    fn audoutStopAudioOut() -> u32;
    fn audoutAppendAudioOutBuffer(buffer: *mut AudioOutBuffer) -> u32;
    fn audoutWaitPlayFinish(released: *mut *mut AudioOutBuffer, count: *mut u32, ns: u64) -> u32;
}

const OUT_RATE: u32 = 48_000;
/// Pairs of samples in a buffer: 8 KiB, two pages, about 43 ms.
const FRAMES: usize = 2048;
const BUFFERS: usize = 3;

#[repr(C, align(4096))]
struct Samples([i16; FRAMES * 2]);

/// Sound that plays for as long as this is kept.
pub struct Audio {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Audio {
    pub(crate) fn new(rate: u32, source: Source) -> Result<Audio, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let told = stop.clone();
        let thread = std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || play(rate, source, &told))
            .map_err(|e| format!("the sound's thread: {e}"))?;
        Ok(Audio {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The source's samples at audout's rate, on a line between the source's.
struct Resampler {
    source: Source,
    from: Vec<f32>,
    /// Where in `from` the next pair is.
    at: f64,
    step: f64,
}

impl Resampler {
    fn fill(&mut self, out: &mut [i16]) {
        for pair in out.chunks_exact_mut(2) {
            while self.at as usize + 1 >= self.from.len() / 2 {
                let keep = self.from.split_off(self.at as usize * 2);
                self.at -= self.at.floor();
                self.from = keep;
                let had = self.from.len();
                self.from.resize(had + 1024, 0.0);
                (self.source)(&mut self.from[had..]);
            }
            let k = self.at as usize;
            let t = (self.at - k as f64) as f32;
            for (c, s) in pair.iter_mut().enumerate() {
                let (a, b) = (self.from[2 * k + c], self.from[2 * k + 2 + c]);
                *s = ((a + (b - a) * t).clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            self.at += self.step;
        }
    }
}

fn play(rate: u32, source: Source, stop: &AtomicBool) {
    // SAFETY: plain calls into libnx.
    if unsafe { audoutInitialize() != 0 || audoutStartAudioOut() != 0 } {
        eprintln!("[audio] audout cannot be opened");
        return;
    }
    let mut resampler = Resampler {
        source,
        from: vec![0.0; 2],
        at: 0.0,
        step: f64::from(rate) / f64::from(OUT_RATE),
    };
    let samples: Vec<*mut Samples> = (0..BUFFERS)
        .map(|_| Box::into_raw(Box::new(Samples([0; FRAMES * 2]))))
        .collect();
    let mut buffers: Vec<AudioOutBuffer> = samples
        .iter()
        .map(|&s| AudioOutBuffer {
            next: std::ptr::null_mut(),
            buffer: s.cast(),
            buffer_size: size_of::<Samples>() as u64,
            data_size: size_of::<Samples>() as u64,
            data_offset: 0,
        })
        .collect();
    let first = buffers.as_mut_ptr();
    let mut queue = |b: *mut AudioOutBuffer| {
        // SAFETY: `b` is one of `buffers`, not queued now: its samples are ours to write.
        unsafe {
            resampler.fill(&mut (*(*b).buffer.cast::<Samples>()).0);
            audoutAppendAudioOutBuffer(b);
        }
    };
    for k in 0..BUFFERS {
        // SAFETY: there are so many.
        queue(unsafe { first.add(k) });
    }
    while !stop.load(Ordering::Relaxed) {
        let (mut released, mut count) = (std::ptr::null_mut(), 0);
        // SAFETY: both are there for the answer.
        let r = unsafe { audoutWaitPlayFinish(&mut released, &mut count, 200_000_000) };
        if r == 0 && count > 0 && !released.is_null() {
            queue(released);
        }
    }
    // SAFETY: after the stop nothing is played from the buffers any more.
    unsafe {
        audoutStopAudioOut();
        audoutExit();
        for s in samples {
            drop(Box::from_raw(s));
        }
    }
}
