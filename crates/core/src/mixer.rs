//! Mixer settings and gain maths.

use std::f64::consts::FRAC_PI_2;

use serde::{Deserialize, Serialize};

use crate::automation::LaneRange;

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

    pub fn label(self) -> &'static str {
        match self {
            EqMode::FourBand => "4 Channels",
            EqMode::ThreeBand => "3 Channels",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterShape {
    LowShelf,
    Peak,
    HighShelf,
}

impl EqBand {
    /// The filter shape this band always uses: shelves at the ends, peaks in between.
    pub fn shape(self) -> FilterShape {
        match self {
            EqBand::Low => FilterShape::LowShelf,
            EqBand::LowMid | EqBand::Mid => FilterShape::Peak,
            EqBand::High => FilterShape::HighShelf,
        }
    }
}

/// The filter an EQ band uses. Shelves are `order` 1–4 (6–24 dB/octave), built from
/// first- and second-order sections; peaks are second order with bandwidth `q`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandFilter {
    pub shape: FilterShape,
    pub freq: f64,
    pub q: f64,
    pub order: u8,
}

/// How steeply a shelf band changes from its boost/cut level to flat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShelfSlope {
    Db6,
    #[default]
    Db12,
    Db18,
    Db24,
}

impl ShelfSlope {
    pub const ALL: [ShelfSlope; 4] = [
        ShelfSlope::Db6,
        ShelfSlope::Db12,
        ShelfSlope::Db18,
        ShelfSlope::Db24,
    ];

    pub fn order(self) -> u8 {
        self as u8 + 1
    }

    pub fn label(self) -> &'static str {
        match self {
            ShelfSlope::Db6 => "6 dB/oct",
            ShelfSlope::Db12 => "12 dB/oct",
            ShelfSlope::Db18 => "18 dB/oct",
            ShelfSlope::Db24 => "24 dB/oct",
        }
    }
}

/// Limits for the EQ settings the user can choose.
pub const EQ_FREQ_RANGE: (f64, f64) = (20.0, 20000.0);
pub const EQ_Q_RANGE: (f64, f64) = (0.3, 4.0);
/// The deepest cut a band can be set to allow (dB). Close to a full kill.
pub const EQ_MAX_CUT_DB: f64 = -60.0;
/// The biggest boost a band can be set to allow (dB).
pub const EQ_MAX_BOOST_DB: f64 = 24.0;

/// One EQ band's settings. `slope` applies to shelves, `q` to peaks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandSettings {
    /// Shelf turnover (half-gain point) or peak centre, in Hz.
    pub freq: f64,
    pub slope: ShelfSlope,
    pub q: f64,
    /// Deepest cut, in dB (≤ 0).
    pub min_db: f64,
    /// Biggest boost, in dB (≥ 0).
    pub max_db: f64,
}

impl BandSettings {
    const fn new(freq: f64, q: f64) -> Self {
        BandSettings {
            freq,
            slope: ShelfSlope::Db12,
            q,
            min_db: -24.0,
            max_db: 24.0,
        }
    }

    /// The automation range this band allows.
    pub fn range(&self) -> LaneRange {
        LaneRange {
            min: self.min_db,
            max: self.max_db,
            ..LaneRange::EQ
        }
    }

    /// Clamped to the limits above (e.g. after loading a hand-edited settings file).
    pub fn normalised(self) -> Self {
        let ok = |v: f64, lo: f64, hi: f64, d: f64| if v.is_finite() { v.clamp(lo, hi) } else { d };
        BandSettings {
            freq: ok(self.freq, EQ_FREQ_RANGE.0, EQ_FREQ_RANGE.1, 1000.0),
            slope: self.slope,
            q: ok(self.q, EQ_Q_RANGE.0, EQ_Q_RANGE.1, 0.7),
            min_db: ok(self.min_db, EQ_MAX_CUT_DB, 0.0, -24.0),
            max_db: ok(self.max_db, 0.0, EQ_MAX_BOOST_DB, 24.0),
        }
    }
}

