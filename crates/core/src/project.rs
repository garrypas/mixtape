//! The project: sources, two tracks of clips, and automation lanes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::automation::{Lane, LaneRange};
use crate::mixer::{CrossfaderCurve, EqBand, EqMode, EqSettings, db_to_gain, fader_pos};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClipId(pub u64);

/// A source audio file. Read-only: the app never modifies the file itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: SourceId,
    pub path: PathBuf,
    pub name: String,
    /// Length in seconds.
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u16,
    /// Measured on import. `None` until analysis finishes (or if it failed).
    pub detected_bpm: Option<f64>,
    /// Time in the file (seconds) of the first beat that starts a bar, measured with the BPM.
    /// Approximate; used to draw the beat grid.
    #[serde(default)]
    pub downbeat: Option<f64>,
    /// The file's own loudness: RMS level of the whole file in dBFS, measured on import.
    /// `None` until analysis finishes (or if the file is silent).
    #[serde(default)]
    pub rms_db: Option<f64>,
}

/// Loudness (RMS dBFS) every clip is brought to by default, so tracks play at roughly equal loudness.
pub const DEFAULT_LOUDNESS_DB: f64 = -16.0;

/// Range of loudness a clip can be set to (RMS dBFS).
pub const LOUDNESS_RANGE_DB: (f64, f64) = (-60.0, 0.0);

fn default_loudness() -> f64 {
    DEFAULT_LOUDNESS_DB
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Oversampling {
    #[default]
    X1,
    X2,
    X4,
}

impl Oversampling {
    pub const ALL: [Oversampling; 3] = [Oversampling::X1, Oversampling::X2, Oversampling::X4];

    pub fn label(self) -> &'static str {
        match self {
            Oversampling::X1 => "1x",
            Oversampling::X2 => "2x",
            Oversampling::X4 => "4x",
        }
    }
}

/// Play `source` from `source_start` to `source_end` (seconds within the file),
/// starting at `timeline_start` on the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub source: SourceId,
    pub source_start: f64,
    pub source_end: f64,
    pub timeline_start: f64,
    /// User's override of the detected BPM. Used instead of it when set.
    pub bpm_override: Option<f64>,
    /// Target tempo. `None` = play at original speed.
    pub target_bpm: Option<f64>,
    pub preserve_key: bool,
    pub oversampling: Oversampling,
    /// Loudness (RMS dBFS) the clip plays at. The gain that gets it there is applied
    /// transparently, before the mixer: volume 0 dB means "at this loudness".
    #[serde(default = "default_loudness")]
    pub loudness_db: f64,
}

impl Clip {
    /// The BPM tempo changes are based on: override, else detected.
    pub fn base_bpm(&self, source: &Source) -> Option<f64> {
        self.bpm_override.or(source.detected_bpm)
    }

    /// Playback speed relative to the source (2.0 = twice as fast).
    pub fn speed(&self, source: &Source) -> f64 {
        match (self.base_bpm(source), self.target_bpm) {
            (Some(base), Some(target)) if base > 0.0 && target > 0.0 => target / base,
            _ => 1.0,
        }
    }

    /// Gain (dB) that brings the source's own loudness to the clip's. 0 until it's measured.
    pub fn gain_db(&self, source: &Source) -> f64 {
        source.rms_db.map_or(0.0, |rms| self.loudness_db - rms)
    }

    pub fn source_len(&self) -> f64 {
        self.source_end - self.source_start
    }

    pub fn timeline_len(&self, source: &Source) -> f64 {
        self.source_len() / self.speed(source)
    }

    pub fn timeline_end(&self, source: &Source) -> f64 {
        self.timeline_start + self.timeline_len(source)
    }

    /// Position in the source file (seconds) that plays at timeline time `t`.
    pub fn source_time_at(&self, source: &Source, t: f64) -> f64 {
        self.source_start + (t - self.timeline_start) * self.speed(source)
    }
}

