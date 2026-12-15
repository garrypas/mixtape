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

/// A record in good condition with some wear, per level 1..=5.
struct Wear {
    /// Surface noise RMS, dBFS.
    surface_db: f64,
    /// Average fine ticks per second (they come in clusters, so the rate wanders).
    ticks: f64,
    /// Scale of the fine ticks' loudness.
    tick_scale: f64,
    /// Dust specks: each ticks once per revolution until it's knocked off.
    specks: usize,
    /// Louder pops per second (a scratch or a bigger bit of dust).
    pops: f64,
}

const WEAR: [Wear; 5] = [
    Wear {
        surface_db: -76.0,
        ticks: 3.0,
        tick_scale: 0.5,
        specks: 1,
        pops: 0.01,
    },
    Wear {
        surface_db: -72.0,
        ticks: 6.0,
        tick_scale: 0.65,
        specks: 1,
        pops: 0.02,
    },
    Wear {
        surface_db: -68.0,
        ticks: 11.0,
        tick_scale: 0.8,
        specks: 2,
        pops: 0.04,
    },
    Wear {
        surface_db: -64.0,
        ticks: 18.0,
        tick_scale: 0.9,
        specks: 3,
        pops: 0.06,
    },
    Wear {
        surface_db: -60.0,
        ticks: 28.0,
        tick_scale: 1.0,
        specks: 4,
        pops: 0.1,
    },
];

/// One revolution at 33⅓ rpm, in seconds.
const REVOLUTION: f64 = 1.8;
/// Control-rate updates (cluster rate, rotation wobble) every this many frames.
const CONTROL: u32 = 64;

/// A dust speck: where in the revolution it sits, how loud it is, how long it lasts.
#[derive(Clone, Copy, Default)]
struct Speck {
    phase: f64,
    amp: f64,
    /// Revolutions left. 0 = empty slot (waiting for new dust).
    left: u32,
    /// Its stereo spread (fixed: it's one spot on the groove wall).
    side: f64,
}

/// A two-pole resonator per channel: the stylus and cartridge ringing briefly after a tick.
#[derive(Clone, Copy, Default)]
struct Ring {
    y1: [f64; 2],
    y2: [f64; 2],
    a1: f64,
    a2: f64,
    norm: f64,
}

impl Ring {
    fn tune(&mut self, hz: f64, tau: f64, rate: f64) {
        let w = 2.0 * std::f64::consts::PI * hz.min(0.4 * rate) / rate;
        let r = (-1.0 / (tau * rate)).exp();
        self.a1 = 2.0 * r * w.cos();
        self.a2 = -r * r;
        self.norm = w.sin();
    }

    #[inline]
    fn step(&mut self, c: usize, x: f64) -> f64 {
        let y = self.a1 * self.y1[c] + self.a2 * self.y2[c] + x * self.norm;
        self.y2[c] = self.y1[c];
        self.y1[c] = y;
        y
    }
}

/// The surface of a well-kept record that has been played a fair bit: a very quiet bed of
/// noise that swells slightly with each revolution, fine ticks that come in little clusters
/// (most of them tiny), a few dust specks that tick once per revolution until they're knocked
/// off, and the rare louder pop. Ticks ring briefly like a stylus would, with a different mix
/// in each channel (dust sits on one groove wall or the other).
#[derive(Clone)]
pub(crate) struct Crackle {
    rng: Rng,
    /// Frames since the start, for the rotation.
    frame: u64,
    control: u32,
    /// Cluster rate multiplier: current and the value it's moving to.
    cluster: f64,
    cluster_to: f64,
    specks: [Speck; 4],
    ring: Ring,
    /// Surface noise filter states per channel: high-pass (as a low-pass subtracted), low-pass.
    s_hp: [f64; 2],
    s_lp: [f64; 2],
    /// Cartridge roll-off and tick high-pass states per channel.
    out_lp: [f64; 2],
    t_hp: [f64; 2],
}

impl Crackle {
    pub fn new(seed: u64) -> Self {
        let mut c = Crackle {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            frame: 0,
            control: 0,
            cluster: 1.0,
            cluster_to: 1.0,
            specks: [Speck::default(); 4],
            ring: Ring::default(),
            s_hp: [0.0; 2],
            s_lp: [0.0; 2],
            out_lp: [0.0; 2],
            t_hp: [0.0; 2],
        };
        for i in 0..c.specks.len() {
            c.specks[i] = c.new_speck();
        }
        c
    }

    fn new_speck(&mut self) -> Speck {
        Speck {
            phase: self.rng.unit(),
            amp: 0.006 + 0.014 * self.rng.unit(),
            left: 6 + (self.rng.unit() * 30.0) as u32,
            side: self.rng.next() * 0.8,
        }
    }

    /// Fine tick size: mostly tiny, now and then bigger (a power law, capped).
    fn tick_amp(&mut self) -> f64 {
        let u = self.rng.unit().max(1e-4);
        (0.0012 * u.powf(-0.6)).min(0.03)
    }

