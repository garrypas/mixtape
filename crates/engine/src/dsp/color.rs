//! The Color knob's effects (Pioneer DJM SOUND COLOR FX): Dub Echo, Sweep and Noise here,
//! Filter in [`super::filter`]. Each is bypassed (bit-exact) while the knob is at the centre,
//! except that Dub Echo lets its repeats die away first.

use dj_core::mixer::{PassKind, color, db_to_gain, noise_filter, sweep_band};

use super::filter::TrackFilter;
use dj_core::ColorFx;

/// One channel's Color effect.
#[derive(Clone, Default)]
pub(crate) struct TrackColor {
    filter: TrackFilter,
    echo: DubEcho,
    sweep: Sweep,
    noise: Noise,
}

impl TrackColor {
    pub fn reset(&mut self) {
        self.filter.reset();
        self.echo.reset();
        self.sweep.reset();
        self.noise.reset();
    }

    /// Process a block in place with the knob moving from `from` to `to` (percent).
    /// `bpm` is the tempo of the clip playing on the channel, if known (Dub Echo's timing).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        fx: ColorFx,
        from: f64,
        to: f64,
        bpm: Option<f64>,
        rate: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        // Only the selected effect runs; the others start afresh when chosen.
        if fx != ColorFx::Filter {
            self.filter.reset();
        }
        if fx != ColorFx::DubEcho {
            self.echo.reset();
        }
        if fx != ColorFx::Sweep {
            self.sweep.reset();
        }
        if fx != ColorFx::Noise {
            self.noise.reset();
        }
        match fx {
            ColorFx::Filter => self.filter.process(from, to, rate, l, r),
            ColorFx::DubEcho => self.echo.process(from, to, bpm, rate, l, r),
            ColorFx::Sweep => self.sweep.process(from, to, rate, l, r),
            ColorFx::Noise => self.noise.process(from, to, rate, l, r),
        }
    }
}

// ------------------------------------------------------------------ building blocks

/// Simper's TPT state-variable filter: stable while its cutoff moves.
#[derive(Clone, Copy, Default)]
struct Svf {
    s1: f64,
    s2: f64,
}

impl Svf {
    /// One sample: (low-pass, band-pass with unity peak, high-pass).
    /// `g` = tan(π·f/rate), `k` = 1/Q.
    #[inline]
    fn tick(&mut self, x: f64, g: f64, k: f64) -> (f64, f64, f64) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v1 = a1 * (self.s1 + g * (x - self.s2));
        let v2 = self.s2 + g * v1;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        (v2, k * v1, x - k * v1 - v2)
    }
}

fn g_of(freq: f64, rate: f64) -> f64 {
    (std::f64::consts::PI * freq.clamp(1.0, 0.45 * rate) / rate).tan()
}

/// Butterworth (Q = 0.707).
const K_BUTTERWORTH: f64 = std::f64::consts::SQRT_2;

/// Knob (percent) to −1..=1.
fn unit(knob: f64) -> f64 {
    (knob / 100.0).clamp(-1.0, 1.0)
}

// ------------------------------------------------------------------ Dub Echo

/// Echo of the mid range (knob left) or high range (knob right). The further the knob is
/// turned, the more of the channel is sent to the echo. The repeats are filtered again on
/// every pass, so they thin out as they fade, and they carry on dying away after the knob
/// returns to the centre.
#[derive(Clone, Default)]
struct DubEcho {
    /// Stereo delay line, allocated on first use.
    buf: [Vec<f32>; 2],
    pos: usize,
    band: [Svf; 2],
    /// Last side the knob was on (−1 mid, +1 high) and last known tempo.
    side: f64,
    bpm: Option<f64>,
    /// Consecutive near-silent echo samples while the knob is centred.
    quiet: usize,
    active: bool,
}

impl DubEcho {
    /// Longest delay: the echo at 30 BPM.
    const MAX_SECONDS: f64 = color::ECHO_BEATS * 2.0 + 0.1;

    fn reset(&mut self) {
        if self.active {
            for b in &mut self.buf {
                b.fill(0.0);
            }
        }
        self.pos = 0;
        self.band = Default::default();
        self.quiet = 0;
        self.active = false;
    }

