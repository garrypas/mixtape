//! Playback, rendering and metering.
//!
//! Not built yet: real-time audio playback and offline rendering. For now this crate holds
//! the output meter's behaviour and a *preview* level estimate, so the UI can show the meter
//! moving while the playhead runs without producing audio.

use dj_core::mixer::db_to_gain;
use dj_core::{Editor, LaneRange, LaneRef, SourceId, TrackParam};

/// Peak-hold time for the meter's recent-peak marker (Audacity: "the last few seconds").
pub const PEAK_HOLD_SECS: f64 = 3.0;
/// Meter refresh rate (Audacity default).
pub const METER_HZ: f64 = 30.0;
/// Bottom of the meter's dB scale.
pub const METER_MIN_DB: f64 = -60.0;

/// One meter channel, in linear amplitude (1.0 = 0 dBFS).
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterChannel {
    pub peak: f32,
    pub rms: f32,
    /// Highest peak in the last [`PEAK_HOLD_SECS`].
    pub hold: f32,
    hold_at: f64,
    /// Stays lit until the next playback starts.
    pub clipped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub channels: [MeterChannel; 2],
}

impl Meter {
    /// Call when playback starts: clears the clip indicators and peak hold.
    pub fn reset(&mut self) {
        *self = Meter::default();
    }

    /// Call when playback stops: bars drop and the peak-hold marker clears.
    /// Clip indicators stay lit.
    pub fn stop(&mut self) {
        for c in &mut self.channels {
            c.peak = 0.0;
            c.rms = 0.0;
            c.hold = 0.0;
        }
    }

    /// Feed one meter update. `now` is a monotonic time in seconds.
    pub fn update(&mut self, levels: [Levels; 2], now: f64) {
        for (c, l) in self.channels.iter_mut().zip(levels) {
            c.peak = l.peak;
            c.rms = l.rms;
            if l.peak >= c.hold || now - c.hold_at > PEAK_HOLD_SECS {
                c.hold = l.peak;
                c.hold_at = now;
            }
            c.clipped |= l.clipped;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Levels {
    pub peak: f32,
    pub rms: f32,
    pub clipped: bool,
}

/// Lets the engine read waveform summaries without depending on how they're stored.
pub trait LevelSource {
    /// (peak, rms) of channel `ch` of `source` between two source times (seconds).
    fn levels(&self, source: SourceId, ch: usize, from: f64, to: f64) -> Option<(f32, f32)>;
}

/// Estimate output levels between timeline times `t0..t1` from waveform summaries, applying
/// track volume, crossfader and master volume. EQ isn't applied (there's no DSP yet), and
/// clipping is approximated as a peak above full scale.
pub fn preview_levels(editor: &Editor, waves: &impl LevelSource, t0: f64, t1: f64) -> [Levels; 2] {
    let p = editor.project();
    let silence = LaneRange::VOLUME.min;
    let mid = (t0 + t1) / 2.0;
    let (xf1, xf2) = p
        .crossfader_curve
        .gains(p.lane(LaneRef::Crossfader).value_at(mid));
    let master = db_to_gain(p.lane(LaneRef::MasterVolume).value_at(mid), silence);

    let mut peak = [0.0f32; 2];
    let mut sum_sq = [0.0f32; 2];
    for (ti, track) in p.tracks.iter().enumerate() {
        let xf = if ti == 0 { xf1 } else { xf2 };
        let vol = db_to_gain(
            p.lane(LaneRef::Track(ti, TrackParam::Volume)).value_at(mid),
            silence,
        );
        let gain = (xf * vol * master) as f32;
        if gain == 0.0 {
            continue;
        }
        for clip in &track.clips {
            let src = editor.clip_source(clip);
            if mid < clip.timeline_start || mid >= clip.timeline_end(src) {
                continue;
            }
            let (s0, s1) = (clip.source_time_at(src, t0), clip.source_time_at(src, t1));
            for ch in 0..2 {
                if let Some((pk, rms)) = waves.levels(clip.source, ch, s0, s1) {
                    peak[ch] += pk * gain;
                    sum_sq[ch] += (rms * gain).powi(2);
                }
            }
        }
    }
    std::array::from_fn(|ch| Levels {
        peak: peak[ch],
        rms: sum_sq[ch].sqrt(),
        clipped: peak[ch] > 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_hold_expires_and_clip_latches() {
        let mut m = Meter::default();
        let l = |p: f32| {
            [Levels {
                peak: p,
                rms: p,
                clipped: p > 1.0,
            }; 2]
        };
        m.update(l(1.2), 0.0);
        m.update(l(0.5), 1.0);
        assert_eq!(m.channels[0].hold, 1.2);
        m.update(l(0.5), 4.0);
        assert_eq!(m.channels[0].hold, 0.5);
        assert!(m.channels[0].clipped);
        m.stop();
        assert!(m.channels[0].clipped);
        m.reset();
        assert!(!m.channels[0].clipped);
    }
}
