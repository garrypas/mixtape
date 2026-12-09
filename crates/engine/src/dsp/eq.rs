//! Per-track EQ: RBJ cookbook biquads (see the `dj-mixer-eq` skill). Steeper shelves are a
//! cascade of first- and second-order shelves at the same frequency, sharing the gain.

use dj_core::EqBand;
use dj_core::mixer::{BandFilter, FilterShape};

#[derive(Clone, Copy, Default, PartialEq)]
struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// Second-order section (RBJ cookbook).
fn biquad(shape: FilterShape, freq: f64, q: f64, gain_db: f64, rate: f64) -> Coeffs {
    let a = 10f64.powf(gain_db / 40.0);
    let w0 = 2.0 * std::f64::consts::PI * freq / rate;
    let (cos, sin) = (w0.cos(), w0.sin());
    let alpha = sin / (2.0 * q);
    let sa = 2.0 * a.sqrt() * alpha;
    let (b0, b1, b2, a0, a1, a2) = match shape {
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

/// First-order (6 dB/octave) shelf, bilinear-transformed, with its half-gain point at `freq`.
fn first_order_shelf(shape: FilterShape, freq: f64, gain_db: f64, rate: f64) -> Coeffs {
    let g = 10f64.powf(gain_db / 40.0); // square root of the linear gain
    let k = (std::f64::consts::PI * freq / rate).tan();
    // Analogue prototypes (s normalised to the turnover):
    //   low shelf  (s + g) / (s + 1/g)      high shelf  (g s + 1) / (s/g + 1)
    let (b0, b1, a0, a1) = match shape {
        FilterShape::HighShelf => (g + k, k - g, 1.0 / g + k, k - 1.0 / g),
        _ => (1.0 + k * g, k * g - 1.0, 1.0 + k / g, k / g - 1.0),
    };
    Coeffs {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: 0.0,
        a1: a1 / a0,
        a2: 0.0,
    }
}

/// The sections for `f` at `gain_db`: one for peaks and 6/12 dB shelves, two for 18/24 dB.
/// Higher-order shelves are Butterworth shelves (Holters & Zölzer): sections with the
/// Butterworth pole Qs, each taking its share of the gain by order.
fn sections(f: BandFilter, gain_db: f64, rate: f64) -> ([Coeffs; 2], usize) {
    let freq = f.freq.min(rate * 0.45);
    let second = |q, g| biquad(f.shape, freq, q, g, rate);
    let first = |g| first_order_shelf(f.shape, freq, g, rate);
    let none = Coeffs::default();
    match (f.shape, f.order) {
        (FilterShape::Peak, _) => ([second(f.q, gain_db), none], 1),
        (_, 0 | 1) => ([first(gain_db), none], 1),
        (_, 2) => ([second(std::f64::consts::FRAC_1_SQRT_2, gain_db), none], 1),
        (_, 3) => ([first(gain_db / 3.0), second(1.0, gain_db * 2.0 / 3.0)], 2),
        _ => (
            [
                second(
                    1.0 / (2.0 * (std::f64::consts::PI / 8.0).sin()),
                    gain_db / 2.0,
                ),
                second(
                    1.0 / (2.0 * (3.0 * std::f64::consts::PI / 8.0).sin()),
                    gain_db / 2.0,
                ),
            ],
            2,
        ),
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    c: [Coeffs; 2],
    n: usize,
    /// Transposed direct form II state, per section and channel.
    z: [[[f64; 2]; 2]; 2],
    /// The (filter, gain) the coefficients were made for. `None` = bypassed.
    made_for: Option<(BandFilter, f64)>,
}

impl Band {
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let mut y = x as f64;
        for s in 0..self.n {
            let (c, z) = (&self.c[s], &mut self.z[s][ch]);
            let x = y;
            y = c.b0 * x + z[0];
            z[0] = c.b1 * x - c.a1 * y + z[1];
            z[1] = c.b2 * x - c.a2 * y;
        }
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

    /// Filter a block in place. `filters` and `gains` (dB) are indexed by [`EqBand::index`];
    /// a `None` filter is a band the EQ mode doesn't use. A band at exactly 0 dB is bypassed
    /// (after one block at 0 dB, so the filter settles).
    pub fn process(
        &mut self,
        filters: [Option<BandFilter>; 4],
        gains: [f64; 4],
        rate: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for b in EqBand::ALL {
            let band = &mut self.bands[b.index()];
            let gain = gains[b.index()];
            let Some(filter) = filters[b.index()] else {
                *band = Band::default();
                continue;
            };
            if gain == 0.0 && band.made_for.is_none_or(|(f, g)| f == filter && g == 0.0) {
                *band = Band::default();
                continue;
            }
            if band.made_for != Some((filter, gain)) {
                let (c, n) = sections(filter, gain, rate);
                if n != band.n {
                    band.z = Default::default(); // a different filter structure
                }
                (band.c, band.n) = (c, n);
                band.made_for = Some((filter, gain));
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

    use dj_core::{EqMode, EqSettings, ShelfSlope};

    fn filters(eq: &EqSettings, mode: EqMode) -> [Option<BandFilter>; 4] {
        EqBand::ALL.map(|b| eq.filter(mode, b))
    }

    /// Steady-state gain (dB) of a sine at `freq` through the EQ.
    fn gain_at(mode: EqMode, gains: [f64; 4], freq: f64) -> f64 {
        gain_with(&EqSettings::default(), mode, gains, freq)
    }

    fn gain_with(eq: &EqSettings, mode: EqMode, gains: [f64; 4], freq: f64) -> f64 {
        let rate = 48000.0;
        let settings = eq;
        let mut eq = TrackEq::default();
        let n = 48000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32)
            .collect();
        let mut r = l.clone();
        eq.process(filters(settings, mode), gains, rate, &mut l, &mut r);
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
        let f = filters(&EqSettings::default(), EqMode::FourBand);
        eq.process(f, [0.0; 4], 48000.0, &mut l, &mut r);
        assert!(l.iter().all(|&v| v == 0.3));
    }

    #[test]
    fn shelf_slopes() {
        // Every slope reaches the full cut far from the turnover, is half way at it, and the
        // steeper the slope, the less it cuts an octave above it.
        let mut eq = EqSettings::default();
        let gains = [-24.0, 0.0, 0.0, 0.0];
        let mut above = Vec::new();
        for slope in ShelfSlope::ALL {
            eq.four_band[0].slope = slope;
            eq.four_band[0].freq = 400.0;
            let far = gain_with(&eq, EqMode::FourBand, gains, 20.0);
            let mid = gain_with(&eq, EqMode::FourBand, gains, 400.0);
            let oct = gain_with(&eq, EqMode::FourBand, gains, 800.0);
            eprintln!("{slope:?}: 20 Hz {far:.1}, 400 Hz {mid:.1}, 800 Hz {oct:.1} dB");
            assert!(far < -21.0, "{slope:?} far {far}");
            assert!((mid + 12.0).abs() < 1.5, "{slope:?} turnover {mid}");
            above.push(oct);
        }
        assert!(above.windows(2).all(|w| w[1] > w[0]), "{above:?}");
        // High shelf, 6 dB/oct: full boost far above.
        eq.four_band[3].slope = ShelfSlope::Db6;
        let hi = gain_with(&eq, EqMode::FourBand, [0.0, 0.0, 0.0, 6.0], 20000.0);
        assert!((hi - 6.0).abs() < 1.0, "{hi}");
    }
}
