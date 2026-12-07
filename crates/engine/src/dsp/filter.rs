//! Per-track low/high-pass filter knob (Pioneer-style): a resonant 2-pole state-variable
//! filter (Simper's TPT form), which stays stable and smooth while the cutoff sweeps.

use dj_core::mixer::{PassKind, channel_filter, filter::Q};

#[derive(Clone, Default)]
pub(crate) struct TrackFilter {
    /// Integrator states per channel.
    s: [[f64; 2]; 2],
    /// Knob value at the end of the last block (`None` = was off).
    last: Option<f64>,
}

impl TrackFilter {
    pub fn reset(&mut self) {
        *self = TrackFilter::default();
    }

    /// Filter a block in place, sweeping the knob from `from` to `to` (percent) across it.
    /// Bypassed (bit-exact) while the knob stays at 0.
    pub fn process(&mut self, from: f64, to: f64, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if from == 0.0 && to == 0.0 {
            self.reset();
            return;
        }
        // Starting from off: begin from the state of a fully open filter.
        if self.last.is_none() {
            self.s = [[0.0; 2]; 2];
        }
        let n = l.len();
        let k = 1.0 / Q;
        // Parameters at the block ends; the warped cutoff `g` is interpolated per sample.
        let at = |knob: f64| -> (f64, f64) {
            match channel_filter(knob) {
                // Off at one end of the block: an open filter of the other end's kind.
                None => {
                    let other = if knob == from { to } else { from };
                    match channel_filter(other) {
                        Some((PassKind::LowPass, _)) => (g_of(0.45 * rate, rate), -1.0),
                        _ => (g_of(1.0, rate), 1.0),
                    }
                }
                Some((PassKind::LowPass, f)) => (g_of(f, rate), -1.0),
                Some((PassKind::HighPass, f)) => (g_of(f, rate), 1.0),
            }
        };
        let (g0, kind0) = at(from);
        let (g1, kind1) = at(to);
        // A jump from low-pass straight to high-pass (or back) switches at the block start.
        let kind = if kind0 == kind1 { kind0 } else { kind1 };
        for (ch, buf) in [l, r].into_iter().enumerate() {
            let [s1, s2] = &mut self.s[ch];
            for (i, x) in buf.iter_mut().enumerate() {
                let f = i as f64 / n.max(1) as f64;
                let g = g0 + (g1 - g0) * f;
                let a1 = 1.0 / (1.0 + g * (g + k));
                let v0 = *x as f64;
                let v1 = a1 * (*s1 + g * (v0 - *s2));
                let v2 = *s2 + g * v1;
                *s1 = 2.0 * v1 - *s1;
                *s2 = 2.0 * v2 - *s2;
                let lp = v2;
                let hp = v0 - k * v1 - v2;
                *x = (if kind < 0.0 { lp } else { hp }) as f32;
            }
        }
        self.last = (to != 0.0).then_some(to);
    }
}

fn g_of(freq: f64, rate: f64) -> f64 {
    (std::f64::consts::PI * freq.min(0.45 * rate) / rate).tan()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steady-state gain (dB) of a sine at `freq` with the knob at `knob`.
    fn gain_at(knob: f64, freq: f64) -> f64 {
        let rate = 48000.0;
        let n = 48000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32)
            .collect();
        let mut r = l.clone();
        let mut f = TrackFilter::default();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f.process(knob, knob, rate, a, b);
        }
        let tail = &l[n / 2..];
        let ms = tail.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.len() as f64;
        10.0 * (ms * 2.0).log10()
    }

    #[test]
    fn centre_is_bit_exact() {
        let mut f = TrackFilter::default();
        let mut l = vec![0.3f32; 64];
        let mut r = l.clone();
        f.process(0.0, 0.0, 48000.0, &mut l, &mut r);
        assert!(l.iter().all(|&v| v == 0.3));
    }

    #[test]
    fn low_and_high_pass_at_12_db_per_octave() {
        let (_, fc) = channel_filter(-50.0).unwrap();
        assert!(gain_at(-50.0, fc / 8.0).abs() < 0.5);
        // Two octaves above the cutoff: about −24 dB.
        let g = gain_at(-50.0, fc * 4.0);
        assert!((-26.0..-21.0).contains(&g), "lp {g}");
        let (_, fc) = channel_filter(50.0).unwrap();
        assert!(gain_at(50.0, fc * 8.0).abs() < 0.5);
        let g = gain_at(50.0, fc / 4.0);
        assert!((-26.0..-21.0).contains(&g), "hp {g}");
        // Small resonant bump at the cutoff.
        let g = gain_at(50.0, fc);
        assert!((0.5..3.0).contains(&g), "peak {g}");
    }
}