/// Application-wide EQ tuning: frequency, slope and gain limits per band, for each EQ mode.
/// Indexed by [`EqBand::index`]; the 3-band mode's low-mid entry is unused.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub four_band: [BandSettings; 4],
    pub three_band: [BandSettings; 4],
}

impl Default for EqSettings {
    fn default() -> Self {
        EqSettings {
            four_band: EqSettings::defaults(EqMode::FourBand),
            three_band: EqSettings::defaults(EqMode::ThreeBand),
        }
    }
}

impl EqSettings {
    /// Factory settings. Frequencies come from the `dj-mixer-eq` skill.
    pub fn defaults(mode: EqMode) -> [BandSettings; 4] {
        match mode {
            // Allen & Heath Xone:92 MK2, music channels.
            EqMode::FourBand => [
                BandSettings::new(220.0, 0.707),
                BandSettings::new(320.0, 0.9),
                BandSettings::new(1800.0, 0.9),
                BandSettings::new(2400.0, 0.707),
            ],
            // Pioneer DJM-750MK2. Shelf turnovers are estimates (see the skill).
            EqMode::ThreeBand => [
                BandSettings::new(150.0, 0.707),
                BandSettings::new(320.0, 0.9), // unused
                BandSettings::new(1000.0, 0.7),
                BandSettings::new(8000.0, 0.707),
            ],
        }
    }

    pub fn mode(&self, mode: EqMode) -> &[BandSettings; 4] {
        match mode {
            EqMode::FourBand => &self.four_band,
            EqMode::ThreeBand => &self.three_band,
        }
    }

    pub fn mode_mut(&mut self, mode: EqMode) -> &mut [BandSettings; 4] {
        match mode {
            EqMode::FourBand => &mut self.four_band,
            EqMode::ThreeBand => &mut self.three_band,
        }
    }

    /// Settings for `band` in `mode`, or `None` if the mode doesn't use it.
    pub fn band(&self, mode: EqMode, band: EqBand) -> Option<&BandSettings> {
        mode.bands()
            .contains(&band)
            .then(|| &self.mode(mode)[band.index()])
    }

    /// Filter for `band` in `mode`, or `None` if the mode doesn't use it.
    pub fn filter(&self, mode: EqMode, band: EqBand) -> Option<BandFilter> {
        let b = self.band(mode, band)?;
        let shape = band.shape();
        Some(match shape {
            FilterShape::Peak => BandFilter {
                shape,
                freq: b.freq,
                q: b.q,
                order: 2,
            },
            _ => BandFilter {
                shape,
                freq: b.freq,
                q: std::f64::consts::FRAC_1_SQRT_2,
                order: b.slope.order(),
            },
        })
    }

    /// The gain range `band` allows in `mode` (the widest range if the mode doesn't use it).
    pub fn range(&self, mode: EqMode, band: EqBand) -> LaneRange {
        self.band(mode, band)
            .map_or(LaneRange::EQ, BandSettings::range)
    }

    pub fn normalised(mut self) -> Self {
        for b in self.four_band.iter_mut().chain(&mut self.three_band) {
            *b = b.normalised();
        }
        self
    }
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

/// Linear gain of a channel fader at `pos` (0..=10): 10 is unity, 0 is silent, and the
/// gain follows the square of the travel (5 is about −12 dB), like an audio-taper fader.
pub fn fader_gain(pos: f64) -> f64 {
    let f = (pos / 10.0).clamp(0.0, 1.0);
    f * f
}

/// The fader position (0..=10) that gives linear `gain`; gains above unity give 10.
pub fn fader_pos(gain: f64) -> f64 {
    10.0 * gain.clamp(0.0, 1.0).sqrt()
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
    fn fader_taper() {
        assert_eq!(fader_gain(10.0), 1.0);
        assert_eq!(fader_gain(0.0), 0.0);
        assert!((gain_to_db(fader_gain(5.0)) + 12.04).abs() < 0.01);
        assert!((fader_pos(fader_gain(3.3)) - 3.3).abs() < 1e-9);
    }

    #[test]
    fn smooth_is_constant_power() {
        let (a, b) = CrossfaderCurve::Smooth.gains(0.3);
        assert!((a * a + b * b - 1.0).abs() < 1e-9);
    }
}
