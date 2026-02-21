// use crate::core::frame::PooledBuffer;

#[derive(Clone)]
pub struct AudioFrame {
    pub samples: u32,
    pub channels: u32,
    pub sample_rate: u32,
    pub data: Vec<f32>, // Planar or Interleaved? Usually NDI is planar, DeckLink is interleaved.
    pub timestamp: i64, // NDI 100ns units
}

impl AudioFrame {
    pub fn new(samples: u32, channels: u32, sample_rate: u32) -> Self {
        Self {
            samples,
            channels,
            sample_rate,
            data: vec![0.0; (samples * channels) as usize],
            timestamp: 0,
        }
    }

    /// High-quality (Linear Interpolation) Resampling to 48kHz
    pub fn resample_to_48k(&self) -> Self {
        if self.sample_rate == 48000 {
            return self.clone();
        }

        let ratio = 48000.0 / self.sample_rate as f32;
        let out_samples = (self.samples as f32 * ratio) as u32;
        let mut out_data = Vec::with_capacity((out_samples * self.channels) as usize);

        for i in 0..out_samples {
            let src_pos = i as f32 / ratio;
            let idx_low = src_pos.floor() as usize;
            let idx_high = (idx_low + 1).min((self.samples - 1) as usize);
            let frac = src_pos - idx_low as f32;

            for chan in 0..self.channels as usize {
                let sample_low = self.data[idx_low * self.channels as usize + chan];
                let sample_high = self.data[idx_high * self.channels as usize + chan];
                let interpolated = sample_low * (1.0 - frac) + sample_high * frac;
                out_data.push(interpolated);
            }
        }

        Self {
            samples: out_samples,
            channels: self.channels,
            sample_rate: 48000,
            data: out_data,
            timestamp: self.timestamp,
        }
    }
}
