//! Tempo detection in two stages:
//!
//! 1. A coarse estimate from the autocorrelation of an onset-strength envelope (kick-weighted,
//!    over a ~46 ms energy window so sub-bass ripple doesn't alias into it).
//!    Half/double-tempo errors can happen here, which is why the user can override the BPM.
//! 2. Refinement for beatmatching: a Fourier comb (beat frequency plus harmonics) over the
//!    whole track pins the tempo down to around 0.005 BPM.
//!
//! Then the beat grid: the track is folded at the beat period to find where the sharpest
//! attacks (kicks) land, and bar starts are taken from where kicks come back after a gap
//! (the start of the track, drops after breakdowns).

const HOP: usize = 128;
const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 200.0;
/// Estimates below this are taken to be half the real tempo.
const HALF_TIME_BELOW: f64 = 90.0;
/// Hops per box of the coarse estimate's energy window (applied twice: a triangle).
const COARSE_SMOOTH: usize = 8;
/// Window of the local mean removed from the onset envelope for the coarse estimate (seconds).
const LOCAL_MEAN_SECS: f64 = 1.5;

/// Accumulates mono energy per hop while decoding.
pub(crate) struct BpmDetector {
    sample_rate: u32,
    /// Low-passed (kick) energy per hop.
    energies: Vec<f32>,
    acc: f32,
    n: usize,
    /// One-pole low-pass state, to favour kick drums.
    lp: f32,
    lp_coeff: f32,
}

impl BpmDetector {
    pub fn new(sample_rate: u32) -> Self {
        let cutoff = 200.0f32;
        let lp_coeff = 1.0 - (-2.0 * std::f32::consts::PI * cutoff / sample_rate as f32).exp();
        BpmDetector {
            sample_rate,
            energies: Vec::new(),
            acc: 0.0,
            n: 0,
            lp: 0.0,
            lp_coeff,
        }
    }

    pub fn push(&mut self, interleaved: &[f32], channels: usize) {
        for frame in interleaved.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            self.lp += self.lp_coeff * (mono - self.lp);
            self.acc += self.lp * self.lp;
            self.n += 1;
            if self.n == HOP {
                self.energies.push(self.acc);
                self.acc = 0.0;
                self.n = 0;
            }
        }
    }

    pub fn finish(self) -> Option<Tempo> {
        let e = &self.energies;
        if e.len() < 64 {
            return None;
        }
        // Onset strength: rectified rise in log energy. `full` (hop-accurate) is for the
        // refinement and beat grid. The coarse estimate uses energy over a longer window
        // (triangular, ~46 ms): a sustained sub-bass note's energy ripples at twice its pitch,
        // which the short hop aliases into spikes that can outscore the beat.
        let full = rise(e);
        let mut onset = rise(&moving_sum(&moving_sum(e, COARSE_SMOOTH), COARSE_SMOOTH));

        // Analyse at most ~90 s from the middle of the track, to bound the cost.
        let hops_per_sec = self.sample_rate as f64 / HOP as f64;
        let max_len = (90.0 * hops_per_sec) as usize;
        if onset.len() > max_len {
            let start = (onset.len() - max_len) / 2;
            onset = onset[start..start + max_len].to_vec();
        }
        // Remove the slow swell of sections (breakdowns, drops), which would otherwise
        // flatten the autocorrelation.
        let onset = minus_local_mean(&onset, (LOCAL_MEAN_SECS * hops_per_sec) as usize);
        let lag_of = |bpm: f64| 60.0 * hops_per_sec / bpm;

        // Autocorrelation at every integer lag we might need (up to 4 beats at MIN_BPM).
        let max_lag = (4.0 * lag_of(MIN_BPM)).ceil() as usize + 2;
        let table: Vec<f64> = (0..=max_lag)
            .map(|l| {
                if l >= onset.len() {
                    return 0.0;
                }
                onset
                    .iter()
                    .zip(&onset[l..])
                    .map(|(a, b)| (*a * *b) as f64)
                    .sum::<f64>()
                    / (onset.len() - l) as f64
            })
            .collect();
        let acf = |lag: f64| -> f64 {
            // Linear interpolation between integer lags.
            let l0 = lag.floor() as usize;
            let f = lag - l0 as f64;
            let at = |l: usize| table.get(l).copied().unwrap_or(0.0);
            at(l0) * (1.0 - f) + at(l0 + 1) * f
        };

        // Score candidate tempos, rewarding beats that repeat at 2x and 4x the period (as much
        // as at 1x: a 3/4-beat lag from syncopation can match 1x, but not a 4-beat bar), and
        // gently preferring tempos near 120 BPM (typical for dance music).
        let mut best = (0.0, f64::MIN);
        let mut bpm = MIN_BPM;
        while bpm <= MAX_BPM {
            let lag = lag_of(bpm);
            let score = acf(lag) + acf(2.0 * lag) + acf(4.0 * lag);
            let weight = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
            let s = score * weight;
            if s > best.1 {
                best = (bpm, s);
            }
            bpm += 0.1;
        }
        if best.1 <= 0.0 {
            return None;
        }
        // Half-tempo errors are the common failure. Dance music is almost never below 90 BPM,
        // so read a slow estimate as double time (the user can override it).
        if best.0 < HALF_TIME_BELOW {
            best.0 *= 2.0;
        }
        let period = refine_period(&full, lag_of(best.0), hops_per_sec);
        let bpm = (60.0 * hops_per_sec / period * 1000.0).round() / 1000.0;
        let period = 60.0 * hops_per_sec / bpm;
        let downbeat = find_downbeat(&full, &self.energies[1..], period) / hops_per_sec;
        Some(Tempo { bpm, downbeat })
    }
}

