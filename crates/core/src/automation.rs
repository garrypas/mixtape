//! Automation lanes: a value over time, linearly interpolated between points.

use serde::{Deserialize, Serialize};

/// One automation point. `time` is timeline seconds; `value` is in the lane's unit
/// (dB for volume and EQ, -1..=1 for the crossfader).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoPoint {
    pub time: f64,
    pub value: f64,
}

/// The value range of a lane and where it rests when it has no points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneRange {
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Values within the snap tolerance of 0 snap to exactly 0 (the "centre notch").
    pub snap_zero: bool,
    /// Only whole numbers between `min` and `max`, and each value holds until the next point
    /// (no ramp between points). Missing in lanes saved before it existed.
    #[serde(default)]
    pub stepped: bool,
}

impl LaneRange {
    /// Track and master volume, in dB. `min` is treated as silence (−∞ dB).
    pub const VOLUME: LaneRange = LaneRange {
        min: -60.0,
        max: 9.0,
        default: 0.0,
        snap_zero: true,
        stepped: false,
    };
    /// Channel volume fader: 0 (silent) to 10 (unity), like a mixer's channel fader
    /// (see [`crate::mixer::fader_gain`]).
    pub const FADER: LaneRange = LaneRange {
        min: 0.0,
        max: 10.0,
        default: 10.0,
        snap_zero: false,
        stepped: false,
    };
    /// EQ band gain, in dB: the widest range the EQ settings allow. The range in use comes
    /// from the settings (see [`crate::mixer::EqSettings::range`]).
    pub const EQ: LaneRange = LaneRange {
        min: crate::mixer::EQ_MAX_CUT_DB,
        max: crate::mixer::EQ_MAX_BOOST_DB,
        default: 0.0,
        snap_zero: true,
        stepped: false,
    };
    /// Crossfader position: −1 = track 1 only, +1 = track 2 only.
    pub const CROSSFADER: LaneRange = LaneRange {
        min: -1.0,
        max: 1.0,
        default: 0.0,
        snap_zero: true,
        stepped: false,
    };

    /// Channel filter knob, in percent: 0 = off, negative = low-pass, positive = high-pass
    /// (see [`crate::mixer::channel_filter`]).
    pub const FILTER: LaneRange = LaneRange {
        min: -100.0,
        max: 100.0,
        default: 0.0,
        snap_zero: true,
        stepped: false,
    };

    /// The Color FX selection: 0..=3 index into [`crate::mixer::ColorFx::ALL`]
    /// (Dub Echo, Sweep, Noise, Filter). Defaults to Filter.
    pub const COLOR_FX: LaneRange = LaneRange {
        min: 0.0,
        max: 3.0,
        default: 3.0,
        snap_zero: false,
        stepped: true,
    };

    /// Clamp into the range; stepped lanes also round to the nearest step.
    pub fn clamp(&self, v: f64) -> f64 {
        let v = v.clamp(self.min, self.max);
        if self.stepped { v.round() } else { v }
    }

    /// Clamp, then snap to 0 if within `tolerance` of it (and the lane snaps).
    pub fn snap(&self, v: f64, tolerance: f64) -> f64 {
        let v = self.clamp(v);
        if self.snap_zero && v.abs() <= tolerance {
            0.0
        } else {
            v
        }
    }

    /// True if `v` means silence (volume and fader lanes only).
    pub fn is_silent(&self, v: f64) -> bool {
        (*self == LaneRange::VOLUME || *self == LaneRange::FADER) && v <= self.min
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub range: LaneRange,
    /// Sorted by time. Times are unique.
    pub points: Vec<AutoPoint>,
}

impl Lane {
    pub fn new(range: LaneRange) -> Self {
        Lane {
            range,
            points: Vec::new(),
        }
    }

    /// Value at `time`: the lane's default if empty, otherwise linear interpolation,
    /// holding the first/last value before/after the points.
    pub fn value_at(&self, time: f64) -> f64 {
        let pts = &self.points;
        match pts.len() {
            0 => self.range.default,
            _ if time <= pts[0].time => pts[0].value,
            _ if time >= pts[pts.len() - 1].time => pts[pts.len() - 1].value,
            _ => {
                let i = pts.partition_point(|p| p.time <= time);
                let (a, b) = (pts[i - 1], pts[i]);
                if self.range.stepped {
                    return a.value;
                }
                let f = (time - a.time) / (b.time - a.time);
                a.value + (b.value - a.value) * f
            }
        }
    }

