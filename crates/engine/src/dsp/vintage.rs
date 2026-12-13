//! Lo-fi textures: vinyl crackle (per clip) and tape hiss (whole mix). Both are added on top
//! of the signal at levels 1–5; level 0 is off and leaves the signal untouched.
//!
//! The noise is pseudo-random from a fixed seed, so it's the same every time from a reset.

/// Uniform white noise in −1..1 (xorshift64*).
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    #[inline]
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    /// Uniform in 0..1.
    #[inline]
    fn unit(&mut self) -> f64 {
        (self.next() + 1.0) * 0.5
    }
}

/// One-pole filter coefficient for a cutoff of `hz`.
fn one_pole(hz: f64, rate: f64) -> f64 {
    1.0 - (-2.0 * std::f64::consts::PI * hz / rate).exp()
}

fn db(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}

// ------------------------------------------------------------------ Vinyl crackle

/// Per level 1..=5: (surface noise RMS dBFS, clicks per second, pops per second).
const CRACKLE: [(f64, f64, f64); 5] = [
    (-66.0, 2.0, 0.1),
    (-60.0, 5.0, 0.25),
    (-55.0, 10.0, 0.5),
    (-50.0, 18.0, 0.9),
    (-45.0, 30.0, 1.5),
];

/// A record's surface: a bed of soft, dull noise, short crisp clicks and the odd louder pop.
#[derive(Clone)]
pub(crate) struct Crackle {
    rng: Rng,
    /// Surface noise low-pass state, per channel.
    lp: [f64; 2],
    /// Current click: envelope, decay per sample, stereo balance.
    env: f64,
    decay: f64,
    pan: f64,
    /// High-pass state of the click (one-pole low-pass subtracted), per channel.
    hp: [f64; 2],
}

impl Crackle {
    pub fn new(seed: u64) -> Self {
        Crackle {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            lp: [0.0; 2],
            env: 0.0,
            decay: 0.0,
            pan: 0.0,
            hp: [0.0; 2],
        }
    }

    /// Add crackle at `level` (0 = off) to a block in place.
    pub fn process(&mut self, level: u8, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if level == 0 {
            return;
        }
        let (noise_db, clicks, pops) = CRACKLE[(level.min(5) - 1) as usize];
        // Low-passed white noise at 2 kHz keeps about a fifth of its power at 44.1/48 kHz;
        // white noise in −1..1 has RMS 1/√3.
        let a_lp = one_pole(2_000.0, rate);
        let noise_gain = db(noise_db) * 3f64.sqrt() * (2.0 / a_lp).sqrt();
        let a_hp = one_pole(700.0, rate);
        let (p_click, p_pop) = (clicks / rate, pops / rate);
        for (lv, rv) in l.iter_mut().zip(r.iter_mut()) {
            // New click or pop?
            let u = self.rng.unit();
            if u < p_pop {
                self.env = 0.25 + 0.35 * self.rng.unit();
                self.decay = (-1.0 / (0.0015 * rate)).exp();
                self.pan = self.rng.next() * 0.3;
            } else if u < p_pop + p_click {
                let a = self.rng.unit();
                self.env = 0.02 + 0.12 * a * a;
                self.decay = (-1.0 / (0.0002 * rate)).exp();
                self.pan = self.rng.next() * 0.6;
            }
            let burst = if self.env > 1e-5 {
                let b = self.env * self.rng.next();
                self.env *= self.decay;
                b
            } else {
                0.0
            };
            let mut out = [0.0; 2];
            for (c, o) in out.iter_mut().enumerate() {
                self.lp[c] += a_lp * (self.rng.next() * noise_gain - self.lp[c]);
                let side = if c == 0 {
                    1.0 - self.pan
                } else {
                    1.0 + self.pan
                };
                let x = burst * side;
                self.hp[c] += a_hp * (x - self.hp[c]);
                *o = self.lp[c] + (x - self.hp[c]);
            }
            *lv += out[0] as f32;
            *rv += out[1] as f32;
        }
    }
}

