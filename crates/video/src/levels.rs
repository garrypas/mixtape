//! Turns the sound of the mix into the few numbers the effects move to: how strong the lows,
//! mids and highs are, how lively the passage is, and a pulse on each beat. Ported from the
//! Playlists app (`musicLevels.ts`). Everything is judged against the loudest the music has
//! been lately, so a quietly mastered song still fills the screen, and a quiet passage in a
//! loud one calms it.
//!
//! Unlike Playlists, the beat can come from the song's beat grid (its BPM is known here), so
//! the pulses keep the song's tempo; without a tempo they follow the sound.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Samples per spectrum, as the Web Audio analyser the effects were tuned with.
pub const FFT_SIZE: usize = 2048;

/// The shortest time between two beat pulses (seconds). More than three flashes a second can
/// trigger seizures in people with photosensitive epilepsy, so this must stay above a third of
/// a second. Faster music pulses on every other beat.
pub const MIN_BEAT_GAP: f32 = 0.35;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    /// Strength of the lows, mids and highs, 0-1, smoothed so fast music doesn't flicker them.
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// How lively the passage is, 0-1. Moves over a second or so.
    pub energy: f32,
    /// Jumps up on a beat (higher in livelier passages) and fades before the next, 0-1.
    pub beat: f32,
}

const BANDS: [(f32, f32); 3] = [(30.0, 150.0), (150.0, 2500.0), (2500.0, 12000.0)];
/// Below this (dB), it's silence however quiet the music has been.
const SILENCE_DB: f32 = -62.0;
/// How fast the remembered loudest level sinks (dB a second).
const PEAK_FALL: f32 = 0.15;
/// How far below the loudest level a band reads zero, and a whole passage reads calm (dB).
const BAND_RANGE: f32 = 26.0;
const PASSAGE_RANGE: f32 = 18.0;
/// How quickly a band's level rises and falls (seconds).
const BAND_RISE: f32 = 0.1;
const BAND_FALL: f32 = 0.7;
/// How far a band must jump above where it just was to be a beat, as a share of its loudest
/// (lows, mids; the highs don't make beats).
const BEAT_JUMP: [Option<f32>; 3] = [Some(0.22), Some(0.4), None];

/// How much of the way to a new value to move in `seconds`, when it takes about `time`.
fn approach(seconds: f32, time: f32) -> f32 {
    1.0 - (-seconds / time).exp()
}

/// The spectrum of the latest [`FFT_SIZE`] samples, in dB per bin, as Web Audio's
/// `getFloatFrequencyData` gives it (Blackman window, magnitude / N, no smoothing).
pub struct Analyser {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<Complex<f32>>,
    db: Vec<f32>,
}

impl Default for Analyser {
    fn default() -> Self {
        let n = FFT_SIZE;
        let window = (0..n)
            .map(|i| {
                let x = std::f32::consts::TAU * i as f32 / n as f32;
                0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
            })
            .collect();
        Analyser {
            fft: FftPlanner::new().plan_fft_forward(n),
            window,
            buf: vec![Complex::default(); n],
            db: vec![-200.0; n / 2],
        }
    }
}

impl Analyser {
    /// `samples` must hold [`FFT_SIZE`] mono samples, oldest first.
    pub fn spectrum(&mut self, samples: &[f32]) -> &[f32] {
        for ((b, &s), &w) in self.buf.iter_mut().zip(samples).zip(&self.window) {
            *b = Complex::new(s * w, 0.0);
        }
        self.fft.process(&mut self.buf);
        let n = FFT_SIZE as f32;
        for (d, b) in self.db.iter_mut().zip(&self.buf) {
            *d = (20.0 * (b.norm() / n).log10()).max(-200.0);
        }
        &self.db
    }
}

pub struct MusicFollower {
    levels: Levels,
    /// Loudest lately: bass, mid, treble, whole passage.
    peaks: [f32; 4],
    /// Each band's recent loudness (amplitude), which a beat has to jump above.
    recent: [f32; 3],
    /// Power averaged over a beat or so, so the gaps between drum hits don't read as quiet.
    passage_power: f32,
    since_beat: f32,
    /// Whether the sound itself had a beat in the last update.
    onset: bool,
}

impl Default for MusicFollower {
    fn default() -> Self {
        MusicFollower {
            levels: Levels::default(),
            peaks: [SILENCE_DB; 4],
            recent: [0.0; 3],
            passage_power: 0.0,
            since_beat: MIN_BEAT_GAP,
            onset: false,
        }
    }
}

impl MusicFollower {
    /// Where a level sits between `range` below the loudest lately (0) and the loudest (1).
    fn relative(&mut self, i: usize, db: f32, range: f32, seconds: f32) -> f32 {
        self.peaks[i] = db.max(self.peaks[i] - PEAK_FALL * seconds).max(SILENCE_DB);
        if db <= SILENCE_DB {
            0.0
        } else {
            (1.0 + (db - self.peaks[i]) / range).clamp(0.0, 1.0)
        }
    }

    /// Whether the sound itself jumped like a beat in the last update (even if no pulse was
    /// shown), for keeping a beat grid in step with what's heard.
    pub fn onset(&self) -> bool {
        self.onset
    }

