//! Multi-resolution waveform summary (min, max and RMS per block), for drawing and metering.

/// Summary of a run of samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bin {
    pub min: f32,
    pub max: f32,
    /// Mean of squared samples. RMS = sqrt(mean_sq).
    pub mean_sq: f32,
}

impl Bin {
    pub fn rms(&self) -> f32 {
        self.mean_sq.sqrt()
    }

    pub fn peak(&self) -> f32 {
        self.max.abs().max(self.min.abs())
    }

    fn merge(bins: &[Bin]) -> Bin {
        let mut out = Bin {
            min: f32::MAX,
            max: f32::MIN,
            mean_sq: 0.0,
        };
        for b in bins {
            out.min = out.min.min(b.min);
            out.max = out.max.max(b.max);
            out.mean_sq += b.mean_sq;
        }
        out.mean_sq /= bins.len().max(1) as f32;
        out
    }
}

/// Frames per bin at the finest level; each coarser level is `FACTOR` times larger.
const BASE_BLOCK: usize = 64;
const FACTOR: usize = 8;
const LEVELS: usize = 4;

struct Level {
    block: usize,
    /// Per channel.
    bins: Vec<Vec<Bin>>,
}

pub struct Waveform {
    pub sample_rate: u32,
    pub channels: usize,
    pub frames: u64,
    levels: Vec<Level>,
}

impl Waveform {
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.sample_rate as f64
    }

    /// Summary of channel `ch` between two times in the source (seconds).
    /// Returns `None` if the range is outside the file.
    pub fn summary(&self, ch: usize, from: f64, to: f64) -> Option<Bin> {
        let ch = ch.min(self.channels.saturating_sub(1));
        let sr = self.sample_rate as f64;
        let (f0, f1) = ((from.max(0.0) * sr) as usize, (to.max(0.0) * sr) as usize);
        let span = f1.saturating_sub(f0).max(1);
        // Coarsest level whose bins are no wider than the requested span.
        let level = self
            .levels
            .iter()
            .rev()
            .find(|l| l.block <= span)
            .unwrap_or(&self.levels[0]);
        let bins = &level.bins[ch];
        let i0 = f0 / level.block;
        let i1 = f1.div_ceil(level.block).max(i0 + 1).min(bins.len());
        (i0 < i1).then(|| Bin::merge(&bins[i0..i1]))
    }
}

/// Builds a [`Waveform`] from interleaved samples, chunk by chunk.
pub(crate) struct WaveformBuilder {
    sample_rate: u32,
    channels: usize,
    frames: u64,
    base: Vec<Vec<Bin>>,
    acc: Vec<Bin>,
    acc_len: usize,
}

impl WaveformBuilder {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        WaveformBuilder {
            sample_rate,
            channels,
            frames: 0,
            base: vec![Vec::new(); channels],
            acc: vec![
                Bin {
                    min: f32::MAX,
                    max: f32::MIN,
                    mean_sq: 0.0
                };
                channels
            ],
            acc_len: 0,
        }
    }

    /// `interleaved` holds frames with the builder's channel count.
    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            for (b, &s) in self.acc.iter_mut().zip(frame) {
                b.min = b.min.min(s);
                b.max = b.max.max(s);
                b.mean_sq += s * s;
            }
            self.acc_len += 1;
            self.frames += 1;
            if self.acc_len == BASE_BLOCK {
                self.flush();
            }
        }
    }

    fn flush(&mut self) {
        if self.acc_len == 0 {
            return;
        }
        for (ch, b) in self.acc.iter_mut().enumerate() {
            b.mean_sq /= self.acc_len as f32;
            self.base[ch].push(*b);
            *b = Bin {
                min: f32::MAX,
                max: f32::MIN,
                mean_sq: 0.0,
            };
        }
        self.acc_len = 0;
    }

    pub fn finish(mut self) -> Waveform {
        self.flush();
        let mut levels = vec![Level {
            block: BASE_BLOCK,
            bins: self.base,
        }];
        for _ in 1..LEVELS {
            let prev = levels.last().unwrap();
            let bins = prev
                .bins
                .iter()
                .map(|c| c.chunks(FACTOR).map(Bin::merge).collect())
                .collect();
            levels.push(Level {
                block: prev.block * FACTOR,
                bins,
            });
        }
        Waveform {
            sample_rate: self.sample_rate,
            channels: self.channels,
            frames: self.frames,
            levels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_finds_peak_at_any_zoom() {
        let mut b = WaveformBuilder::new(1000, 1);
        let mut s = vec![0.0f32; 10_000];
        s[5_000] = 0.9;
        b.push(&s);
        let w = b.finish();
        assert_eq!(w.summary(0, 0.0, 10.0).unwrap().max, 0.9);
        assert_eq!(w.summary(0, 4.99, 5.01).unwrap().max, 0.9);
        assert_eq!(w.summary(0, 0.0, 1.0).unwrap().max, 0.0);
        assert!(w.summary(0, 20.0, 21.0).is_none());
    }
}
