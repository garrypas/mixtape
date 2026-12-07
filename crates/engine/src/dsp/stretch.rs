//! Phase-vocoder time-stretching with identity phase locking (Laroche & Dolson), used when
//! a clip has Preserve key on: the tempo changes and the pitch doesn't.
//!
//! Output frame `n` (at the source's sample rate) plays source frame `s0 + n * speed`.

use std::f32::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::source::{Feed, Reader};

/// Synthesis frames overlap by this factor.
const OVERLAP: usize = 4;

pub(crate) struct Stretch {
    reader: Reader,
    n: usize,
    hs: usize,
    ha: f64,
    s0: f64,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    /// Input buffer, starting at absolute source frame `in_base`.
    input: [Vec<f32>; 2],
    in_base: i64,
    /// Next analysis frame index.
    m: i64,
    /// Overlap-add buffer, starting at output frame `acc_base`.
    acc: [Vec<f32>; 2],
    acc_base: i64,
    /// Next output frame to hand out.
    emit: i64,
    prev_start: Option<i64>,
    prev_phase: [Vec<f32>; 2],
    synth_phase: [Vec<f32>; 2],
    spec: Vec<Complex<f32>>,
    mag: Vec<f32>,
    phase: Vec<f32>,
    peak_of: Vec<usize>,
}

fn princarg(x: f32) -> f32 {
    x - 2.0 * PI * (x / (2.0 * PI)).round()
}

impl Stretch {
    pub fn new(
        src: Option<Box<dyn crate::AudioSource>>,
        sample_rate: u32,
        s0: f64,
        speed: f64,
    ) -> Self {
        let n = if sample_rate > 50_000 { 8192 } else { 4096 };
        let hs = n / OVERLAP;
        let ha = hs as f64 * speed;
        let m0 = 1 - (n / (2 * hs)) as i64;
        let in_base = (s0 + m0 as f64 * ha).round() as i64 - (n / 2) as i64;
        let mut planner = FftPlanner::new();
        let bins = n / 2 + 1;
        Stretch {
            reader: Reader::new(src, in_base),
            n,
            hs,
            ha,
            s0,
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos())
                .collect(),
            fft: planner.plan_fft_forward(n),
            ifft: planner.plan_fft_inverse(n),
            input: [Vec::new(), Vec::new()],
            in_base,
            m: m0,
            acc: [Vec::new(), Vec::new()],
            acc_base: m0 * hs as i64 - (n / 2) as i64,
            emit: 0,
            prev_start: None,
            prev_phase: [vec![0.0; bins], vec![0.0; bins]],
            synth_phase: [vec![0.0; bins], vec![0.0; bins]],
            spec: vec![Complex::default(); n],
            mag: vec![0.0; bins],
            phase: vec![0.0; bins],
            peak_of: vec![0; bins],
        }
    }

    fn frame_start(&self, m: i64) -> i64 {
        (self.s0 + m as f64 * self.ha).round() as i64 - (self.n / 2) as i64
    }

    /// Output frames before this are final.
    fn ready(&self) -> i64 {
        self.m * self.hs as i64 - (self.n / 2) as i64
    }

    fn process_frame(&mut self) {
        let (n, hs) = (self.n, self.hs);
        let bins = n / 2 + 1;
        let start = self.frame_start(self.m);
        let need = (start + n as i64 - self.in_base) as usize;
        if self.input[0].len() < need {
            let more = need - self.input[0].len();
            let [l, r] = &mut self.input;
            self.reader.pull(l, r, more);
        }
        let off = (start - self.in_base) as usize;
        let hop_a = self.prev_start.map(|p| (start - p) as f32);

        let out_at = self.m * hs as i64 - (n / 2) as i64 - self.acc_base;
        let out_end = out_at as usize + n;
        for a in &mut self.acc {
            if a.len() < out_end {
                a.resize(out_end, 0.0);
            }
        }

        for ch in 0..2 {
            for (i, c) in self.spec.iter_mut().enumerate() {
                *c = Complex::new(self.input[ch][off + i] * self.window[i], 0.0);
            }
            self.fft.process(&mut self.spec);
            for k in 0..bins {
                self.mag[k] = self.spec[k].norm();
                self.phase[k] = self.spec[k].arg();
            }

            // Peaks: local maxima over ±2 bins. Every bin is locked to the nearest peak.
            let mut peaks = Vec::new();
            for k in 0..bins {
                let lo = k.saturating_sub(2);
                let hi = (k + 2).min(bins - 1);
                if (lo..=hi).all(|j| j == k || self.mag[k] > self.mag[j]) {
                    peaks.push(k);
                }
            }
            if peaks.is_empty() {
                peaks.push(0);
            }
            let mut pi = 0;
            for (k, peak_of) in self.peak_of.iter_mut().enumerate() {
                while pi + 1 < peaks.len()
                    && (peaks[pi + 1] as isize - k as isize).abs()
                        <= (k as isize - peaks[pi] as isize).abs()
                {
                    pi += 1;
                }
                *peak_of = peaks[pi];
            }

            let synth = &mut self.synth_phase[ch];
            let prev = &mut self.prev_phase[ch];
            match hop_a {
                Some(ha) if ha > 0.0 => {
                    for &p in &peaks {
                        let omega = 2.0 * PI * p as f32 / n as f32;
                        let dev = princarg(self.phase[p] - prev[p] - omega * ha);
                        let inst = omega + dev / ha;
                        synth[p] = princarg(synth[p] + inst * hs as f32);
                    }
                    for k in 0..bins {
                        let p = self.peak_of[k];
                        if p != k {
                            synth[k] = synth[p] + (self.phase[k] - self.phase[p]);
                        }
                    }
                }
                _ => synth.copy_from_slice(&self.phase),
            }
            prev.copy_from_slice(&self.phase);

            for k in 0..bins {
                self.spec[k] = Complex::from_polar(self.mag[k], synth[k]);
            }
            for k in bins..n {
                self.spec[k] = self.spec[n - k].conj();
            }
            self.ifft.process(&mut self.spec);
            // Hann analysis and synthesis windows at 4x overlap sum to 1.5.
            let scale = 1.0 / (n as f32 * 1.5);
            let acc = &mut self.acc[ch];
            for i in 0..n {
                acc[out_at as usize + i] += self.spec[i].re * self.window[i] * scale;
            }
        }

        self.prev_start = Some(start);
        self.m += 1;
        let drop = (self.frame_start(self.m) - self.in_base).max(0) as usize;
        let drop = drop.min(self.input[0].len());
        if drop > 0 {
            for b in &mut self.input {
                b.drain(..drop);
            }
            self.in_base += drop as i64;
        }
    }
}