    /// `spectrum` in dB per bin, each bin `bin_width` Hz wide, `seconds` since the last call.
    /// `grid` is `Some(true)` when the song's beat grid has a beat in this step (`Some(false)`
    /// when it hasn't); `None` without a tempo, when the beats follow the sound.
    pub fn update(
        &mut self,
        spectrum: &[f32],
        bin_width: f32,
        seconds: f32,
        grid: Option<bool>,
    ) -> Levels {
        let mut total = 0.0;
        let mut on_beat = false;
        let mut audible = false;
        for (i, &(from, to)) in BANDS.iter().enumerate() {
            let last = ((to / bin_width).floor() as usize).min(spectrum.len() - 1);
            let first = (from / bin_width).ceil() as usize;
            let power: f32 = spectrum[first..=last]
                .iter()
                .map(|db| 10f32.powf(db / 10.0))
                .sum();
            total += power;
            let target = self.relative(i, 10.0 * power.log10(), BAND_RANGE, seconds);
            let speed = if target > self.levels_band(i) {
                BAND_RISE
            } else {
                BAND_FALL
            };
            let level = self.levels_band(i);
            self.set_band(i, level + (target - level) * approach(seconds, speed));

            let amplitude = power.sqrt();
            if target > 0.0 {
                audible = true;
                if let Some(jump) = BEAT_JUMP[i]
                    && amplitude - self.recent[i] > jump * 10f32.powf(self.peaks[i] / 20.0)
                {
                    on_beat = true;
                }
            }
            self.recent[i] += (amplitude - self.recent[i]) * approach(seconds, 0.09);
        }
        self.onset = on_beat;
        self.passage_power += (total - self.passage_power) * approach(seconds, 0.5);
        let passage = self.relative(3, 10.0 * self.passage_power.log10(), PASSAGE_RANGE, seconds);
        let e = self.levels.energy;
        self.levels.energy +=
            (passage - e) * approach(seconds, if passage > e { 0.5 } else { 1.4 });

        self.since_beat += seconds;
        self.levels.beat *= (-seconds / 0.16).exp();
        let pulse = match grid {
            Some(hit) => hit && audible,
            None => on_beat,
        };
        if pulse && self.since_beat >= MIN_BEAT_GAP {
            self.since_beat = 0.0;
            self.levels.beat = 0.25 + 0.75 * self.levels.energy;
        }
        self.levels
    }

    fn levels_band(&self, i: usize) -> f32 {
        [self.levels.bass, self.levels.mid, self.levels.treble][i]
    }

    fn set_band(&mut self, i: usize, v: f32) {
        match i {
            0 => self.levels.bass = v,
            1 => self.levels.mid = v,
            _ => self.levels.treble = v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48000.0;
    const FPS: f32 = 30.0;

    /// A kick drum (decaying 60 Hz thump) every `period` seconds, with a quiet pad under it.
    fn song(t: f32, period: f32) -> f32 {
        let since = t % period;
        let kick = (std::f32::consts::TAU * 60.0 * since).sin() * (-since * 18.0).exp();
        let pad = 0.05 * (std::f32::consts::TAU * 440.0 * t).sin();
        0.8 * kick + pad
    }

    /// Runs `secs` of `signal` through the analyser at 30 frames a second; returns the levels.
    fn follow(secs: f32, grid: Option<f32>, signal: impl Fn(f32) -> f32) -> Vec<Levels> {
        let mut a = Analyser::default();
        let mut f = MusicFollower::default();
        let mut out = vec![];
        let frames = (secs * FPS) as usize;
        for i in 0..frames {
            let end = (i + 1) as f32 / FPS;
            let window: Vec<f32> = (0..FFT_SIZE)
                .map(|k| {
                    let t = end - (FFT_SIZE - k) as f32 / RATE;
                    if t < 0.0 { 0.0 } else { signal(t) }
                })
                .collect();
            let spectrum = a.spectrum(&window).to_vec();
            let hit = grid.map(|p| {
                let (t0, t1) = (i as f32 / FPS, end);
                (t1 / p).floor() > (t0 / p).floor() || i == 0
            });
            out.push(f.update(&spectrum, RATE / FFT_SIZE as f32, 1.0 / FPS, hit));
        }
        out
    }

    fn pulses(levels: &[Levels]) -> usize {
        levels.windows(2).filter(|w| w[1].beat > w[0].beat).count()
    }

    #[test]
    fn one_pulse_a_beat_from_the_sound() {
        // 120 BPM for 8 s: about 16 pulses (the first second or so settles).
        let l = follow(8.0, None, |t| song(t, 0.5));
        let n = pulses(&l);
        assert!((13..=17).contains(&n), "{n} pulses");
        assert!(l.last().unwrap().energy > 0.5);
    }

    #[test]
    fn grid_beats_keep_the_tempo_and_the_flash_limit() {
        // 180 BPM is faster than the flash limit allows: every other beat pulses.
        let l = follow(6.0, Some(60.0 / 180.0), |t| song(t, 60.0 / 180.0));
        let n = pulses(&l);
        assert!((8..=10).contains(&n), "{n} pulses");
        // At 120 BPM every beat pulses.
        let l = follow(6.0, Some(0.5), |t| song(t, 0.5));
        assert!((11..=13).contains(&pulses(&l)));
    }

    #[test]
    fn silence_is_calm() {
        let l = follow(3.0, Some(0.5), |_| 0.0);
        assert!(
            l.iter()
                .all(|l| l.beat == 0.0 && l.energy == 0.0 && l.bass == 0.0)
        );
    }
}