    /// Insert a point, or replace the value of a point already at `time`. Returns its index.
    pub fn set_point(&mut self, time: f64, value: f64) -> usize {
        let value = self.range.clamp(value);
        let time = time.max(0.0);
        if let Some(i) = self
            .points
            .iter()
            .position(|p| (p.time - time).abs() < 1e-9)
        {
            self.points[i].value = value;
            return i;
        }
        let i = self.points.partition_point(|p| p.time < time);
        self.points.insert(i, AutoPoint { time, value });
        i
    }

    /// Move point `index`, keeping it strictly between its neighbours so order is preserved.
    pub fn move_point(&mut self, index: usize, time: f64, value: f64) {
        if index >= self.points.len() {
            return;
        }
        let lo = if index == 0 {
            0.0
        } else {
            self.points[index - 1].time + 1e-6
        };
        let hi = self
            .points
            .get(index + 1)
            .map_or(f64::INFINITY, |p| p.time - 1e-6);
        let time = time.clamp(lo, hi.max(lo));
        self.points[index] = AutoPoint {
            time,
            value: self.range.clamp(value),
        };
    }

    pub fn remove_point(&mut self, index: usize) {
        if index < self.points.len() {
            self.points.remove(index);
        }
    }

    /// Indices of the points with `t0 <= time <= t1`.
    pub fn points_in(&self, t0: f64, t1: f64) -> std::ops::Range<usize> {
        let a = self.points.partition_point(|p| p.time < t0);
        let b = self.points.partition_point(|p| p.time <= t1);
        a..b.max(a)
    }

    /// Remove every point with `t0 <= time <= t1`; returns how many were removed.
    pub fn remove_range(&mut self, t0: f64, t1: f64) -> usize {
        let r = self.points_in(t0, t1);
        let n = r.len();
        self.points.drain(r);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_points_in_range() {
        let mut l = Lane::new(LaneRange::EQ);
        for t in [1.0, 2.0, 3.0, 4.0] {
            l.set_point(t, 1.0);
        }
        assert_eq!(l.points_in(1.5, 3.0), 1..3);
        assert_eq!(l.points_in(4.5, 5.0).len(), 0);
        assert_eq!(l.remove_range(2.0, 3.0), 2);
        let times: Vec<f64> = l.points.iter().map(|p| p.time).collect();
        assert_eq!(times, vec![1.0, 4.0]);
    }

    #[test]
    fn interpolates_and_holds() {
        let mut l = Lane::new(LaneRange::EQ);
        assert_eq!(l.value_at(5.0), 0.0);
        l.set_point(1.0, -10.0);
        l.set_point(3.0, 10.0);
        assert_eq!(l.value_at(0.0), -10.0);
        assert_eq!(l.value_at(2.0), 0.0);
        assert_eq!(l.value_at(9.0), 10.0);
    }

    #[test]
    fn stepped_lanes_hold_and_round() {
        let mut l = Lane::new(LaneRange::COLOR_FX);
        assert_eq!(l.value_at(5.0), 3.0);
        l.set_point(1.0, 0.4);
        l.set_point(3.0, 1.6);
        assert_eq!(l.points[0].value, 0.0);
        assert_eq!(l.points[1].value, 2.0);
        assert_eq!(l.value_at(0.0), 0.0);
        assert_eq!(l.value_at(2.9), 0.0);
        assert_eq!(l.value_at(3.0), 2.0);
        assert_eq!(l.value_at(9.0), 2.0);
    }

    #[test]
    fn snaps_to_zero() {
        assert_eq!(LaneRange::EQ.snap(0.4, 0.5), 0.0);
        assert_eq!(LaneRange::EQ.snap(-0.6, 0.5), -0.6);
        assert_eq!(LaneRange::EQ.snap(40.0, 0.5), 24.0);
        assert_eq!(LaneRange::CROSSFADER.snap(0.01, 0.05), 0.0);
        assert_eq!(LaneRange::CROSSFADER.snap(0.1, 0.05), 0.1);
    }

    #[test]
    fn move_point_keeps_order() {
        let mut l = Lane::new(LaneRange::EQ);
        l.set_point(1.0, 0.0);
        l.set_point(2.0, 0.0);
        l.move_point(0, 5.0, 3.0);
        assert!(l.points[0].time < l.points[1].time);
    }
}
