// SPDX-License-Identifier: MIT
//! The sound device.

use sdl3::audio::{AudioCallback, AudioFormat, AudioSpec, AudioStream, AudioStreamWithCallback};

/// Gives the device its samples: stereo, interleaved, -1 to 1.
type Source = fn(&mut [f32]);

struct Feeder {
    source: Source,
    block: Vec<f32>,
}

impl AudioCallback<f32> for Feeder {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        // Whole pairs of samples.
        let n = (requested.max(0) as usize).next_multiple_of(2);
        self.block.resize(n, 0.0);
        (self.source)(&mut self.block);
        if let Err(e) = stream.put_data_f32(&self.block) {
            eprintln!("[audio] {e}");
        }
    }
}

/// Sound that plays for as long as this is kept.
pub struct Audio(#[allow(dead_code)] AudioStreamWithCallback<Feeder>);

impl Audio {
    pub(crate) fn new(
        sdl: &sdl3::AudioSubsystem,
        rate: u32,
        source: Source,
    ) -> Result<Audio, String> {
        let spec = AudioSpec {
            freq: Some(rate as i32),
            channels: Some(2),
            format: Some(AudioFormat::f32_sys()),
        };
        let feeder = Feeder {
            source,
            block: Vec::new(),
        };
        let stream = sdl
            .open_playback_stream(&spec, feeder)
            .map_err(|e| format!("the sound device: {e}"))?;
        stream.resume().map_err(|e| format!("the sound: {e}"))?;
        Ok(Audio(stream))
    }
}