    fn process(
        &mut self,
        from: f64,
        to: f64,
        bpm: Option<f64>,
        rate: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        if from == 0.0 && to == 0.0 && !self.active {
            return;
        }
        let cap = (Self::MAX_SECONDS * rate) as usize + 1;
        if self.buf[0].len() != cap {
            self.buf = [vec![0.0; cap], vec![0.0; cap]];
            self.pos = 0;
        }
        self.active = true;
        if let Some(b) = bpm.filter(|b| *b > 0.0) {
            self.bpm = Some(b);
        }
        let bpm = self.bpm.unwrap_or(color::ECHO_FALLBACK_BPM);
        let delay = ((color::ECHO_BEATS * 60.0 / bpm * rate) as usize).clamp(1, cap - 1);
        for k in [to, from] {
            if k != 0.0 {
                self.side = k.signum();
                break;
            }
        }
        let (mid, high) = (
            g_of(color::ECHO_MID_HZ, rate),
            g_of(color::ECHO_HIGH_HZ, rate),
        );
        let (a0, a1) = (unit(from).abs(), unit(to).abs());
        let n = l.len();
        let centred = from == 0.0 && to == 0.0;
        let mut loudest = 0.0f32;
        for i in 0..n {
            let send = a0 + (a1 - a0) * i as f64 / n.max(1) as f64;
            let read = (self.pos + cap - delay) % cap;
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                let x = buf[i] as f64;
                let echo = self.buf[ch][read] as f64;
                let into = x * send + echo * color::ECHO_FEEDBACK;
                let (_, bp, hp) = if self.side < 0.0 {
                    self.band[ch].tick(into, mid, 1.0 / 0.7)
                } else {
                    self.band[ch].tick(into, high, K_BUTTERWORTH)
                };
                self.buf[ch][self.pos] = (if self.side < 0.0 { bp } else { hp }) as f32;
                buf[i] = (x + echo) as f32;
                loudest = loudest.max(echo.abs() as f32);
            }
            self.pos = (self.pos + 1) % cap;
        }
        // Centred and the repeats have died away: stop, so the channel is untouched again.
        if centred && loudest < 1e-5 {
            self.quiet += n;
            if self.quiet > delay {
                self.reset();
            }
        } else {
            self.quiet = 0;
        }
    }
}

// ------------------------------------------------------------------ Sweep

/// Knob left: a gate that tightens the sound (quiet parts between hits pushed down, with a
/// reduced sense of volume). Knob right: a band-pass that narrows as the knob turns.
#[derive(Clone, Default)]
struct Sweep {
    /// Gate: fast envelope and slowly falling peak of the input level.
    env: f64,
    peak: f64,
    /// Band-pass: high-pass then low-pass, per channel.
    hp: [Svf; 2],
    lp: [Svf; 2],
    /// Band edges (`g` values) at the end of the last block, to sweep from.
    last: Option<(f64, f64)>,
}

impl Sweep {
    fn reset(&mut self) {
        *self = Sweep::default();
    }

