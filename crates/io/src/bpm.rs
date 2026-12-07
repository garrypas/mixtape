//! Simple tempo estimate: onset-strength envelope + autocorrelation.
//!
//! Good enough for a first guess. Half/double-tempo errors happen, which is why
//! the user can override the detected BPM.

const HOP: usize = 128;
const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 200.0;

/// Accumulates mono energy per hop while decoding.
pub(crate) struct BpmDetector {
    sample_rate: u32,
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

    pub fn finish(self) -> Option<f64> {
        let e = &self.energies;
        if e.len() < 64 {
            return None;
        }
        // Onset strength: rectified rise in log energy, minus its local mean.
        let log: Vec<f32> = e.iter().map(|&x| (1.0 + 1000.0 * x).ln()).collect();
        let mut onset: Vec<f32> = log.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
        let mean = onset.iter().sum::<f32>() / onset.len() as f32;
        onset.iter_mut().for_each(|x| *x -= mean);

        // Analyse at most ~90 s from the middle of the track, to bound the cost.
        let hops_per_sec = self.sample_rate as f64 / HOP as f64;
        let max_len = (90.0 * hops_per_sec) as usize;
        if onset.len() > max_len {
            let start = (onset.len() - max_len) / 2;
            onset = onset[start..start + max_len].to_vec();
        }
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

        // Score candidate tempos, rewarding beats that repeat at 2x and 4x the period,
        // and gently preferring tempos near 120 BPM (typical for dance music).
        let mut best = (0.0, f64::MIN);
        let mut bpm = MIN_BPM;
        while bpm <= MAX_BPM {
            let lag = lag_of(bpm);
            let score = acf(lag) + 0.5 * acf(2.0 * lag) + 0.25 * acf(4.0 * lag);
            let weight = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
            let s = score * weight;
            if s > best.1 {
                best = (bpm, s);
            }
            bpm += 0.1;
        }
        (best.1 > 0.0).then(|| (best.0 * 10.0).round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let got = d.finish().unwrap();
        assert!((got - bpm).abs() < 1.0, "got {got}");
    }
}
