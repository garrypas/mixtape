//! Per-track EQ: RBJ cookbook biquads, one per band (see the `dj-mixer-eq` skill).

use dj_core::mixer::{BandFilter, FilterShape};
use dj_core::{EqBand, EqMode};

#[derive(Clone, Copy, Default)]
struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

fn coeffs(f: BandFilter, gain_db: f64, rate: f64) -> Coeffs {
    let a = 10f64.powf(gain_db / 40.0);
    let freq = f.freq.min(rate * 0.45);
    let w0 = 2.0 * std::f64::consts::PI * freq / rate;
    let (cos, sin) = (w0.cos(), w0.sin());
    let alpha = sin / (2.0 * f.q);
    let sa = 2.0 * a.sqrt() * alpha;
    let (b0, b1, b2, a0, a1, a2) = match f.shape {
        FilterShape::Peak => (
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        ),
        FilterShape::LowShelf => (
            a * ((a + 1.0) - (a - 1.0) * cos + sa),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - sa),
            (a + 1.0) + (a - 1.0) * cos + sa,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - sa,
        ),
        FilterShape::HighShelf => (
            a * ((a + 1.0) + (a - 1.0) * cos + sa),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - sa),
            (a + 1.0) - (a - 1.0) * cos + sa,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - sa,
        ),
    };
    Coeffs {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    c: Coeffs,
    /// Transposed direct form II state, per channel.
    z: [[f64; 2]; 2],
    /// The (mode, gain) the coefficients were made for. `None` = bypassed.
    made_for: Option<(EqMode, f64)>,
}

impl Band {
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let (c, z) = (&self.c, &mut self.z[ch]);
        let x = x as f64;
        let y = c.b0 * x + z[0];
        z[0] = c.b1 * x - c.a1 * y + z[1];
        z[1] = c.b2 * x - c.a2 * y;
        y as f32
    }
}

#[derive(Clone, Default)]
pub(crate) struct TrackEq {
    bands: [Band; 4],
}

impl TrackEq {
    pub fn reset(&mut self) {
        *self = TrackEq::default();
    }

    /// Filter a block in place. `gains` are in dB, indexed by [`EqBand::index`].
    /// A band at exactly 0 dB is bypassed (after one block at 0 dB, so the filter settles).
    pub fn process(
        &mut self,
        mode: EqMode,
        gains: [f64; 4],
        rate: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for b in EqBand::ALL {
            let band = &mut self.bands[b.index()];
            let gain = gains[b.index()];
            let Some(filter) = mode.band_filter(b) else {
                *band = Band::default();
                continue;
            };
            if gain == 0.0 && band.made_for.is_none_or(|(m, g)| m == mode && g == 0.0) {
                *band = Band::default();
                continue;
            }
            if band.made_for != Some((mode, gain)) {
                band.c = coeffs(filter, gain, rate);
                band.made_for = Some((mode, gain));
            }
            for x in l.iter_mut() {
                *x = band.run(0, *x);
            }
            for x in r.iter_mut() {
                *x = band.run(1, *x);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steady-state gain (dB) of a sine at `freq` through the EQ.
    fn gain_at(mode: EqMode, gains: [f64; 4], freq: f64) -> f64 {
        let rate = 48000.0;
        let mut eq = TrackEq::default();
        let n = 48000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32)
            .collect();
        let mut r = l.clone();
        eq.process(mode, gains, rate, &mut l, &mut r);
        let tail = &l[n / 2..];
        let ms = tail.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.len() as f64;
        10.0 * (ms * 2.0).log10()
    }

    #[test]
    fn bands_cut_where_expected() {
        let low_cut = [-24.0, 0.0, 0.0, 0.0];
        assert!(gain_at(EqMode::FourBand, low_cut, 50.0) < -20.0);
        assert!(gain_at(EqMode::FourBand, low_cut, 8000.0).abs() < 0.5);
        let hi_boost = [0.0, 0.0, 0.0, 6.0];
        assert!((gain_at(EqMode::ThreeBand, hi_boost, 16000.0) - 6.0).abs() < 1.0);
        assert!(gain_at(EqMode::ThreeBand, hi_boost, 100.0).abs() < 0.5);
        let mid = [0.0, 0.0, -12.0, 0.0];
        assert!((gain_at(EqMode::ThreeBand, mid, 1000.0) + 12.0).abs() < 0.5);
    }

    #[test]
    fn flat_is_transparent() {
        let mut eq = TrackEq::default();
        let mut l = vec![0.3f32; 64];
        let mut r = l.clone();
        eq.process(EqMode::FourBand, [0.0; 4], 48000.0, &mut l, &mut r);
        assert!(l.iter().all(|&v| v == 0.3));
    }
}