    fn process(&mut self, from: f64, to: f64, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if from == 0.0 && to == 0.0 {
            self.reset();
            return;
        }
        let n = l.len();
        if to <= 0.0 && from <= 0.0 {
            self.hp = Default::default();
            self.lp = Default::default();
            self.last = None;
            self.gate(unit(from).abs(), unit(to).abs(), rate, l, r);
        } else {
            // Crossing straight from the gate side: the band-pass starts from the block start.
            let from = from.max(0.0);
            let edges = |knob: f64| {
                let (lo, hi) = sweep_band(unit(knob));
                (g_of(lo, rate), g_of(hi, rate))
            };
            let (lo0, hi0) = self.last.unwrap_or_else(|| edges(from));
            let (lo1, hi1) = edges(to.max(0.0));
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                for (i, x) in buf.iter_mut().enumerate() {
                    let f = i as f64 / n.max(1) as f64;
                    let (_, _, hp) =
                        self.hp[ch].tick(*x as f64, lo0 + (lo1 - lo0) * f, K_BUTTERWORTH);
                    let (lp, _, _) = self.lp[ch].tick(hp, hi0 + (hi1 - hi0) * f, K_BUTTERWORTH);
                    *x = lp as f32;
                }
            }
            self.last = Some((lo1, hi1));
            self.env = 0.0;
            self.peak = 0.0;
        }
    }

    /// Downward expander against the recent peak: the further below it the sound is, the
    /// more it's pushed down. `a0`/`a1`: amount (0..=1) at the block ends.
    fn gate(&mut self, a0: f64, a1: f64, rate: f64, l: &mut [f32], r: &mut [f32]) {
        let coef = |ms: f64| (-1.0 / (ms * 0.001 * rate)).exp();
        let (att, rel, peak_rel) = (coef(0.5), coef(40.0), coef(600.0));
        let n = l.len();
        for i in 0..n {
            let a = a0 + (a1 - a0) * i as f64 / n.max(1) as f64;
            let x = (l[i].abs().max(r[i].abs())) as f64;
            let c = if x > self.env { att } else { rel };
            self.env = x + (self.env - x) * c;
            self.peak = if self.env > self.peak {
                self.env
            } else {
                self.env + (self.peak - self.env) * peak_rel
            };
            let below_db = if self.peak > 1e-9 {
                20.0 * (self.env.max(1e-9) / self.peak).log10()
            } else {
                0.0
            };
            let gain_db = (below_db * (color::GATE_MAX_RATIO - 1.0) * a).max(-80.0);
            let g = db_to_gain(gain_db, f64::NEG_INFINITY) as f32;
            l[i] *= g;
            r[i] *= g;
        }
    }
}

// ------------------------------------------------------------------ Noise

/// White noise, low-passed (knob left) or high-passed (knob right), mixed into the channel.
/// It fades in as the knob turns away from the centre.
#[derive(Clone)]
struct Noise {
    rng: u64,
    svf: [Svf; 2],
}

impl Default for Noise {
    fn default() -> Self {
        Noise {
            rng: 0x9E37_79B9_7F4A_7C15,
            svf: Default::default(),
        }
    }
}

impl Noise {
    fn reset(&mut self) {
        *self = Noise::default();
    }

