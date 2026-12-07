//! Mixer settings and gain maths.

use std::f64::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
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

    pub fn label(self) -> &'static str {
        match self {
            EqMode::FourBand => "4-band (Allen & Heath)",
            EqMode::ThreeBand => "3-band (DJM-750MK2)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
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