    /// Start a tick: `amp` peak, ringing at `hz` for `tau` seconds, `side` = −1..1 stereo spread.
    fn tick(&mut self, amp: f64, hz: f64, tau: f64, side: f64, rate: f64) -> [f64; 2] {
        self.ring.tune(hz, tau, rate);
        let s = if self.rng.next() < 0.0 { -amp } else { amp };
        [s * (1.0 + side), s * (1.0 - side)]
    }

    /// Add crackle at `level` (0 = off) to a block in place.
    pub fn process(&mut self, level: u8, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if level == 0 {
            return;
        }
        let w = &WEAR[(level.min(5) - 1) as usize];
        // Surface noise: band-limited to about 400 Hz – 5 kHz. White noise in −1..1 has RMS
        // 1/√3, and the band keeps roughly 2·(5000 − 400)/rate of its power.
        let (a_shp, a_slp) = (one_pole(400.0, rate), one_pole(5_000.0, rate));
        let band = (2.0 * 4_600.0 / rate).min(1.0);
        let surface = db(w.surface_db) * 3f64.sqrt() / band.sqrt();
        let a_out = one_pole(14_000.0_f64.min(0.45 * rate), rate);
        let a_thp = one_pole(250.0, rate);
        let rev_frames = REVOLUTION * rate;
        let mut swell = 1.0;
        for (lv, rv) in l.iter_mut().zip(r.iter_mut()) {
            if self.control == 0 {
                self.control = CONTROL;
                // Clusters: the tick rate drifts between about a quarter and three times
                // the average, picking a new target every quarter second or so.
                if self.rng.unit() < CONTROL as f64 / (0.25 * rate) {
                    self.cluster_to = (1.3 * self.rng.next()).exp();
                }
                self.cluster += 0.05 * (self.cluster_to - self.cluster);
                let turn = (self.frame as f64 / rev_frames).fract();
                swell = 1.0 + 0.18 * (2.0 * std::f64::consts::PI * turn).sin();
            }
            self.control -= 1;

            let mut x = [0.0f64; 2];
            // Fine ticks.
            if self.rng.unit() < w.ticks * self.cluster / rate / 1.4 {
                let amp = self.tick_amp() * w.tick_scale;
                let hz = 3_000.0 + 6_000.0 * self.rng.unit();
                let tau = 0.00004 + 0.0001 * self.rng.unit();
                let side = self.rng.next() * 0.7;
                x = self.tick(amp, hz, tau, side, rate);
            }
            // Dust specks, once per revolution.
            let turn0 = (self.frame as f64 / rev_frames).fract();
            let turn1 = ((self.frame + 1) as f64 / rev_frames).fract();
            for i in 0..self.specks.len() {
                let sp = self.specks[i];
                let crossed = if turn1 >= turn0 {
                    turn0 <= sp.phase && sp.phase < turn1
                } else {
                    sp.phase >= turn0 || sp.phase < turn1
                };
                if !crossed {
                    continue;
                }
                if i < w.specks && sp.left > 0 {
                    // Not quite the same every time; sometimes the stylus misses it.
                    if self.rng.unit() > 0.12 {
                        let amp = sp.amp * (0.7 + 0.6 * self.rng.unit()) * w.tick_scale;
                        let hz = 2_500.0 + 2_000.0 * self.rng.unit();
                        x = self.tick(amp, hz, 0.00012, sp.side, rate);
                    }
                    self.specks[i].left -= 1;
                } else if self.rng.unit() < 0.08 {
                    // New dust lands (somewhere else in the revolution).
                    self.specks[i] = self.new_speck();
                }
            }
            // The rare louder pop: lower and longer.
            if self.rng.unit() < w.pops / rate {
                let amp = (0.02 + 0.04 * self.rng.unit()) * w.tick_scale;
                let side = self.rng.next() * 0.5;
                let hz = 1_200.0 + 1_300.0 * self.rng.unit();
                x = self.tick(amp, hz, 0.0004, side, rate);
            }

            let mut out = [0.0; 2];
            for (c, o) in out.iter_mut().enumerate() {
                // Partly shared between the channels, as from the same groove.
                let n =
                    0.6 * self.rng.next() + 0.4 * if c == 0 { 1.0 } else { -1.0 } * self.rng.next();
                self.s_lp[c] += a_slp * (n * surface * swell - self.s_lp[c]);
                self.s_hp[c] += a_shp * (self.s_lp[c] - self.s_hp[c]);
                let bed = self.s_lp[c] - self.s_hp[c];
                // The tick's edge plus its ringing, high-passed (no thump).
                let t = 0.5 * x[c] + self.ring.step(c, x[c]);
                self.t_hp[c] += a_thp * (t - self.t_hp[c]);
                let y = bed + (t - self.t_hp[c]);
                self.out_lp[c] += a_out * (y - self.out_lp[c]);
                *o = self.out_lp[c];
            }
            self.frame += 1;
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