    /// Uniform white noise in −1..1 (xorshift64*), the same every time from a reset, so an
    /// export is repeatable.
    #[inline]
    fn next(&mut self) -> f64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let v = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    fn process(&mut self, from: f64, to: f64, rate: f64, l: &mut [f32], r: &mut [f32]) {
        if from == 0.0 && to == 0.0 {
            self.reset();
            return;
        }
        // (g, kind) at a knob position; at the centre, an open filter of the other end's kind.
        let at = |knob: f64, other: f64| -> (f64, f64) {
            match noise_filter(knob).or_else(|| noise_filter(other)) {
                Some((PassKind::LowPass, f)) if knob != 0.0 => (g_of(f, rate), -1.0),
                Some((PassKind::LowPass, _)) => (g_of(0.45 * rate, rate), -1.0),
                Some((PassKind::HighPass, f)) if knob != 0.0 => (g_of(f, rate), 1.0),
                _ => (g_of(1.0, rate), 1.0),
            }
        };
        let (g0, k0) = at(from, to);
        let (g1, k1) = at(to, from);
        if k0 != k1 {
            self.svf = Default::default();
        }
        let kind = k1;
        let g0 = if k0 == k1 { g0 } else { g1 };
        // Uniform noise has RMS 1/√3; scale to the level, faded in with the knob.
        let level = db_to_gain(color::NOISE_DB, f64::NEG_INFINITY) * 3f64.sqrt();
        let (a0, a1) = (unit(from).abs(), unit(to).abs());
        let n = l.len();
        for i in 0..n {
            let f = i as f64 / n.max(1) as f64;
            let g = g0 + (g1 - g0) * f;
            let amp = level * (a0 + (a1 - a0) * f);
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                let w = self.next();
                let (lp, _, hp) = self.svf[ch].tick(w, g, K_BUTTERWORTH);
                buf[i] += (amp * if kind < 0.0 { lp } else { hp }) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn sine(freq: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (0.5 * (2.0 * std::f64::consts::PI * freq * i as f64 / RATE).sin()) as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Run `fx` over `l` in 256-sample blocks with the knob held at `knob`.
    fn run(fx: ColorFx, knob: f64, mut l: Vec<f32>) -> Vec<f32> {
        let mut r = l.clone();
        let mut c = TrackColor::default();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            c.process(fx, knob, knob, Some(120.0), RATE, a, b);
        }
        l
    }

    #[test]
    fn centre_is_bit_exact() {
        for fx in ColorFx::ALL {
            let x = sine(440.0, 4096);
            assert_eq!(run(fx, 0.0, x.clone()), x, "{fx:?}");
        }
    }

    #[test]
    fn dub_echo_repeats_on_the_beat_and_dies_away() {
        // A click, echoed mid-range: repeats every half beat at 120 BPM (0.25 s).
        let mut x = vec![0.0f32; (RATE * 8.0) as usize];
        x[100] = 1.0;
        let mut l = x.clone();
        let mut r = x.clone();
        let mut c = TrackColor::default();
        let n = l.len();
        let quarter = (0.25 * RATE) as usize;
        for (i, (a, b)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
            // Knob back to the centre after the click: the echo carries on.
            let k = if i * 256 < 1000 { -100.0 } else { 0.0 };
            c.process(ColorFx::DubEcho, k, k, Some(120.0), RATE, a, b);
        }
        let energy = |a: usize, b: usize| rms(&l[a.min(n)..b.min(n)]);
        let first = energy(100 + quarter - 200, 100 + quarter + 2000);
        let second = energy(100 + 2 * quarter - 200, 100 + 2 * quarter + 2000);
        let between = energy(100 + 3000, 100 + quarter - 400);
        assert!(first > 10.0 * between, "first {first} between {between}");
        assert!(second < first && second > first * 0.2, "{first} {second}");
        // It has stopped by the end, and the channel is untouched again.
        assert!(!c.echo.active);
        assert!(energy(n - 2000, n) < 1e-6);
    }

    #[test]
    fn sweep_band_pass_narrows() {
        let wide = rms(&run(ColorFx::Sweep, 5.0, sine(100.0, 48_000))[24_000..]);
        let narrow = rms(&run(ColorFx::Sweep, 100.0, sine(100.0, 48_000))[24_000..]);
        let centre = rms(&run(ColorFx::Sweep, 100.0, sine(1_000.0, 48_000))[24_000..]);
        let full = rms(&sine(100.0, 48_000));
        assert!(wide > full * 0.9, "wide {wide}");
        assert!(narrow < full * 0.1, "narrow {narrow}");
        assert!(centre > full * 0.5, "centre {centre}");
    }

    #[test]
    fn sweep_gate_pushes_tails_down() {
        // Hits with a quiet tail: the tail gets quieter, the hit stays.
        let mut x = vec![0.0f32; 48_000];
        for (i, v) in x.iter_mut().enumerate() {
            let phase = i % 12_000;
            let amp = if phase < 2_000 { 0.8 } else { 0.05 };
            *v = amp * (2.0 * std::f64::consts::PI * 200.0 * i as f64 / RATE).sin() as f32;
        }
        let y = run(ColorFx::Sweep, -100.0, x.clone());
        let tail = |s: &[f32]| rms(&s[36_000 + 6_000..36_000 + 11_000]);
        let hit = |s: &[f32]| rms(&s[36_000 + 500..36_000 + 1_800]);
        assert!(tail(&y) < tail(&x) * 0.1, "{} {}", tail(&y), tail(&x));
        assert!(hit(&y) > hit(&x) * 0.7);
    }

    #[test]
    fn noise_is_added_and_filtered() {
        let silent = vec![0.0f32; 48_000];
        let full = rms(&run(ColorFx::Noise, 100.0, silent.clone())[24_000..]);
        let half = rms(&run(ColorFx::Noise, 50.0, silent.clone())[24_000..]);
        // High-passed at 12 kHz, the noise keeps a good part of its level; low-passed
        // at 150 Hz, very little.
        let dark = rms(&run(ColorFx::Noise, -100.0, silent)[24_000..]);
        assert!(full > 0.01 && full < 0.1, "{full}");
        assert!(half < full);
        assert!(dark < full * 0.3, "{dark} {full}");
        // Repeatable.
        assert_eq!(
            run(ColorFx::Noise, 30.0, vec![0.0; 1000]),
            run(ColorFx::Noise, 30.0, vec![0.0; 1000])
        );
    }
}