impl Feed for Stretch {
    fn pull(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, n: usize) {
        let end = self.emit + n as i64;
        while self.ready() < end {
            self.process_frame();
        }
        let from = (self.emit - self.acc_base) as usize;
        l.extend_from_slice(&self.acc[0][from..from + n]);
        r.extend_from_slice(&self.acc[1][from..from + n]);
        self.emit = end;
        let drop = (self.emit - self.acc_base) as usize;
        for a in &mut self.acc {
            a.drain(..drop);
        }
        self.acc_base = self.emit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AudioSource;

    struct SineSource {
        n: u64,
    }

    impl AudioSource for SineSource {
        fn channels(&self) -> usize {
            1
        }
        fn seek(&mut self, frame: u64) -> bool {
            self.n = frame;
            true
        }
        fn read(&mut self, buf: &mut [f32]) -> usize {
            for v in buf.iter_mut() {
                *v = (2.0 * PI * 440.0 * self.n as f32 / 44100.0).sin() * 0.5;
                self.n += 1;
            }
            buf.len()
        }
    }

    /// Dominant frequency by counting zero crossings.
    fn freq(x: &[f32]) -> f32 {
        let z = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        z as f32 * 44100.0 / x.len() as f32
    }

    #[test]
    fn keeps_pitch_and_level() {
        for speed in [0.8, 1.25] {
            let mut s = Stretch::new(Some(Box::new(SineSource { n: 0 })), 44100, 10_000.0, speed);
            let (mut l, mut r) = (Vec::new(), Vec::new());
            s.pull(&mut l, &mut r, 44100);
            let tail = &l[8000..];
            let f = freq(tail);
            assert!((f - 440.0).abs() < 3.0, "speed {speed}: {f} Hz");
            let peak = tail.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((peak - 0.5).abs() < 0.05, "speed {speed}: peak {peak}");
        }
    }
}