// ------------------------------------------------------------------ Tape hiss

/// Hiss RMS (dBFS) per level 1..=5.
const HISS_DB: [f64; 5] = [-64.0, -58.0, -53.0, -48.0, -43.0];

/// Tape hiss: white noise tilted towards the top end, rolled off above about 14 kHz.
#[derive(Clone)]
pub(crate) struct TapeHiss {
    rng: Rng,
    /// Per channel: low-pass state for the tilt, low-pass state for the top roll-off.
    tilt: [f64; 2],
    top: [f64; 2],
}

impl Default for TapeHiss {
    fn default() -> Self {
        TapeHiss {
            rng: Rng(0xD1B5_4A32_D192_ED03),
            tilt: [0.0; 2],
            top: [0.0; 2],
        }
    }
}

impl TapeHiss {
    pub fn reset(&mut self) {
        *self = TapeHiss::default();
    }

    /// Add hiss at `level` (0 = off) to a block in place.
    pub fn process(&mut self, level: u8, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if level == 0 {
            return;
        }
        let a_tilt = one_pole(1_500.0, rate);
        let a_top = one_pole(14_000.0_f64.min(0.45 * rate), rate);
        // Roughly unity RMS after shaping (calibrated by the test below), then the level.
        let gain = db(HISS_DB[(level.min(5) - 1) as usize]) * 2.6;
        for (lv, rv) in l.iter_mut().zip(r.iter_mut()) {
            let mut out = [0.0; 2];
            for (c, o) in out.iter_mut().enumerate() {
                let w = self.rng.next();
                self.tilt[c] += a_tilt * (w - self.tilt[c]);
                // Mostly the part above 1.5 kHz, with a little of the low end left in.
                let shaped = (w - self.tilt[c]) + 0.3 * self.tilt[c];
                self.top[c] += a_top * (shaped - self.top[c]);
                *o = self.top[c] * gain;
            }
            *lv += out[0] as f32;
            *rv += out[1] as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms_db(x: &[f32]) -> f64 {
        let p = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64;
        10.0 * p.log10()
    }

    #[test]
    fn level_zero_leaves_the_signal_alone() {
        let mut l = vec![0.25f32; 512];
        let mut r = vec![-0.5f32; 512];
        Crackle::new(1).process(0, 48_000.0, &mut l, &mut r);
        TapeHiss::default().process(0, 48_000.0, &mut l, &mut r);
        assert!(l.iter().all(|&v| v == 0.25) && r.iter().all(|&v| v == -0.5));
    }

    #[test]
    fn hiss_is_near_its_level_and_rises_with_it() {
        let mut last = f64::NEG_INFINITY;
        for level in 1..=5u8 {
            let mut h = TapeHiss::default();
            let (mut l, mut r) = (vec![0.0f32; 96_000], vec![0.0f32; 96_000]);
            h.process(level, 48_000.0, &mut l, &mut r);
            let got = rms_db(&l);
            let want = HISS_DB[level as usize - 1];
            assert!(
                (got - want).abs() < 3.0,
                "level {level}: {got:.1} dB, want {want}"
            );
            assert!(got > last);
            last = got;
        }
    }

    #[test]
    fn crackle_rises_with_level_and_stays_quiet() {
        let mut last = f64::NEG_INFINITY;
        for level in 1..=5u8 {
            let mut c = Crackle::new(7);
            let (mut l, mut r) = (vec![0.0f32; 96_000], vec![0.0f32; 96_000]);
            c.process(level, 48_000.0, &mut l, &mut r);
            let got = rms_db(&l);
            let peak = l.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(got > last, "level {level}: {got:.1} dB");
            assert!(
                got < -30.0 && peak < 1.0,
                "level {level}: {got:.1} dB, peak {peak}"
            );
            last = got;
        }
    }
}
