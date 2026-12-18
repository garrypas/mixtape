//! The project: sources, two tracks of clips, and automation lanes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::automation::{Lane, LaneRange};
use crate::mixer::{ColorFx, CrossfaderCurve, EqBand, EqMode, EqSettings, db_to_gain, fader_pos};
use crate::plugins::PluginSlot;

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

/// Length of the fade-in and fade-out an export can have (seconds).
pub const EXPORT_FADE_SECS: f64 = 15.0;

/// Highest level of the vinyl crackle and tape hiss settings (0 is off).
pub const MAX_EFFECT_LEVEL: u8 = 5;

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
    /// Vinyl crackle added to the clip: 0 (off) to [`MAX_EFFECT_LEVEL`].
    #[serde(default)]
    pub vinyl_crackle: u8,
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
    /// The channel's Color knob, which controls the selected [`ColorFx`] (Filter by default).
    Filter,
}

impl TrackParam {
    pub fn label(self) -> &'static str {
        match self {
            TrackParam::Volume => "Volume",
            TrackParam::Eq(b) => b.label(),
            TrackParam::Filter => "Color",
        }
    }
}

/// Addresses any automation lane in the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LaneRef {
    Track(usize, TrackParam),
    Crossfader,
    MasterVolume,
    /// Which effect every channel's Color knob controls (stepped: one of [`ColorFx::ALL`]).
    ColorFx,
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

fn color_fx_lane() -> Lane {
    Lane::new(LaneRange::COLOR_FX)
}

/// The Color FX lane, or the single effect saved by earlier versions (as a point at 0).
fn color_fx_from_either<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Lane, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Lane(Lane),
        Fixed(ColorFx),
    }
    Ok(match Either::deserialize(d)? {
        Either::Lane(l) => l,
        Either::Fixed(fx) => {
            let mut l = color_fx_lane();
            if fx != ColorFx::default() {
                l.set_point(0.0, fx.lane_value());
            }
            l
        }
    })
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

