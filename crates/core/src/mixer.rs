//! Mixer settings and gain maths.

use std::f64::consts::FRAC_PI_2;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EqBand {
    Low,
    LowMid,
    Mid,
    High,
}

impl EqBand {
    pub const ALL: [EqBand; 4] = [EqBand::Low, EqBand::LowMid, EqBand::Mid, EqBand::High];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            EqBand::Low => "Low",
            EqBand::LowMid => "Low-mid",
            EqBand::Mid => "Mid",
            EqBand::High => "Treble",
        }
    }
}

/// Project-wide EQ mode. 3-band ignores the low-mid band (its automation is kept).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EqMode {
    #[default]
    FourBand,
    ThreeBand,
}

impl EqMode {
    pub fn bands(self) -> &'static [EqBand] {
        match self {
            EqMode::FourBand => &EqBand::ALL,
            EqMode::ThreeBand => &[EqBand::Low, EqBand::Mid, EqBand::High],
        }
    }

    /// Filter for `band` in this mode, or `None` if the mode doesn't use it.
    /// Frequencies come from the `dj-mixer-eq` skill.
    pub fn band_filter(self, band: EqBand) -> Option<BandFilter> {
        use FilterShape::*;
        let f = |shape, freq, q| Some(BandFilter { shape, freq, q });
        match (self, band) {
            // Allen & Heath Xone:92 MK2, music channels.
            (EqMode::FourBand, EqBand::Low) => f(LowShelf, 220.0, 0.707),
            (EqMode::FourBand, EqBand::LowMid) => f(Peak, 320.0, 0.9),
            (EqMode::FourBand, EqBand::Mid) => f(Peak, 1800.0, 0.9),
            (EqMode::FourBand, EqBand::High) => f(HighShelf, 2400.0, 0.707),
            // Pioneer DJM-750MK2. Shelf turnovers are estimates (see the skill).
            (EqMode::ThreeBand, EqBand::Low) => f(LowShelf, 150.0, 0.707),
            (EqMode::ThreeBand, EqBand::LowMid) => None,
            (EqMode::ThreeBand, EqBand::Mid) => f(Peak, 1000.0, 0.7),
            (EqMode::ThreeBand, EqBand::High) => f(HighShelf, 8000.0, 0.707),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EqMode::FourBand => "4-band (Allen & Heath)",
            EqMode::ThreeBand => "3-band (DJM-750MK2)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterShape {
    LowShelf,
    Peak,
    HighShelf,
}

/// The filter an EQ band uses. `q` is the peak's Q, or the shelf's Q (0.707 = slope 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandFilter {
    pub shape: FilterShape,
    pub freq: f64,
    pub q: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CrossfaderCurve {
    /// Constant power: gradual blend, no dip in the middle.
    #[default]
    Smooth,
    /// Straight linear blend.
    Linear,
    /// Scratch curve: the incoming side reaches full volume after a short movement.
    SharpCut,
}

impl CrossfaderCurve {
    pub const ALL: [CrossfaderCurve; 3] = [
        CrossfaderCurve::Smooth,
        CrossfaderCurve::Linear,
        CrossfaderCurve::SharpCut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CrossfaderCurve::Smooth => "Smooth (constant power)",
            CrossfaderCurve::Linear => "Linear",
            CrossfaderCurve::SharpCut => "Sharp cut (scratch)",
        }
    }

    /// Linear gains for (track 1, track 2) at crossfader position `x` in −1..=1.
    pub fn gains(self, x: f64) -> (f64, f64) {
        let p = ((x.clamp(-1.0, 1.0) + 1.0) / 2.0).clamp(0.0, 1.0);
        match self {
            CrossfaderCurve::Smooth => ((p * FRAC_PI_2).cos(), (p * FRAC_PI_2).sin()),
            CrossfaderCurve::Linear => (1.0 - p, p),
            CrossfaderCurve::SharpCut => {
                const K: f64 = 16.0;
                (((1.0 - p) * K).min(1.0), (p * K).min(1.0))
            }
        }
    }
}

/// Which way the channel filter is cutting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    LowPass,
    HighPass,
}

/// Channel filter settings, modelled on the Pioneer DJM Sound Colour FX "Filter"
/// (see the `dj-mixer-eq` skill): a resonant 2-pole (12 dB/octave) filter.
pub mod filter {
    /// Low-pass cutoff with the knob just left of centre, and fully left.
    pub const LP_OPEN: f64 = 20_000.0;
    pub const LP_CLOSED: f64 = 40.0;
    /// High-pass cutoff with the knob just right of centre, and fully right.
    pub const HP_OPEN: f64 = 20.0;
    pub const HP_CLOSED: f64 = 10_000.0;
    /// Resonance: a small peak (about +2.5 dB) at the cutoff, like Pioneer's default.
    pub const Q: f64 = 1.2;
}

/// The channel filter for a knob value in percent (−100..=100): `None` at 0 (off),
/// a low-pass below 0 and a high-pass above, with the cutoff swept exponentially.
pub fn channel_filter(knob: f64) -> Option<(PassKind, f64)> {
    let x = (knob / 100.0).clamp(-1.0, 1.0);
    if x == 0.0 {
        None
    } else if x < 0.0 {
        let f = filter::LP_OPEN * (filter::LP_CLOSED / filter::LP_OPEN).powf(-x);
        Some((PassKind::LowPass, f))
    } else {
        let f = filter::HP_OPEN * (filter::HP_CLOSED / filter::HP_OPEN).powf(x);
        Some((PassKind::HighPass, f))
    }
}

/// dB to linear gain. Values at or below `silence_db` are silent.
pub fn db_to_gain(db: f64, silence_db: f64) -> f64 {
    if db <= silence_db {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

/// Linear gain to dB (−∞ for 0).
pub fn gain_to_db(gain: f64) -> f64 {
    if gain <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * gain.log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hit_ends() {
        for c in CrossfaderCurve::ALL {
            let (a, b) = c.gains(-1.0);
            assert!((a - 1.0).abs() < 1e-9 && b.abs() < 1e-9, "{c:?}");
            let (a, b) = c.gains(1.0);
            assert!(a.abs() < 1e-9 && (b - 1.0).abs() < 1e-9, "{c:?}");
        }
    }

    #[test]
    fn smooth_is_constant_power() {
        let (a, b) = CrossfaderCurve::Smooth.gains(0.3);
        assert!((a * a + b * b - 1.0).abs() < 1e-9);
    }
}