/// Which per-track parameter a lane controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackParam {
    /// The channel's volume fader (0..=10).
    Volume,
    Eq(EqBand),
    /// The channel's low/high-pass filter knob.
    Filter,
}

impl TrackParam {
    pub fn label(self) -> &'static str {
        match self {
            TrackParam::Volume => "Volume",
            TrackParam::Eq(b) => b.label(),
            TrackParam::Filter => "Filter",
        }
    }
}

/// Addresses any automation lane in the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LaneRef {
    Track(usize, TrackParam),
    Crossfader,
    MasterVolume,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Sorted by `timeline_start`; never overlapping.
    pub clips: Vec<Clip>,
    /// Channel gain (trim) in dB, within [`LaneRange::VOLUME`]. Not automated.
    #[serde(default)]
    pub gain_db: f64,
    /// Volume fader automation, 0..=10 ([`LaneRange::FADER`]).
    #[serde(default = "fader_lane")]
    pub fader: Lane,
    /// Indexed by [`EqBand::index`].
    pub eq: [Lane; 4],
    /// Low/high-pass filter knob. Missing in projects saved before it existed.
    #[serde(default = "filter_lane")]
    pub filter: Lane,
    /// Volume automation in dB, from projects saved before the channel had separate gain and
    /// fader. Converted to fader automation by [`Project::normalise`]; never saved.
    #[serde(default, rename = "volume", skip_serializing)]
    pub legacy_volume: Option<Lane>,
}

fn filter_lane() -> Lane {
    Lane::new(LaneRange::FILTER)
}

fn fader_lane() -> Lane {
    Lane::new(LaneRange::FADER)
}

impl Default for Track {
    fn default() -> Self {
        Track {
            clips: Vec::new(),
            gain_db: 0.0,
            fader: fader_lane(),
            eq: std::array::from_fn(|_| Lane::new(LaneRange::EQ)),
            filter: filter_lane(),
            legacy_volume: None,
        }
    }
}

/// Display heights (pixels) of automation lanes the user has resized, saved with the project.
/// Lanes not listed use their default height.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LaneHeights(Vec<(LaneRef, f32)>);

impl LaneHeights {
    pub fn get(&self, lane: LaneRef) -> Option<f32> {
        self.0.iter().find(|(l, _)| *l == lane).map(|(_, h)| *h)
    }

    pub fn set(&mut self, lane: LaneRef, height: f32) {
        match self.0.iter_mut().find(|(l, _)| *l == lane) {
            Some(e) => e.1 = height,
            None => self.0.push((lane, height)),
        }
    }
}

/// Everything that undo/redo covers (except `lane_heights`, which undo leaves alone). Sources live outside this (see [`crate::Editor`])
/// because analysis results are not user edits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub tracks: [Track; 2],
    pub crossfader: Lane,
    pub master_volume: Lane,
    pub eq_mode: EqMode,
    pub crossfader_curve: CrossfaderCurve,
    /// View setting, not an edit: kept as it is by undo and redo.
    #[serde(default)]
    pub lane_heights: LaneHeights,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            tracks: [Track::default(), Track::default()],
            crossfader: Lane::new(LaneRange::CROSSFADER),
            master_volume: Lane::new(LaneRange::VOLUME),
            eq_mode: EqMode::default(),
            crossfader_curve: CrossfaderCurve::default(),
            lane_heights: LaneHeights::default(),
        }
    }
}

impl Project {
    pub fn lane(&self, r: LaneRef) -> &Lane {
        match r {
            LaneRef::Track(t, TrackParam::Volume) => &self.tracks[t].fader,
            LaneRef::Track(t, TrackParam::Eq(b)) => &self.tracks[t].eq[b.index()],
            LaneRef::Track(t, TrackParam::Filter) => &self.tracks[t].filter,
            LaneRef::Crossfader => &self.crossfader,
            LaneRef::MasterVolume => &self.master_volume,
        }
    }