/// Everything that undo/redo covers (except the view settings `lane_heights` and
/// `open_lanes`, which undo leaves alone). Sources live outside this (see [`crate::Editor`])
/// because analysis results are not user edits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub tracks: [Track; 2],
    pub crossfader: Lane,
    pub master_volume: Lane,
    pub eq_mode: EqMode,
    pub crossfader_curve: CrossfaderCurve,
    /// Which effect every channel's Color knob controls, over time ([`LaneRange::COLOR_FX`]).
    /// Projects saved when it was a single choice load it as one point at the start.
    #[serde(default = "color_fx_lane", deserialize_with = "color_fx_from_either")]
    pub color_fx: Lane,
    /// Tape hiss added to the whole mix: 0 (off) to [`MAX_EFFECT_LEVEL`].
    #[serde(default)]
    pub tape_hiss: u8,
    /// Plugins on the master channel, in processing order (at most
    /// [`crate::MAX_PLUGIN_SLOTS`]). The mix passes through them before the master volume
    /// (pre-fader, like the inserts on Logic's Stereo Out); with none, it goes straight on.
    #[serde(default)]
    pub master_plugins: Vec<PluginSlot>,
    /// Export with the master output faded in over the first [`EXPORT_FADE_SECS`] of the range
    /// and out over the last. Remembered for the next export; not an undo step.
    #[serde(default)]
    pub export_fades: bool,
    /// View setting, not an edit: kept as it is by undo and redo.
    #[serde(default)]
    pub lane_heights: LaneHeights,
    /// Lanes in a folding row (master volume, Color FX) that are unfolded. View setting,
    /// like `lane_heights`. Missing (older projects): all folded.
    #[serde(default)]
    pub open_lanes: Vec<LaneRef>,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            tracks: [Track::default(), Track::default()],
            crossfader: Lane::new(LaneRange::CROSSFADER),
            master_volume: Lane::new(LaneRange::VOLUME),
            eq_mode: EqMode::default(),
            crossfader_curve: CrossfaderCurve::default(),
            color_fx: color_fx_lane(),
            tape_hiss: 0,
            master_plugins: Vec::new(),
            export_fades: false,
            lane_heights: LaneHeights::default(),
            open_lanes: Vec::new(),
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
            LaneRef::ColorFx => &self.color_fx,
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
    ///
    /// Also makes a project from an untrusted file safe to use: each lane gets its fixed range
    /// (a range read from the file could make clamping panic), points are put in time order,
    /// and gain and effect levels are clamped. See also [`Project::validate`].
    pub fn normalise(&mut self) {
        for t in &mut self.tracks {
            for l in &mut t.eq {
                l.range = LaneRange::EQ;
            }
            t.fader.range = LaneRange::FADER;
            t.filter.range = LaneRange::FILTER;
            if let Some(old) = t.legacy_volume.take() {
                t.fader = fader_lane();
                for p in &old.points {
                    let pos = fader_pos(db_to_gain(p.value, LaneRange::VOLUME.min));
                    t.fader.set_point(p.time, pos);
                }
            }
            t.gain_db = LaneRange::VOLUME.clamp(t.gain_db);
            for c in &mut t.clips {
                c.vinyl_crackle = c.vinyl_crackle.min(MAX_EFFECT_LEVEL);
            }
        }
        self.crossfader.range = LaneRange::CROSSFADER;
        self.master_volume.range = LaneRange::VOLUME;
        self.color_fx.range = LaneRange::COLOR_FX;
        self.tape_hiss = self.tape_hiss.min(MAX_EFFECT_LEVEL);
        fn track_lanes(t: &mut Track) -> [&mut Lane; 6] {
            let [e0, e1, e2, e3] = &mut t.eq;
            [&mut t.fader, &mut t.filter, e0, e1, e2, e3]
        }
        let [a, b] = &mut self.tracks;
        for lane in track_lanes(a).into_iter().chain(track_lanes(b)).chain([
            &mut self.crossfader,
            &mut self.master_volume,
            &mut self.color_fx,
        ]) {
            lane.points.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
    }

    /// Check a project read from a file (which may have been edited by hand, or crafted)
    /// before it's used: values the editor would never produce are refused, so they can't
    /// make playback misbehave. JSON can't hold NaN or infinity, so only ranges are checked.
    pub fn validate<'a>(
        &self,
        sources: impl IntoIterator<Item = &'a Source>,
    ) -> Result<(), String> {
        /// Longest file or timeline position accepted (a week, in seconds).
        const MAX_SECS: f64 = 7.0 * 24.0 * 3600.0;
        const MAX_BPM: f64 = 1000.0;
        let bad = |what: &str| Err(format!("it has an invalid {what}"));
        let time_ok = |t: f64| (0.0..=MAX_SECS).contains(&t);
        let bpm_ok = |b: Option<f64>| b.is_none_or(|b| b > 0.0 && b <= MAX_BPM);
        let mut ids = std::collections::HashMap::new();
        for s in sources {
            if !(1..=768_000).contains(&s.sample_rate) || !(1..=64).contains(&s.channels) {
                return bad("audio format");
            }
            if !time_ok(s.duration) || !bpm_ok(s.detected_bpm) {
                return bad("source file length or tempo");
            }
            ids.insert(s.id, s);
        }
        if self.master_plugins.len() > crate::MAX_PLUGIN_SLOTS {
            return bad("number of plugins");
        }
        let (lo, hi) = LOUDNESS_RANGE_DB;
        for c in self.tracks.iter().flat_map(|t| &t.clips) {
            let Some(src) = ids.get(&c.source) else {
                return bad("clip (its source file isn't listed)");
            };
            if !(time_ok(c.source_start) && time_ok(c.source_end) && time_ok(c.timeline_start))
                || c.source_start >= c.source_end
            {
                return bad("clip position");
            }
            if !bpm_ok(c.bpm_override) || !bpm_ok(c.target_bpm) || c.speed(src) > MAX_BPM {
                return bad("clip tempo");
            }
            if !(lo - 1.0..=hi + 1.0).contains(&c.loudness_db) {
                return bad("clip loudness");
            }
        }
        Ok(())
    }

    /// Whether a lane in a folding row is unfolded.
    pub fn lane_open(&self, lane: LaneRef) -> bool {
        self.open_lanes.contains(&lane)
    }

    /// The effect the Color knobs control at `time`.
    pub fn color_fx_at(&self, time: f64) -> ColorFx {
        ColorFx::from_lane(self.color_fx.value_at(time))
    }

    pub fn lane_mut(&mut self, r: LaneRef) -> &mut Lane {
        match r {
            LaneRef::Track(t, TrackParam::Volume) => &mut self.tracks[t].fader,
            LaneRef::Track(t, TrackParam::Eq(b)) => &mut self.tracks[t].eq[b.index()],
            LaneRef::Track(t, TrackParam::Filter) => &mut self.tracks[t].filter,
            LaneRef::Crossfader => &mut self.crossfader,
            LaneRef::MasterVolume => &mut self.master_volume,
            LaneRef::ColorFx => &mut self.color_fx,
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
    fn single_color_fx_from_earlier_versions_loads_as_a_lane() {
        let mut v = serde_json::to_value(Project::default()).unwrap();
        v["color_fx"] = serde_json::json!("Sweep");
        let p: Project = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(p.color_fx_at(0.0), ColorFx::Sweep);
        assert_eq!(p.color_fx_at(100.0), ColorFx::Sweep);
        v.as_object_mut().unwrap().remove("color_fx");
        let p: Project = serde_json::from_value(v).unwrap();
        assert_eq!(p.color_fx_at(0.0), ColorFx::Filter);
        // And the lane round-trips.
        let mut p = Project::default();
        p.color_fx.set_point(2.0, 0.0);
        let back: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back.color_fx_at(3.0), ColorFx::DubEcho);
    }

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
