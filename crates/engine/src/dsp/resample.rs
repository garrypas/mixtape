//! Windowed-sinc resampler for turntable-style tempo changes and sample-rate conversion.
//!
//! The clip's oversampling setting (1x/2x/4x) sets how finely the sinc kernel is sampled and
//! how long it is: higher settings give a sharper anti-aliasing filter and less interpolation
//! error, at more CPU cost.

use dj_core::Oversampling;

use crate::source::Feed;

struct Quality {
    /// Zero crossings either side of the kernel centre.
    zeros: usize,
    /// Kernel table entries per input sample.
    res: usize,
    /// Passband edge as a fraction of the (lower) Nyquist frequency.
    rolloff: f64,
}

fn quality(o: Oversampling) -> Quality {
    match o {
        Oversampling::X1 => Quality {
            zeros: 8,
            res: 128,
            rolloff: 0.90,
        },
        Oversampling::X2 => Quality {
            zeros: 16,
            res: 256,
            rolloff: 0.94,
        },
        Oversampling::X4 => Quality {
            zeros: 32,
            res: 512,
            rolloff: 0.97,
        },
    }
}

const KAISER_BETA: f64 = 9.0;
/// Drop consumed input once this much has built up.
const DRAIN_AT: usize = 16384;

pub(crate) struct Resampler {
    /// Input frames per output frame.
    step: f64,
    half: usize,
    res: usize,
    /// Kernel at x = i / res for i in 0..=half*res (+1 guard entry).
    table: Vec<f32>,
    /// Exact copy when no rate change is needed.
    bypass: bool,
    l: Vec<f32>,
    r: Vec<f32>,
    pos: f64,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    /// `start_frac` is the fractional part of the first output's input position.
    /// The feed must start [`Resampler::history`] frames before that position.
    pub fn new(step: f64, o: Oversampling, start_frac: f64) -> Self {
        let bypass = step == 1.0 && start_frac == 0.0;
        let q = quality(o);
        let fc = q.rolloff * (1.0 / step).min(1.0);
        let half = if bypass {
            0
        } else {
            (q.zeros as f64 / fc).ceil() as usize
        };
        let len = half * q.res + 2;
        let norm = bessel_i0(KAISER_BETA);
        let table = (0..len)
            .map(|i| {
                let x = i as f64 / q.res as f64;
                if half == 0 || x >= half as f64 {
                    return 0.0;
                }
                let u = x / half as f64;
                let w = bessel_i0(KAISER_BETA * (1.0 - u * u).sqrt()) / norm;
                let y = std::f64::consts::PI * fc * x;
                let sinc = if y == 0.0 { 1.0 } else { y.sin() / y };
                (fc * sinc * w) as f32
            })
            .collect();
        Resampler {
            step,
            half,
            res: q.res,
            table,
            bypass,
            l: Vec::new(),
            r: Vec::new(),
            pos: half as f64 + start_frac,
        }
    }

    pub fn history(&self) -> usize {
        self.half
    }

    /// Fill `out_l`/`out_r` (equal lengths), pulling input from `feed` as needed.
    pub fn process(&mut self, feed: &mut dyn Feed, out_l: &mut [f32], out_r: &mut [f32]) {
        let half = self.half;
        for k in 0..out_l.len() {
            let i = self.pos as usize;
            let need = i + half + 1;
            if need > self.l.len() {
                let more = need - self.l.len() + 2048;
                feed.pull(&mut self.l, &mut self.r, more);
            }
            if self.bypass {
                out_l[k] = self.l[i];
                out_r[k] = self.r[i];
            } else {
                let (mut sl, mut sr) = (0.0f32, 0.0f32);
                let first = i + 1 - half;
                let res = self.res as f64;
                for j in 0..2 * half {
                    // Offset of this tap from the output position, in input samples.
                    let x = ((first + j) as f64 - self.pos).abs() * res;
                    let xi = x as usize;
                    let f = (x - xi as f64) as f32;
                    let w = self.table[xi] + (self.table[xi + 1] - self.table[xi]) * f;
                    sl += self.l[first + j] * w;
                    sr += self.r[first + j] * w;
                }
                out_l[k] = sl;
                out_r[k] = sr;
            }
            self.pos += self.step;
        }
        let keep_from = (self.pos as usize).saturating_sub(half + 1);
        if keep_from > DRAIN_AT {
            self.l.drain(..keep_from);
            self.r.drain(..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine wave at a given rate, starting at frame `start`.
    struct Sine {
        freq: f64,
        rate: f64,
        n: i64,
    }

    impl Feed for Sine {
        fn pull(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, n: usize) {
            for _ in 0..n {
                let v = (2.0 * std::f64::consts::PI * self.freq * self.n as f64 / self.rate).sin();
                l.push(v as f32);
                r.push(v as f32);
                self.n += 1;
            }
        }
    }

    #[test]
    fn resampled_sine_matches_ideal() {
        for o in Oversampling::ALL {
            // 44.1 kHz source, played 5% faster into 48 kHz.
            let step = 1.05 * 44100.0 / 48000.0;
            let mut rs = Resampler::new(step, o, 0.25);
            let h = rs.history() as i64;
            let mut feed = Sine {
                freq: 1000.0,
                rate: 44100.0,
                n: -h,
            };
            let (mut l, mut r) = (vec![0.0; 4000], vec![0.0; 4000]);
            rs.process(&mut feed, &mut l, &mut r);
            let mut err = 0.0f64;
            for (k, &v) in l.iter().enumerate().skip(200) {
                let t = (0.25 + k as f64 * step) / 44100.0;
                let ideal = (2.0 * std::f64::consts::PI * 1000.0 * t).sin();
                err = err.max((v as f64 - ideal).abs());
            }
            assert!(err < 0.01, "{o:?}: max error {err}");
        }
    }

    #[test]
    fn bypass_is_exact() {
        let mut rs = Resampler::new(1.0, Oversampling::X1, 0.0);
        let mut feed = Sine {
            freq: 440.0,
            rate: 48000.0,
            n: 0,
        };
        let (mut l, mut r) = (vec![0.0; 100], vec![0.0; 100]);
        rs.process(&mut feed, &mut l, &mut r);
        let ideal = (2.0 * std::f64::consts::PI * 440.0 * 10.0 / 48000.0).sin() as f32;
        assert_eq!(l[10], ideal);
    }
}