    /// The range `r` uses: EQ lanes take theirs from the EQ settings (values outside it are
    /// kept, and clamped when played); other lanes use their own.
    pub fn lane_range(&self, r: LaneRef, eq: &EqSettings) -> LaneRange {
        match r {
            LaneRef::Track(_, TrackParam::Eq(b)) => eq.range(self.eq_mode, b),
            _ => self.lane(r).range,
        }
    }

    /// The value of `r` at `time`, clamped to [`Project::lane_range`].
    pub fn lane_value(&self, r: LaneRef, eq: &EqSettings, time: f64) -> f64 {
        self.lane_range(r, eq).clamp(self.lane(r).value_at(time))
    }

    /// Bring a loaded project up to date: EQ lanes saved with an older, narrower range get the
    /// current widest one, so points can use the full range the EQ settings allow; and old
    /// volume automation (dB) becomes fader automation (boosts above 0 dB are capped).
    pub fn normalise(&mut self) {
        for t in &mut self.tracks {
            for l in &mut t.eq {
                l.range = LaneRange::EQ;
            }
            if let Some(old) = t.legacy_volume.take() {
                t.fader = fader_lane();
                for p in &old.points {
                    let pos = fader_pos(db_to_gain(p.value, LaneRange::VOLUME.min));
                    t.fader.set_point(p.time, pos);
                }
            }
        }
    }

    pub fn lane_mut(&mut self, r: LaneRef) -> &mut Lane {
        match r {
            LaneRef::Track(t, TrackParam::Volume) => &mut self.tracks[t].fader,
            LaneRef::Track(t, TrackParam::Eq(b)) => &mut self.tracks[t].eq[b.index()],
            LaneRef::Track(t, TrackParam::Filter) => &mut self.tracks[t].filter,
            LaneRef::Crossfader => &mut self.crossfader,
            LaneRef::MasterVolume => &mut self.master_volume,
        }
    }

    /// (track index, position in that track's clip list).
    pub fn find_clip(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(t, tr)| tr.clips.iter().position(|c| c.id == id).map(|i| (t, i)))
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.find_clip(id).map(|(t, i)| &self.tracks[t].clips[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_volume_automation_becomes_fader_automation() {
        let json = r#"{"clips":[],"volume":{"range":{"min":-60.0,"max":9.0,"default":0.0,"snap_zero":true},
            "points":[{"time":1.0,"value":0.0},{"time":2.0,"value":-12.0},{"time":3.0,"value":-60.0}]},
            "eq":[] }"#;
        let mut v: serde_json::Value = serde_json::from_str(json).unwrap();
        v["eq"] = serde_json::to_value(Track::default().eq).unwrap();
        let mut p = Project::default();
        p.tracks[0] = serde_json::from_value(v).unwrap();
        p.normalise();
        let f = &p.tracks[0].fader;
        assert!(p.tracks[0].legacy_volume.is_none());
        assert_eq!(f.range, LaneRange::FADER);
        assert_eq!(f.points[0].value, 10.0);
        assert!((f.points[1].value - 5.0).abs() < 0.03);
        assert_eq!(f.points[2].value, 0.0);
        let saved = serde_json::to_string(&p.tracks[0]).unwrap();
        assert!(!saved.contains("\"volume\""));
    }

    #[test]
    fn eq_lanes_use_the_eq_settings_range() {
        let mut p = Project::default();
        let lane = LaneRef::Track(0, TrackParam::Eq(EqBand::Low));
        // A project saved when EQ lanes were ±24 dB gets the widest range on load.
        p.lane_mut(lane).range.min = -24.0;
        p.normalise();
        p.lane_mut(lane).set_point(0.0, -40.0);
        assert_eq!(p.lane(lane).points[0].value, -40.0);
        // It plays at the settings' limit, and the point is kept.
        let mut eq = EqSettings::default();
        assert_eq!(p.lane_value(lane, &eq, 0.0), -24.0);
        eq.four_band[0].min_db = -50.0;
        assert_eq!(p.lane_value(lane, &eq, 0.0), -40.0);
        assert_eq!(p.lane_range(lane, &eq).min, -50.0);
    }
}