/// Detected tempo and beat grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    pub bpm: f64,
    /// Time (seconds) of the first beat that starts a bar. Approximate: bars are assumed to be
    /// 4 beats, and the bar start is guessed from where the strongest kicks fall.
    pub downbeat: f64,
}

/// Onset strength: rectified rise in log energy from one hop to the next.
/// Index `i` is the rise into hop `i + 1`.
fn rise(energies: &[f32]) -> Vec<f32> {
    let log: Vec<f32> = energies.iter().map(|&x| (1.0 + 1000.0 * x).ln()).collect();
    log.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect()
}

/// Sum of each value and the `n - 1` before it.
fn moving_sum(x: &[f32], n: usize) -> Vec<f32> {
    let mut acc = 0.0f64;
    (0..x.len())
        .map(|i| {
            acc += x[i] as f64;
            if i >= n {
                acc -= x[i - n] as f64;
            }
            acc as f32
        })
        .collect()
}

/// `x` minus its centred moving average over `window` values.
fn minus_local_mean(x: &[f32], window: usize) -> Vec<f32> {
    let half = window.max(2) / 2;
    let mut cum = vec![0.0f64; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        cum[i + 1] = cum[i] + *v as f64;
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            (x[i] as f64 - (cum[b] - cum[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// Correction (in hops) from the detected step to the kick's start. Calibrated on synthetic
/// kicks.
const ONSET_LATENCY: f64 = 0.0;
/// How long a kick's body lasts, for telling it from shorter bass hits (seconds).
const KICK_BODY: f64 = 0.09;

/// First bar start, in hops, for beats every `period` hops. `onset` is the log-energy rise and
/// `energy` the energy per hop, both of the low-passed signal, aligned so index `i` is hop `i`.
fn find_downbeat(onset: &[f32], energy: &[f32], period: f64) -> f64 {
    let n = onset.len().min(energy.len());
    let low = &onset[..n];

    // Beat phase. Average the low-band energy over every beat of the track to get one typical
    // beat, then find where it steps up most from quiet to a long, loud burst: the kick. Off-beat
    // bass hits can have sharper attacks, but they're shorter and don't follow a gap.
    let bins = period.round().max(8.0) as usize;
    let mut profile = vec![0.0f64; bins];
    for (i, &e) in energy[..n].iter().enumerate() {
        let b = ((i as f64 / period).fract() * bins as f64) as usize;
        profile[b.min(bins - 1)] += e as f64;
    }
    let hops_per_sec = 44100.0 / HOP as f64; // only sets the window length; close enough at any rate
    let w = ((KICK_BODY * hops_per_sec) as usize).clamp(2, bins / 3);
    let at = |b: isize| profile[b.rem_euclid(bins as isize) as usize];
    let step: Vec<f64> = (0..bins as isize)
        .map(|b| {
            let after: f64 = (0..w as isize).map(|j| at(b + j)).sum();
            let before: f64 = (1..=w as isize).map(|j| at(b - j)).sum();
            after - before
        })
        .collect();
    let (b, _) = step
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    if std::env::var_os("DJ_BPM_DEBUG").is_some() {
        let mx = profile.iter().fold(0.0f64, |m, v| m.max(*v));
        for (k, v) in profile.iter().enumerate() {
            let mark = if k == b { " ← kick" } else { "" };
            eprintln!("{k:4} {}{mark}", "#".repeat((v / mx * 40.0) as usize));
        }
    }
    // The step peaks where the kick's energy has built up, which can be tens of ms after it
    // starts. Its start is the sharpest relative rise in the window leading up to the step.
    let ln = |b: isize| (at(b) + 1e-9).ln();
    let start = (b as isize - w as isize..=b as isize + 1)
        .max_by(|x, y| (ln(*x) - ln(x - 1)).total_cmp(&(ln(*y) - ln(y - 1))))
        .unwrap();
    // Rise into bin `start` happened somewhere within the previous bin.
    let first = ((start as f64 - 0.5) / bins as f64 * period + ONSET_LATENCY).rem_euclid(period);

    // Kick strength on each beat (low band: kicks, not hats). The window reaches past the
    // kick's start, as its energy can take a few hops to rise.
    let beats = ((n as f64 - first) / period).floor().max(0.0) as usize;
    let strength: Vec<f64> = (0..beats)
        .map(|k| {
            let c = (first + k as f64 * period).round() as isize;
            (c - 2..=c + 8)
                .filter_map(|i| usize::try_from(i).ok().and_then(|i| low.get(i)))
                .fold(0.0f32, |m, &v| m.max(v)) as f64
        })
        .collect();
    let mut sorted = strength.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);

    // Bar start: kicks coming back after at least 4 quiet beats (the track's first kick,
    // drops after breakdowns) almost always start a bar. Longer gaps count for more.
    let mut votes = [0.0f64; 4];
    let mut quiet = usize::MAX / 2; // before the track starts counts as quiet
    for k in 0..beats {
        let on = strength[k] > 0.5 * median;
        let sustained = (k..(k + 8).min(beats))
            .filter(|&j| strength[j] > 0.5 * median)
            .count()
            >= 6;
        if on && sustained && quiet >= 4 {
            votes[k % 4] += (quiet.min(64) as f64).sqrt();
        }
        quiet = if on { 0 } else { quiet + 1 };
    }
    if std::env::var_os("DJ_BPM_DEBUG").is_some() {
        eprintln!("bar votes {votes:?}");
        let mut q = usize::MAX / 2;
        for (k, &st) in strength.iter().enumerate() {
            let on = st > 0.5 * median;
            if on && q >= 4 {
                eprintln!(
                    "  kicks return at beat {k} ({:.2} s) after {q} quiet",
                    (first + k as f64 * period) / hops_per_sec
                );
            }
            q = if on { 0 } else { q + 1 };
        }
    }
    let j = if votes.iter().any(|&v| v > 0.0) {
        (0..4)
            .max_by(|a, b| votes[*a].total_cmp(&votes[*b]))
            .unwrap()
    } else {
        // No clear entries: fall back to the beat with the strongest kicks.
        let mut sum = [0.0; 4];
        for (k, s) in strength.iter().enumerate() {
            sum[k % 4] += s;
        }
        (0..4).max_by(|a, b| sum[*a].total_cmp(&sum[*b])).unwrap()
    };
    first + j as f64 * period
}

/// Hops summed per sample of the envelope used for refinement (it only needs ~20 Hz of content).
const DECIMATE: usize = 4;
const HARMONICS: usize = 8;

/// How strongly the onsets line up with a beat of `freq` cycles per sample: the summed power of
/// the envelope's Fourier coefficients at the beat frequency and its harmonics.
fn tempo_score(env: &[f64], freq: f64) -> f64 {
    let mut total = 0.0;
    for k in 1..=HARMONICS {
        let w = 2.0 * std::f64::consts::PI * k as f64 * freq;
        let (c, s) = (w.cos(), -w.sin());
        let (mut zr, mut zi) = (1.0f64, 0.0f64);
        let (mut ar, mut ai) = (0.0, 0.0);
        for (n, &x) in env.iter().enumerate() {
            ar += x * zr;
            ai += x * zi;
            (zr, zi) = (zr * c - zi * s, zr * s + zi * c);
            if n % 1024 == 1023 {
                let m = (zr * zr + zi * zi).sqrt();
                zr /= m;
                zi /= m;
            }
        }
        total += ar * ar + ai * ai;
    }
    total
}

/// Low-pass the onset envelope (windowed sinc, ~30 Hz) and keep every `DECIMATE`th value.
/// A plain box sum would fold sustained bass ripple down into the comb's harmonics.
fn decimate(onset: &[f32], hops_per_sec: f64) -> Vec<f64> {
    const HALF: isize = 48;
    let fc = 30.0 / hops_per_sec; // cycles per hop
    let taps: Vec<f64> = (-HALF..=HALF)
        .map(|k| {
            let x = k as f64;
            let sinc = if k == 0 {
                2.0 * fc
            } else {
                (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.5 + 0.5 * (std::f64::consts::PI * x / (HALF + 1) as f64).cos(); // Hann
            sinc * w
        })
        .collect();
    (0..onset.len() / DECIMATE)
        .map(|m| {
            let c = (m * DECIMATE) as isize;
            taps.iter()
                .enumerate()
                .filter_map(|(j, h)| {
                    let i = c + j as isize - HALF;
                    onset.get(usize::try_from(i).ok()?).map(|&x| h * x as f64)
                })
                .sum()
        })
        .collect()
}

/// Refine a beat period (in hops) using the whole track, to around 0.01 BPM.
fn refine_period(onset: &[f32], period: f64, hops_per_sec: f64) -> f64 {
    let env = decimate(onset, hops_per_sec);
    let mean = env.iter().sum::<f64>() / env.len().max(1) as f64;
    let env: Vec<f64> = env.iter().map(|x| x - mean).collect();
    let rate = hops_per_sec / DECIMATE as f64; // envelope samples per second
    let coarse = 60.0 * hops_per_sec / period;
    let score = |bpm: f64| tempo_score(&env, bpm / 60.0 / rate);

    // Scan ±1.5% around the coarse estimate, then zoom in on the best peak.
    let mut best = (coarse, f64::MIN);
    let mut step = 0.02;
    let (mut lo, mut hi) = (coarse * 0.985, coarse * 1.015);
    for _ in 0..3 {
        let mut b = lo;
        while b <= hi {
            let sc = score(b);
            if sc > best.1 {
                best = (b, sc);
            }
            b += step;
        }
        lo = best.0 - step;
        hi = best.0 + step;
        step /= 10.0;
    }
    // Parabolic interpolation of the final peak.
    let step = step * 10.0;
    let (y0, y1, y2) = (score(best.0 - step), best.1, score(best.0 + step));
    let den = y0 - 2.0 * y1 + y2;
    let bpm = if den < 0.0 {
        best.0 + 0.5 * step * (y0 - y2) / den
    } else {
        best.0
    };

    if std::env::var_os("DJ_BPM_DEBUG").is_some() {
        report(&env, rate, coarse, bpm);
    }
    60.0 * hops_per_sec / bpm
}

/// Debug report: how consistently the beat falls on the grid of `bpm` across the track.
fn report(env: &[f64], rate: f64, coarse: f64, bpm: f64) {
    let freq = bpm / 60.0 / rate;
    let win = (8.0 * rate) as usize;
    let mut phases = Vec::new();
    for (w, chunk) in env.chunks(win).enumerate() {
        let (mut ar, mut ai) = (0.0, 0.0);
        for (i, &x) in chunk.iter().enumerate() {
            let a = 2.0 * std::f64::consts::PI * freq * (w * win + i) as f64;
            ar += x * a.cos();
            ai -= x * a.sin();
        }
        phases.push((ai.atan2(ar), (ar * ar + ai * ai).sqrt()));
    }
    let mut mags: Vec<f64> = phases.iter().map(|p| p.1).collect();
    mags.sort_by(f64::total_cmp);
    let median = mags[mags.len() / 2];
    let strong: Vec<f64> = phases
        .iter()
        .filter(|p| p.1 > median)
        .map(|p| p.0)
        .collect();
    // Circular spread of the strong windows' beat phase, in ms.
    let (c, s) = strong
        .iter()
        .fold((0.0, 0.0), |(c, s), a| (c + a.cos(), s + a.sin()));
    let r = (c * c + s * s).sqrt() / strong.len().max(1) as f64;
    let spread = (-2.0 * r.ln()).sqrt() / (2.0 * std::f64::consts::PI) * 60.0 / bpm * 1000.0;
    // Drift: phase difference between the first and last third.
    let third = strong.len() / 3;
    let mean = |v: &[f64]| {
        v.iter()
            .fold((0.0, 0.0), |(c, s), a| (c + a.cos(), s + a.sin()))
    };
    let (c1, s1) = mean(&strong[..third]);
    let (c2, s2) = mean(&strong[2 * third..]);
    let drift = (s2.atan2(c2) - s1.atan2(c1)).sin().asin() / (2.0 * std::f64::consts::PI) * 60.0
        / bpm
        * 1000.0;
    eprintln!(
        "  coarse {coarse:.2} → {bpm:.3} BPM; beat spread {spread:.1} ms over {} strong windows; first→last third shift {drift:.1} ms",
        strong.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kick-like click track, with a quieter off-beat, at an awkward tempo.
    fn clicks(sr: u32, bpm: f64, secs: usize) -> Vec<f32> {
        let period = 60.0 / bpm * sr as f64;
        let mut samples = vec![0.0f32; sr as usize * secs];
        let mut beat = 0.0f64;
        let mut n = 0;
        while (beat as usize) < samples.len() {
            // Kick on the beat, hi-hat on the off-beat.
            let (gain, freq, decay) = if n % 2 == 0 {
                (1.0, 60.0, 30.0)
            } else {
                (0.3, 6000.0, 200.0)
            };
            let start = beat.round() as usize;
            for i in 0..2000.min(samples.len() - start) {
                let t = i as f32 / sr as f32;
                samples[start + i] +=
                    gain * (2.0 * std::f32::consts::PI * freq * t).sin() * (-t * decay).exp();
            }
            beat += period / 2.0;
            n += 1;
        }
        samples
    }

    #[test]
    fn precise_enough_to_beatmatch() {
        for (sr, bpm) in [(44100, 150.37), (48000, 128.123), (44100, 160.0)] {
            let mut d = BpmDetector::new(sr);
            d.push(&clicks(sr, bpm, 240), 1);
            let got = d.finish().unwrap().bpm;
            assert!((got - bpm).abs() < 0.005, "{bpm}: got {got}");
        }
    }

    #[derive(Clone, Copy)]
    enum Bass {
        /// Sidechained bass ducked by the kick and swelling back in.
        Pumping,
        /// Gap before each kick, then a short sharp bass hit on the off-beat (like
        /// "2D - Hymn"), whose attack is sharper than the kick's.
        OffBeatHit,
    }

    /// A trance-style track: kicks, bass, off-beat hats, a breakdown with no kicks, and a drop.
    /// Returns (samples, beat period, time of the first kick, which starts bar 1).
    fn trance(sr: u32, bpm: f64, bass: Bass) -> (Vec<f32>, f64, f64) {
        let period = 60.0 / bpm;
        let start = 0.8; // intro silence before the first kick
        let bars = 48;
        let mut s = vec![0.0f32; ((start + bars as f64 * 4.0 * period + 1.0) * sr as f64) as usize];
        let tau = 2.0 * std::f32::consts::PI;
        let p = period as f32;
        for beat in 0..bars * 4 {
            let bar = beat / 4;
            // Breakdown: bars 16–26 have no kick or bass; the drop is bar 28 (index 27).
            let breakdown = (16..27).contains(&bar);
            let t0 = start + beat as f64 * period;
            let i0 = (t0 * sr as f64).round() as usize;
            for i in 0..(period * sr as f64) as usize {
                let t = i as f32 / sr as f32;
                let mut v = 0.0;
                if !breakdown {
                    // Kick: pitch-swept sine, ramping in over a few ms, with a click.
                    let f = 50.0 + 120.0 * (-t * 40.0).exp();
                    let ramp = (t / 0.004).min(1.0);
                    v += 0.9 * ramp * (tau * f * t).sin() * (-t * 7.0).exp();
                    v += 0.3 * ((i * 7919 % 1000) as f32 / 500.0 - 1.0) * (-t * 400.0).exp();
                    match bass {
                        Bass::Pumping => {
                            let pump = (t / (p * 0.6)).min(1.0);
                            v += 0.3 * pump * pump * (tau * 55.0 * t).sin();
                        }
                        Bass::OffBeatHit => {
                            // Kick rings until the off-beat, where a short loud bass hits.
                            let tb = t - p / 2.0;
                            if (0.0..0.06).contains(&tb) {
                                v += 0.9 * (tau * 55.0 * tb).sin();
                            }
                            if t > p / 2.0 {
                                v *= if tb < 0.06 { 1.0 } else { 0.0 }; // gap before the next kick
                            }
                        }
                    }
                }
                // Off-beat hat (also in the breakdown).
                let th = t - p / 2.0;
                if th >= 0.0 {
                    v += 0.2 * ((i * 104729 % 997) as f32 / 498.0 - 1.0) * (-th * 300.0).exp();
                }
                if breakdown {
                    v += 0.2 * (tau * 220.0 * (t0 as f32 + t)).sin();
                }
                if let Some(x) = s.get_mut(i0 + i) {
                    *x += v * 0.6;
                }
            }
        }
        (s, period, start)
    }

    #[test]
    fn grid_lands_on_kicks_and_drops() {
        for bass in [Bass::Pumping, Bass::OffBeatHit] {
            let (sr, bpm) = (44100, 140.0);
            let (samples, period, first_kick) = trance(sr, bpm, bass);
            let mut d = BpmDetector::new(sr);
            d.push(&samples, 1);
            let t = d.finish().unwrap();
            assert!((t.bpm - bpm).abs() < 0.01, "bpm {}", t.bpm);
            // Bars start at the first kick, every 4 beats; the drop (bar 28) is one of them.
            let bar = 4.0 * period;
            let off = ((t.downbeat - first_kick) / bar + 0.5).rem_euclid(1.0) - 0.5;
            let ms = off * bar * 1000.0;
            eprintln!("grid vs kicks: {ms:+.1} ms");
            assert!(
                ms.abs() < 6.0,
                "downbeat {:.4}: {ms:+.1} ms from a bar start",
                t.downbeat
            );
        }
    }

    #[test]
    fn detects_click_track() {
        let sr = 44100;
        let bpm = 128.0;
        let period = (60.0 / bpm * sr as f64) as usize;
        let mut samples = vec![0.0f32; sr as usize * 30];
        for start in (0..samples.len()).step_by(period) {
            for i in 0..2000.min(samples.len() - start) {
                let t = i as f32 / sr as f32;
                samples[start + i] =
                    (2.0 * std::f32::consts::PI * 60.0 * t).sin() * (-t * 30.0).exp();
            }
        }
        let mut d = BpmDetector::new(sr);
        d.push(&samples, 1);
        let got = d.finish().unwrap().bpm;
        assert!((got - bpm).abs() < 1.0, "got {got}");
    }
}
