//! Output meter: behaviour (peak hold, clip latch) and sample-accurate measurement.

/// Peak-hold time for the meter's recent-peak marker (Audacity: "the last few seconds").
pub const PEAK_HOLD_SECS: f64 = 3.0;
/// Meter refresh rate (Audacity default).
pub const METER_HZ: f64 = 30.0;
/// Bottom of the meter's dB scale.
pub const METER_MIN_DB: f64 = -60.0;
/// Consecutive samples at or above full scale that count as clipping (Audacity: 4).
pub const CLIP_RUN: u32 = 4;

/// One meter channel, in linear amplitude (1.0 = 0 dBFS).
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterChannel {
    pub peak: f32,
    pub rms: f32,
    /// Highest peak in the last [`PEAK_HOLD_SECS`].
    pub hold: f32,
    hold_at: f64,
    /// Stays lit until the next playback starts.
    pub clipped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub channels: [MeterChannel; 2],
}

impl Meter {
    /// Call when playback starts: clears the clip indicators and peak hold.
    pub fn reset(&mut self) {
        *self = Meter::default();
    }

    /// Call when playback stops: bars drop and the peak-hold marker clears.
    /// Clip indicators stay lit.
    pub fn stop(&mut self) {
        for c in &mut self.channels {
            c.peak = 0.0;
            c.rms = 0.0;
            c.hold = 0.0;
        }
    }

    /// Feed one meter update. `now` is a monotonic time in seconds.
    pub fn update(&mut self, levels: [Levels; 2], now: f64) {
        for (c, l) in self.channels.iter_mut().zip(levels) {
            c.peak = l.peak;
            c.rms = l.rms;
            if l.peak >= c.hold || now - c.hold_at > PEAK_HOLD_SECS {
                c.hold = l.peak;
                c.hold_at = now;
            }
            c.clipped |= l.clipped;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Levels {
    pub peak: f32,
    pub rms: f32,
    pub clipped: bool,
}

/// Measures every output sample on the audio thread, so no short peak is missed between redraws.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterTap {
    peak: [f32; 2],
    sum_sq: [f64; 2],
    frames: u64,
    run: [u32; 2],
    clipped: [bool; 2],
}

impl MeterTap {
    pub fn push(&mut self, frame: [f32; 2]) {
        for (ch, &v) in frame.iter().enumerate() {
            let a = v.abs();
            self.peak[ch] = self.peak[ch].max(a);
            self.sum_sq[ch] += (a * a) as f64;
            if a >= 1.0 {
                self.run[ch] += 1;
                if self.run[ch] >= CLIP_RUN {
                    self.clipped[ch] = true;
                }
            } else {
                self.run[ch] = 0;
            }
        }
        self.frames += 1;
    }

    /// Merge another tap's readings (taken later) into this one.
    pub fn merge(&mut self, o: &MeterTap) {
        for ch in 0..2 {
            self.peak[ch] = self.peak[ch].max(o.peak[ch]);
            self.sum_sq[ch] += o.sum_sq[ch];
            self.clipped[ch] |= o.clipped[ch];
        }
        self.frames += o.frames;
    }

    pub fn is_empty(&self) -> bool {
        self.frames == 0
    }

    /// Readings since the last take. Clipping runs continue across takes.
    pub fn take(&mut self) -> MeterTap {
        let out = *self;
        *self = MeterTap {
            run: self.run,
            ..Default::default()
        };
        out
    }

    pub fn levels(&self) -> [Levels; 2] {
        std::array::from_fn(|ch| Levels {
            peak: self.peak[ch],
            rms: (self.sum_sq[ch] / self.frames.max(1) as f64).sqrt() as f32,
            clipped: self.clipped[ch],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_hold_expires_and_clip_latches() {
        let mut m = Meter::default();
        let l = |p: f32| {
            [Levels {
                peak: p,
                rms: p,
                clipped: p > 1.0,
            }; 2]
        };
        m.update(l(1.2), 0.0);
        m.update(l(0.5), 1.0);
        assert_eq!(m.channels[0].hold, 1.2);
        m.update(l(0.5), 4.0);
        assert_eq!(m.channels[0].hold, 0.5);
        assert!(m.channels[0].clipped);
        m.stop();
        assert!(m.channels[0].clipped);
        m.reset();
        assert!(!m.channels[0].clipped);
    }

    #[test]
    fn clipping_needs_four_in_a_row_across_takes() {
        let mut t = MeterTap::default();
        for v in [1.0, 1.0, 1.0, 0.5, 1.0, 1.0] {
            t.push([v, 0.0]);
        }
        assert!(!t.take().levels()[0].clipped);
        t.push([1.0, 0.0]);
        t.push([1.0, 0.0]);
        let l = t.take().levels();
        assert!(l[0].clipped && !l[1].clipped);
    }
}
