//! The project: sources, two tracks of clips, and automation lanes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::automation::{Lane, LaneRange};
use crate::mixer::{CrossfaderCurve, EqBand, EqMode};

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
    pub volume: Lane,
    /// Indexed by [`EqBand::index`].
    pub eq: [Lane; 4],
    /// Low/high-pass filter knob. Missing in projects saved before it existed.
    #[serde(default = "filter_lane")]
    pub filter: Lane,
}

fn filter_lane() -> Lane {
    Lane::new(LaneRange::FILTER)
}

impl Default for Track {
    fn default() -> Self {
        Track {
            clips: Vec::new(),
            volume: Lane::new(LaneRange::VOLUME),
            eq: std::array::from_fn(|_| Lane::new(LaneRange::EQ)),
            filter: filter_lane(),
        }
    }
}

/// Everything that undo/redo covers. Sources live outside this (see [`crate::Editor`])
/// because analysis results are not user edits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub tracks: [Track; 2],
    pub crossfader: Lane,
    pub master_volume: Lane,
    pub eq_mode: EqMode,
    pub crossfader_curve: CrossfaderCurve,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            tracks: [Track::default(), Track::default()],
            crossfader: Lane::new(LaneRange::CROSSFADER),
            master_volume: Lane::new(LaneRange::VOLUME),
            eq_mode: EqMode::default(),
            crossfader_curve: CrossfaderCurve::default(),
        }
    }
}

impl Project {
    pub fn lane(&self, r: LaneRef) -> &Lane {
        match r {
            LaneRef::Track(t, TrackParam::Volume) => &self.tracks[t].volume,
            LaneRef::Track(t, TrackParam::Eq(b)) => &self.tracks[t].eq[b.index()],
            LaneRef::Track(t, TrackParam::Filter) => &self.tracks[t].filter,
            LaneRef::Crossfader => &self.crossfader,
            LaneRef::MasterVolume => &self.master_volume,
        }
    }

    pub fn lane_mut(&mut self, r: LaneRef) -> &mut Lane {
        match r {
            LaneRef::Track(t, TrackParam::Volume) => &mut self.tracks[t].volume,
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
