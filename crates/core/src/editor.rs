//! The only way to change a project. Enforces editing rules and records undo history.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use crate::TIME_EPSILON;
use crate::automation::LaneRange;
use crate::mixer::{CrossfaderCurve, EqBand, EqMode};
use crate::plugins::{MAX_PLUGIN_SLOTS, PluginRef, PluginSlot, SlotId};
use crate::project::{
    Clip, ClipId, DEFAULT_LOUDNESS_DB, LOUDNESS_RANGE_DB, LaneRef, MAX_EFFECT_LEVEL, Oversampling,
    Project, Source, SourceId, TrackParam,
};

/// Shortest clip a trim or split may leave behind (seconds).
pub const MIN_CLIP_LEN: f64 = 0.01;

#[derive(Clone, Debug, PartialEq)]
pub enum EditError {
    /// The edit would make a clip overlap another clip on the same track.
    Overlap,
    UnknownClip,
    UnknownSource,
    /// A trim or split would leave a clip shorter than [`MIN_CLIP_LEN`].
    TooShort,
    /// The split point is not inside the clip.
    OutsideClip,
    InvalidBpm,
    InvalidLoudness,
    /// All [`MAX_PLUGIN_SLOTS`] master plugin slots are in use.
    PluginSlotsFull,
    UnknownPluginSlot,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EditError::Overlap => {
                "There isn't room: this would overlap another clip on the same track."
            }
            EditError::UnknownClip => "That clip no longer exists.",
            EditError::UnknownSource => "That source file is not in the project.",
            EditError::TooShort => "That would make the clip too short.",
            EditError::OutsideClip => "The cursor is not inside the clip.",
            EditError::InvalidBpm => "Enter a tempo greater than 0 BPM.",
            EditError::InvalidLoudness => "Enter a loudness between −60 and 0 dB RMS.",
            EditError::PluginSlotsFull => "All 16 master plugin slots are in use.",
            EditError::UnknownPluginSlot => "That plugin slot no longer exists.",
        })
    }
}

impl std::error::Error for EditError {}

pub type Sources = BTreeMap<SourceId, Source>;

#[derive(Default)]
pub struct Editor {
    project: Project,
    /// Not part of undo: sources are only ever added, and analysis results aren't user edits.
    sources: Sources,
    undo: Vec<Project>,
    redo: Vec<Project>,
    next_id: u64,
    /// `Some(pushed)` while a gesture (e.g. a drag) is open. The whole gesture is one undo step.
    gesture: Option<bool>,
    /// Bumped on every change to the project or sources, so readers can tell when to refresh.
    revision: u64,
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start from a saved project. Undo history starts empty.
    pub fn from_parts(project: Project, sources: impl IntoIterator<Item = Source>) -> Self {
        let sources: Sources = sources.into_iter().map(|s| (s.id, s)).collect();
        let max_clip = project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.id.0)
            .max()
            .unwrap_or(0);
        let max_source = sources.keys().map(|s| s.0).max().unwrap_or(0);
        let max_slot = project
            .master_plugins
            .iter()
            .map(|s| s.id.0)
            .max()
            .unwrap_or(0);
        // Every clip must point at a known source.
        let mut project = project;
        for t in &mut project.tracks {
            t.clips.retain(|c| sources.contains_key(&c.source));
            t.clips
                .sort_by(|a, b| a.timeline_start.total_cmp(&b.timeline_start));
        }
        Editor {
            project,
            sources,
            next_id: max_clip.max(max_source).max(max_slot),
            ..Default::default()
        }
    }

    /// Changes whenever the project or a source changes (including undo and redo).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    pub fn source(&self, id: SourceId) -> Option<&Source> {
        self.sources.get(&id)
    }

    /// The source a clip plays.
    pub fn clip_source(&self, clip: &Clip) -> &Source {
        &self.sources[&clip.source]
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    // ---- Sources (not undoable) ----

    pub fn add_source(
        &mut self,
        path: PathBuf,
        duration: f64,
        sample_rate: u32,
        channels: u16,
    ) -> SourceId {
        let id = SourceId(self.next_id());
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.revision += 1;
        self.sources.insert(
            id,
            Source {
                id,
                path,
                name,
                duration,
                sample_rate,
                channels,
                detected_bpm: None,
                downbeat: None,
                rms_db: None,
            },
        );
        id
    }

    pub fn set_downbeat(&mut self, id: SourceId, downbeat: Option<f64>) {
        if let Some(s) = self.sources.get_mut(&id) {
            s.downbeat = downbeat;
            self.revision += 1;
        }
    }

    /// Record the source's measured loudness (RMS dBFS).
    pub fn set_rms(&mut self, id: SourceId, rms_db: Option<f64>) {
        if let Some(s) = self.sources.get_mut(&id) {
            s.rms_db = rms_db;
            self.revision += 1;
        }
    }

    pub fn set_detected_bpm(&mut self, id: SourceId, bpm: Option<f64>) {
        if let Some(s) = self.sources.get_mut(&id) {
            s.detected_bpm = bpm;
            self.revision += 1;
        }
    }

    // ---- Undo / redo ----

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.end_gesture();
        if let Some(mut p) = self.undo.pop() {
            self.keep_view_and_plugin_states(&mut p);
            self.redo.push(std::mem::replace(&mut self.project, p));
            self.revision += 1;
        }
    }

    pub fn redo(&mut self) {
        self.end_gesture();
        if let Some(mut p) = self.redo.pop() {
            self.keep_view_and_plugin_states(&mut p);
            self.undo.push(std::mem::replace(&mut self.project, p));
            self.revision += 1;
        }
    }

    /// What undo and redo leave alone: view settings, the export fade choice, and the
    /// settings of plugins that are in both versions (those live in the running plugin, which
    /// undo doesn't touch).
    fn keep_view_and_plugin_states(&self, p: &mut Project) {
        p.lane_heights = self.project.lane_heights.clone();
        p.open_lanes = self.project.open_lanes.clone();
        p.export_fades = self.project.export_fades;
        for slot in &mut p.master_plugins {
            if let Some(now) = self.project.master_plugins.iter().find(|s| s.id == slot.id) {
                slot.state = now.state.clone();
            }
        }
    }

    /// Start a gesture: every edit until [`Editor::end_gesture`] becomes one undo step.
    pub fn begin_gesture(&mut self) {
        self.gesture = Some(false);
    }

    pub fn end_gesture(&mut self) {
        self.gesture = None;
    }

    /// Apply `f` to a copy of the project; keep it only if `f` succeeds.
    fn edit<T>(
        &mut self,
        f: impl FnOnce(&mut Project, &Sources) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let mut next = self.project.clone();
        let out = f(&mut next, &self.sources)?;
        if next != self.project {
            let push = match &mut self.gesture {
                Some(pushed) => !std::mem::replace(pushed, true),
                None => true,
            };
            let prev = std::mem::replace(&mut self.project, next);
            if push {
                self.undo.push(prev);
            }
            self.redo.clear();
            self.revision += 1;
        }
        Ok(out)
    }

    // ---- Overlap rules ----

    /// Would a clip spanning `start..end` fit on `track`, ignoring clip `ignore`?
    pub fn fits(&self, track: usize, start: f64, end: f64, ignore: Option<ClipId>) -> bool {
        fits(&self.project, &self.sources, track, start, end, ignore)
    }

    pub fn clip_end(&self, clip: &Clip) -> f64 {
        clip.timeline_end(self.clip_source(clip))
    }

    // ---- Clip edits ----

    pub fn add_clip(
        &mut self,
        track: usize,
        source: SourceId,
        timeline_start: f64,
    ) -> Result<ClipId, EditError> {
        let src = self.sources.get(&source).ok_or(EditError::UnknownSource)?;
        let duration = src.duration;
        let id = ClipId(self.next_id());
        self.edit(|p, s| {
            let clip = Clip {
                id,
                source,
                source_start: 0.0,
                source_end: duration,
                timeline_start: timeline_start.max(0.0),
                bpm_override: None,
                target_bpm: None,
                preserve_key: false,
                oversampling: Oversampling::default(),
                loudness_db: DEFAULT_LOUDNESS_DB,
                vinyl_crackle: 0,
            };
            insert_clip(p, s, track, clip)?;
            Ok(id)
        })
    }

    pub fn move_clip(
        &mut self,
        id: ClipId,
        track: usize,
        timeline_start: f64,
    ) -> Result<(), EditError> {
        self.edit(|p, s| {
            let mut clip = take_clip(p, id)?;
            clip.timeline_start = timeline_start.max(0.0);
            insert_clip(p, s, track, clip)
        })
    }

    /// Move several clips at once, as one undo step: each `(id, track, timeline_start)`.
    /// Clips in the group may move into each other's old places; the whole move is refused
    /// if any clip would overlap another.
    pub fn move_clips(&mut self, moves: &[(ClipId, usize, f64)]) -> Result<(), EditError> {
        self.edit(|p, s| apply_moves(p, s, moves))
    }

    /// Would [`Editor::move_clips`] succeed?
    pub fn can_move_clips(&self, moves: &[(ClipId, usize, f64)]) -> bool {
        apply_moves(&mut self.project.clone(), &self.sources, moves).is_ok()
    }

    /// Is there automation under the clips [`Editor::move_clips_with_automation`] would move
    /// with them?
    pub fn automation_under(&self, moves: &[(ClipId, usize, f64)]) -> bool {
        automation_moves(&self.project, &self.sources, moves)
            .iter()
            .any(|m| !self.project.lane(m.from).points_in(m.t0, m.t1).is_empty())
    }

    /// Like [`Editor::move_clips`], also moving the automation under the clips, as one undo
    /// step. On each moved clip's track, the track's lanes between the start of its first
    /// moved clip and the end of its last move with them (to the new track if the clips change
    /// track); the shared lanes (crossfader, master volume, Color FX) do the same over the
    /// span of all the moved clips. Automation outside those ranges stays where it is.
    /// The moves must all shift by the same time, and clips from one track to the same track.
    pub fn move_clips_with_automation(
        &mut self,
        moves: &[(ClipId, usize, f64)],
    ) -> Result<(), EditError> {
        self.edit(|p, s| {
            let plan = automation_moves(p, s, moves);
            apply_moves(p, s, moves)?;
            let blocks: Vec<_> = plan
                .iter()
                .map(|m| p.lane_mut(m.from).lift(m.t0, m.t1))
                .collect();
            for (m, b) in plan.iter().zip(blocks) {
                if let Some(b) = b {
                    p.lane_mut(m.to).place(m.t0 + m.shift, &b);
                }
            }
            Ok(())
        })
    }

    pub fn delete_clip(&mut self, id: ClipId) -> Result<(), EditError> {
        self.edit(|p, _| take_clip(p, id).map(|_| ()))
    }

    /// Delete several clips as one undo step.
    pub fn delete_clips(&mut self, ids: &[ClipId]) -> Result<(), EditError> {
        self.edit(|p, _| ids.iter().try_for_each(|&id| take_clip(p, id).map(|_| ())))
    }

    /// Set the part of the source file a clip plays. The audio stays where it is on the
    /// timeline, so trimming the start moves the clip's start along with it.
    pub fn trim_clip(
        &mut self,
        id: ClipId,
        source_start: f64,
        source_end: f64,
    ) -> Result<(), EditError> {
        self.edit(|p, s| {
            let (track, _) = p.find_clip(id).ok_or(EditError::UnknownClip)?;
            let mut clip = take_clip(p, id)?;
            let src = &s[&clip.source];
            let new_start = source_start.clamp(0.0, src.duration);
            let new_end = source_end.clamp(0.0, src.duration);
            if new_end - new_start < MIN_CLIP_LEN {
                return Err(EditError::TooShort);
            }
            let speed = clip.speed(src);
            clip.timeline_start += (new_start - clip.source_start) / speed;
            if clip.timeline_start < -TIME_EPSILON {
                return Err(EditError::Overlap);
            }
            clip.timeline_start = clip.timeline_start.max(0.0);
            clip.source_start = new_start;
            clip.source_end = new_end;
            insert_clip(p, s, track, clip)
        })
    }

    /// Split a clip at timeline time `t`. Returns the id of the new (right-hand) clip.
    pub fn split_clip(&mut self, id: ClipId, t: f64) -> Result<ClipId, EditError> {
        let new_id = ClipId(self.next_id());
        self.edit(|p, s| {
            let (track, idx) = p.find_clip(id).ok_or(EditError::UnknownClip)?;
            let clip = &p.tracks[track].clips[idx];
            let src = &s[&clip.source];
            if t <= clip.timeline_start || t >= clip.timeline_end(src) {
                return Err(EditError::OutsideClip);
            }
            let cut = clip.source_time_at(src, t);
            if cut - clip.source_start < MIN_CLIP_LEN || clip.source_end - cut < MIN_CLIP_LEN {
                return Err(EditError::TooShort);
            }
            let mut right = clip.clone();
            right.id = new_id;
            right.source_start = cut;
            right.timeline_start = t;
            p.tracks[track].clips[idx].source_end = cut;
            p.tracks[track].clips.insert(idx + 1, right);
            Ok(new_id)
        })
    }

    /// Set (or clear) a clip's target tempo. Blocked if the new length would overlap.
    pub fn set_target_bpm(&mut self, id: ClipId, bpm: Option<f64>) -> Result<(), EditError> {
        check_bpm(bpm)?;
        self.update_clip(id, |c| c.target_bpm = bpm)
    }

    /// Set (or clear) the BPM override. Blocked if the new length would overlap.
    pub fn set_bpm_override(&mut self, id: ClipId, bpm: Option<f64>) -> Result<(), EditError> {
        check_bpm(bpm)?;
        self.update_clip(id, |c| c.bpm_override = bpm)
    }

    /// Set the loudness (RMS dBFS) a clip plays at.
    pub fn set_loudness(&mut self, id: ClipId, db: f64) -> Result<(), EditError> {
        let (lo, hi) = LOUDNESS_RANGE_DB;
        if !(db.is_finite() && (lo..=hi).contains(&db)) {
            return Err(EditError::InvalidLoudness);
        }
        self.update_clip(id, |c| c.loudness_db = db)
    }

    pub fn set_preserve_key(&mut self, id: ClipId, on: bool) -> Result<(), EditError> {
        self.update_clip(id, |c| c.preserve_key = on)
    }

    pub fn set_oversampling(&mut self, id: ClipId, o: Oversampling) -> Result<(), EditError> {
        self.update_clip(id, |c| c.oversampling = o)
    }

    /// Set a clip's vinyl crackle level, 0 (off) to [`MAX_EFFECT_LEVEL`] (higher is capped).
    pub fn set_vinyl_crackle(&mut self, id: ClipId, level: u8) -> Result<(), EditError> {
        self.update_clip(id, |c| c.vinyl_crackle = level.min(MAX_EFFECT_LEVEL))
    }

    fn update_clip(&mut self, id: ClipId, f: impl FnOnce(&mut Clip)) -> Result<(), EditError> {
        self.edit(|p, s| {
            let (track, _) = p.find_clip(id).ok_or(EditError::UnknownClip)?;
            let mut clip = take_clip(p, id)?;
            f(&mut clip);
            insert_clip(p, s, track, clip)
        })
    }

    /// Point clips at a replacement source file (added with [`Editor::add_source`]).
    /// With `only`, just that clip changes; otherwise every clip using `old` does ("Replace all").
    ///
    /// Clips are shortened to fit a shorter file, and removed if nothing of them is left.
    /// Fails, changing nothing, if a clip would then overlap the next clip on its track.
    /// Undoable. Returns how many clips were removed.
    pub fn replace_source(
        &mut self,
        old: SourceId,
        new: SourceId,
        only: Option<ClipId>,
    ) -> Result<usize, EditError> {
        let duration = self
            .sources
            .get(&new)
            .ok_or(EditError::UnknownSource)?
            .duration;
        self.edit(|p, s| {
            let mut taken = Vec::new();
            for (t, track) in p.tracks.iter_mut().enumerate() {
                let (hit, keep): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut track.clips)
                    .into_iter()
                    .partition(|c| c.source == old && only.is_none_or(|id| c.id == id));
                track.clips = keep;
                taken.extend(hit.into_iter().map(|c| (t, c)));
            }
            if taken.is_empty() {
                return Err(EditError::UnknownClip);
            }
            let mut removed = 0;
            for (t, mut clip) in taken {
                clip.source = new;
                clip.source_end = clip.source_end.min(duration);
                if clip.source_end - clip.source_start < MIN_CLIP_LEN {
                    removed += 1;
                    continue;
                }
                insert_clip(p, s, t, clip)?;
            }
            Ok(removed)
        })
    }

    // ---- Mixer settings ----

    pub fn set_eq_mode(&mut self, mode: EqMode) {
        let _ = self.edit(|p, _| {
            p.eq_mode = mode;
            Ok(())
        });
    }

    /// Set the project's tape hiss level, 0 (off) to [`MAX_EFFECT_LEVEL`] (higher is capped).
    pub fn set_tape_hiss(&mut self, level: u8) {
        let _ = self.edit(|p, _| {
            p.tape_hiss = level.min(MAX_EFFECT_LEVEL);
            Ok(())
        });
    }

    pub fn set_crossfader_curve(&mut self, curve: CrossfaderCurve) {
        let _ = self.edit(|p, _| {
            p.crossfader_curve = curve;
            Ok(())
        });
    }

    /// Set a channel's gain (trim), in dB, clamped to [`LaneRange::VOLUME`].
    pub fn set_gain(&mut self, track: usize, db: f64) {
        let _ = self.edit(|p, _| {
            p.tracks[track].gain_db = LaneRange::VOLUME.clamp(db);
            Ok(())
        });
    }

    /// Set an automation lane's display height. A view setting: saved with the project, but
    /// not an undo step.
    pub fn set_lane_height(&mut self, lane: LaneRef, height: f32) {
        if self.project.lane_heights.get(lane) != Some(height) {
            self.project.lane_heights.set(lane, height);
            self.revision += 1;
        }
    }

    /// Fold or unfold a lane's row. A view setting: saved with the project, but not an undo
    /// step.
    pub fn set_lane_open(&mut self, lane: LaneRef, open: bool) {
        if self.project.lane_open(lane) != open {
            if open {
                self.project.open_lanes.push(lane);
            } else {
                self.project.open_lanes.retain(|l| *l != lane);
            }
            self.revision += 1;
        }
    }

    /// Whether exports fade in and out. Saved with the project, but not an undo step.
    pub fn set_export_fades(&mut self, on: bool) {
        if self.project.export_fades != on {
            self.project.export_fades = on;
            self.revision += 1;
        }
    }

    // ---- Master plugins ----

    /// Insert a plugin into the master chain at `index` (clamped to the end), with saved
    /// settings `state` (empty for the plugin's defaults).
    pub fn insert_plugin(
        &mut self,
        index: usize,
        plugin: PluginRef,
        state: Vec<u8>,
    ) -> Result<SlotId, EditError> {
        if self.project.master_plugins.len() >= MAX_PLUGIN_SLOTS {
            return Err(EditError::PluginSlotsFull);
        }
        let id = SlotId(self.next_id());
        self.edit(|p, _| {
            let i = index.min(p.master_plugins.len());
            let slot = PluginSlot {
                id,
                plugin,
                bypass: false,
                state,
            };
            p.master_plugins.insert(i, slot);
            Ok(id)
        })
    }

    pub fn remove_plugin(&mut self, slot: SlotId) -> Result<(), EditError> {
        self.edit(|p, _| {
            let i = plugin_index(p, slot)?;
            p.master_plugins.remove(i);
            Ok(())
        })
    }

    /// Move a plugin to position `to` in the chain (clamped to the end).
    pub fn move_plugin(&mut self, slot: SlotId, to: usize) -> Result<(), EditError> {
        self.edit(|p, _| {
            let i = plugin_index(p, slot)?;
            let s = p.master_plugins.remove(i);
            let to = to.min(p.master_plugins.len());
            p.master_plugins.insert(to, s);
            Ok(())
        })
    }

    pub fn set_plugin_bypass(&mut self, slot: SlotId, bypass: bool) -> Result<(), EditError> {
        self.edit(|p, _| {
            plugin_slot(p, slot)?.bypass = bypass;
            Ok(())
        })
    }

    /// Record a plugin's current settings, read from the running plugin. Not an undo step
    /// (changes made in a plugin's own window aren't undoable here), but it's saved with the
    /// project, so it marks the project as changed.
    pub fn set_plugin_state(&mut self, slot: SlotId, state: Vec<u8>) {
        if let Some(s) = self
            .project
            .master_plugins
            .iter_mut()
            .find(|s| s.id == slot)
            && s.state != state
        {
            s.state = state;
            self.revision += 1;
        }
    }

    // ---- Automation ----

    /// Insert a point (or update the one at `time`). Returns its index.
    pub fn set_lane_point(&mut self, lane: LaneRef, time: f64, value: f64) -> usize {
        self.edit(|p, _| Ok(p.lane_mut(lane).set_point(time, value)))
            .unwrap_or(0)
    }

    pub fn move_lane_point(&mut self, lane: LaneRef, index: usize, time: f64, value: f64) {
        let _ = self.edit(|p, _| {
            p.lane_mut(lane).move_point(index, time, value);
            Ok(())
        });
    }

    pub fn remove_lane_point(&mut self, lane: LaneRef, index: usize) {
        let _ = self.edit(|p, _| {
            p.lane_mut(lane).remove_point(index);
            Ok(())
        });
    }

    /// Remove every point of `lane` between `t0` and `t1` (inclusive) as one undo step.
    pub fn remove_lane_points(&mut self, lane: LaneRef, t0: f64, t1: f64) -> usize {
        self.edit(|p, _| Ok(p.lane_mut(lane).remove_range(t0, t1)))
            .unwrap_or(0)
    }
}

fn check_bpm(bpm: Option<f64>) -> Result<(), EditError> {
    match bpm {
        Some(b) if !(b.is_finite() && b > 0.0) => Err(EditError::InvalidBpm),
        _ => Ok(()),
    }
}

fn fits(
    p: &Project,
    s: &Sources,
    track: usize,
    start: f64,
    end: f64,
    ignore: Option<ClipId>,
) -> bool {
    start >= -TIME_EPSILON
        && p.tracks[track]
            .clips
            .iter()
            .filter(|c| Some(c.id) != ignore)
            .all(|c| {
                let (cs, ce) = (c.timeline_start, c.timeline_end(&s[&c.source]));
                end <= cs + TIME_EPSILON || start >= ce - TIME_EPSILON
            })
}

fn take_clip(p: &mut Project, id: ClipId) -> Result<Clip, EditError> {
    let (t, i) = p.find_clip(id).ok_or(EditError::UnknownClip)?;
    Ok(p.tracks[t].clips.remove(i))
}

fn plugin_index(p: &Project, slot: SlotId) -> Result<usize, EditError> {
    p.master_plugins
        .iter()
        .position(|s| s.id == slot)
        .ok_or(EditError::UnknownPluginSlot)
}

fn plugin_slot(p: &mut Project, slot: SlotId) -> Result<&mut PluginSlot, EditError> {
    let i = plugin_index(p, slot)?;
    Ok(&mut p.master_plugins[i])
}

fn apply_moves(
    p: &mut Project,
    s: &Sources,
    moves: &[(ClipId, usize, f64)],
) -> Result<(), EditError> {
    let mut taken = Vec::with_capacity(moves.len());
    for &(id, track, start) in moves {
        if track >= p.tracks.len() {
            return Err(EditError::UnknownClip);
        }
        let mut clip = take_clip(p, id)?;
        clip.timeline_start = start.max(0.0);
        taken.push((track, clip));
    }
    taken
        .into_iter()
        .try_for_each(|(track, clip)| insert_clip(p, s, track, clip))
}

/// A range of one lane's automation that moves with a group of clips.
struct LaneMove {
    from: LaneRef,
    t0: f64,
    t1: f64,
    to: LaneRef,
    shift: f64,
}

fn track_params() -> impl Iterator<Item = TrackParam> {
    [TrackParam::Volume, TrackParam::Filter]
        .into_iter()
        .chain(EqBand::ALL.map(TrackParam::Eq))
}

/// The automation that moves with `moves` (see [`Editor::move_clips_with_automation`]).
fn automation_moves(p: &Project, s: &Sources, moves: &[(ClipId, usize, f64)]) -> Vec<LaneMove> {
    // Per source track: (span start, span end, destination track, shift).
    let mut tracks: BTreeMap<usize, (f64, f64, usize, f64)> = BTreeMap::new();
    for &(id, to, start) in moves {
        let Some((tr, i)) = p.find_clip(id) else {
            continue;
        };
        let c = &p.tracks[tr].clips[i];
        let (a, b) = (c.timeline_start, c.timeline_end(&s[&c.source]));
        let e = tracks.entry(tr).or_insert((a, b, to, start.max(0.0) - a));
        e.0 = e.0.min(a);
        e.1 = e.1.max(b);
    }
    let mut out = Vec::new();
    for (&tr, &(t0, t1, to, shift)) in &tracks {
        if shift.abs() < TIME_EPSILON && to == tr {
            continue;
        }
        for param in track_params() {
            out.push(LaneMove {
                from: LaneRef::Track(tr, param),
                t0,
                t1,
                to: LaneRef::Track(to, param),
                shift,
            });
        }
    }
    let span = tracks
        .values()
        .fold(None, |acc: Option<(f64, f64, f64)>, &(a, b, _, sh)| {
            Some(acc.map_or((a, b, sh), |(x, y, sh)| (x.min(a), y.max(b), sh)))
        });
    if let Some((t0, t1, shift)) = span.filter(|s| s.2.abs() >= TIME_EPSILON) {
        for lane in [LaneRef::Crossfader, LaneRef::MasterVolume, LaneRef::ColorFx] {
            out.push(LaneMove {
                from: lane,
                t0,
                t1,
                to: lane,
                shift,
            });
        }
    }
    out
}

/// Insert keeping the track sorted, or fail if it would overlap.
fn insert_clip(p: &mut Project, s: &Sources, track: usize, clip: Clip) -> Result<(), EditError> {
    let end = clip.timeline_end(&s[&clip.source]);
    if !fits(p, s, track, clip.timeline_start, end, None) {
        return Err(EditError::Overlap);
    }
    let clips = &mut p.tracks[track].clips;
    let i = clips.partition_point(|c| c.timeline_start < clip.timeline_start);
    clips.insert(i, clip);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_fades_are_remembered_but_not_undone() {
        let mut e = Editor::new();
        assert!(!e.project().export_fades);
        e.set_gain(0, -3.0);
        let r = e.revision();
        e.set_export_fades(true);
        assert!(e.revision() > r); // the project has unsaved changes
        e.undo();
        assert!(e.project().export_fades);
        let json = serde_json::to_string(e.project()).unwrap();
        let back: Project = serde_json::from_str(&json).unwrap();
        assert!(back.export_fades);
    }

    #[test]
    fn lane_heights_are_not_undone() {
        let mut e = Editor::new();
        e.set_gain(0, -3.0);
        e.set_lane_height(LaneRef::Crossfader, 90.0);
        e.set_lane_open(LaneRef::MasterVolume, true);
        e.undo();
        assert!(e.project().lane_open(LaneRef::MasterVolume));
        assert_eq!(e.project().tracks[0].gain_db, 0.0);
        assert_eq!(
            e.project().lane_heights.get(LaneRef::Crossfader),
            Some(90.0)
        );
        e.redo();
        assert_eq!(e.project().tracks[0].gain_db, -3.0);
        assert_eq!(
            e.project().lane_heights.get(LaneRef::Crossfader),
            Some(90.0)
        );
    }

    fn plugin(name: &str) -> PluginRef {
        PluginRef {
            format: crate::PluginFormat::Vst3,
            id: format!("{name:0>32}"),
            name: name.into(),
            vendor: "Test".into(),
        }
    }

    #[test]
    fn master_plugins_insert_move_remove_and_undo() {
        let mut e = Editor::new();
        let a = e.insert_plugin(0, plugin("A"), vec![1]).unwrap();
        let b = e.insert_plugin(9, plugin("B"), vec![]).unwrap();
        let names = |e: &Editor| -> Vec<String> {
            e.project()
                .master_plugins
                .iter()
                .map(|s| s.plugin.name.clone())
                .collect()
        };
        assert_eq!(names(&e), ["A", "B"]);
        e.move_plugin(b, 0).unwrap();
        assert_eq!(names(&e), ["B", "A"]);
        e.set_plugin_bypass(a, true).unwrap();
        // Settings from the running plugin aren't undo steps, and undo keeps them.
        e.set_plugin_state(a, vec![7, 7]);
        e.undo(); // bypass
        assert!(!e.project().master_plugins[1].bypass);
        assert_eq!(e.project().master_plugins[1].state, [7, 7]);
        e.remove_plugin(a).unwrap();
        assert_eq!(names(&e), ["B"]);
        e.undo();
        assert_eq!(e.project().master_plugins[1].state, [7, 7]);
        e.remove_plugin(b).unwrap();
        assert_eq!(names(&e), ["A"]);
        assert_eq!(e.remove_plugin(b), Err(EditError::UnknownPluginSlot));
    }

    #[test]
    fn at_most_sixteen_master_plugins() {
        let mut e = Editor::new();
        for i in 0..MAX_PLUGIN_SLOTS {
            e.insert_plugin(i, plugin("X"), vec![]).unwrap();
        }
        assert_eq!(
            e.insert_plugin(0, plugin("Y"), vec![]),
            Err(EditError::PluginSlotsFull)
        );
        // Ids carry on from a loaded project's.
        let p = e.project().clone();
        let mut e = Editor::from_parts(p, []);
        let id = e.insert_plugin(0, plugin("Z"), vec![]);
        assert_eq!(id, Err(EditError::PluginSlotsFull));
        let last = e.project().master_plugins.last().unwrap().id;
        e.remove_plugin(last).unwrap();
        let id = e.insert_plugin(0, plugin("Z"), vec![]).unwrap();
        assert!(
            e.project()
                .master_plugins
                .iter()
                .filter(|s| s.id == id)
                .count()
                == 1
        );
        assert!(id.0 > last.0);
    }

    fn editor_with_source(dur: f64) -> (Editor, SourceId) {
        let mut e = Editor::new();
        let s = e.add_source("song.wav".into(), dur, 44100, 2);
        (e, s)
    }

    #[test]
    fn automation_moves_with_clips() {
        let (mut e, s) = editor_with_source(5.0);
        let a = e.add_clip(0, s, 5.0).unwrap();
        let vol = LaneRef::Track(0, TrackParam::Volume);
        let moves = [(a, 0, 20.0)];
        e.set_lane_point(vol, 1.0, 5.0);
        assert!(!e.automation_under(&moves));
        e.set_lane_point(vol, 7.0, 2.0);
        e.set_lane_point(LaneRef::Crossfader, 12.0, 0.5);
        e.set_lane_point(LaneRef::MasterVolume, 8.0, -6.0);
        assert!(e.automation_under(&moves));
        e.move_clips_with_automation(&moves).unwrap();
        let p = e.project();
        assert_eq!(p.clip(a).unwrap().timeline_start, 20.0);
        assert_eq!(p.lane(vol).value_at(22.0), 2.0);
        assert_eq!(p.lane(vol).value_at(1.0), 5.0); // outside the clip: unchanged
        assert_eq!(p.lane(LaneRef::MasterVolume).value_at(23.0), -6.0);
        assert_eq!(p.lane(LaneRef::Crossfader).points.len(), 1); // outside the range
        e.undo();
        assert_eq!(e.project().lane(vol).points.len(), 2);
    }

    #[test]
    fn track_automation_follows_clips_to_the_other_track() {
        let (mut e, s) = editor_with_source(5.0);
        let a = e.add_clip(0, s, 5.0).unwrap();
        let eq = |t| LaneRef::Track(t, TrackParam::Eq(EqBand::Mid));
        e.set_lane_point(eq(0), 7.0, -12.0);
        let moves = [(a, 1, 5.0)];
        assert!(e.automation_under(&moves));
        e.move_clips_with_automation(&moves).unwrap();
        assert_eq!(e.project().lane(eq(1)).value_at(7.0), -12.0);
        assert_eq!(e.project().lane(eq(1)).value_at(20.0), 0.0);
        // The old track keeps its value outside the range (a lone point holds everywhere).
        assert_eq!(e.project().lane(eq(0)).value_at(20.0), -12.0);
    }

    #[test]
    fn loudness_defaults_and_sets_gain() {
        let (mut e, s) = editor_with_source(10.0);
        let c = e.add_clip(0, s, 0.0).unwrap();
        let clip = e.project().clip(c).unwrap().clone();
        assert_eq!(clip.loudness_db, DEFAULT_LOUDNESS_DB);
        assert_eq!(clip.gain_db(e.source(s).unwrap()), 0.0); // not measured yet
        e.set_rms(s, Some(-8.0));
        assert_eq!(clip.gain_db(e.source(s).unwrap()), -8.0);
        e.set_loudness(c, -10.0).unwrap();
        let clip = e.project().clip(c).unwrap();
        assert_eq!(clip.gain_db(e.source(s).unwrap()), -2.0);
        assert_eq!(e.set_loudness(c, 3.0), Err(EditError::InvalidLoudness));
        e.undo();
        assert_eq!(
            e.project().clip(c).unwrap().loudness_db,
            DEFAULT_LOUDNESS_DB
        );
    }

    #[test]
    fn rejects_overlap_on_same_track_only() {
        let (mut e, s) = editor_with_source(10.0);
        e.add_clip(0, s, 0.0).unwrap();
        assert_eq!(e.add_clip(0, s, 5.0), Err(EditError::Overlap));
        assert!(e.add_clip(0, s, 10.0).is_ok());
        assert!(e.add_clip(1, s, 5.0).is_ok());
    }

    #[test]
    fn tempo_change_blocked_when_it_would_overlap() {
        let (mut e, s) = editor_with_source(10.0);
        e.set_detected_bpm(s, Some(120.0));
        let a = e.add_clip(0, s, 0.0).unwrap();
        e.add_clip(0, s, 10.0).unwrap();
        // Slower = longer = overlap.
        assert_eq!(e.set_target_bpm(a, Some(100.0)), Err(EditError::Overlap));
        // Faster = shorter = fine.
        e.set_target_bpm(a, Some(150.0)).unwrap();
        assert!((e.clip_end(e.project().clip(a).unwrap()) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn split_then_undo_redo() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 2.0).unwrap();
        let b = e.split_clip(a, 6.0).unwrap();
        let clips = &e.project().tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].source_end, 4.0);
        assert_eq!(e.project().clip(b).unwrap().source_start, 4.0);
        e.undo();
        assert_eq!(e.project().tracks[0].clips.len(), 1);
        e.redo();
        assert_eq!(e.project().tracks[0].clips.len(), 2);
    }

    #[test]
    fn trim_start_keeps_audio_in_place() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 5.0).unwrap();
        e.trim_clip(a, 2.0, 8.0).unwrap();
        let c = e.project().clip(a).unwrap();
        assert_eq!(c.timeline_start, 7.0);
        assert_eq!(e.clip_end(c), 13.0);
    }

    #[test]
    fn move_clips_moves_a_group_as_one_step() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        let b = e.add_clip(0, s, 10.0).unwrap();
        let c = e.add_clip(1, s, 5.0).unwrap();
        // Shift right by 10 s: `a` moves into `b`'s old place, which is fine.
        let moves = [(a, 0, 10.0), (b, 0, 20.0), (c, 1, 15.0)];
        assert!(e.can_move_clips(&moves));
        e.move_clips(&moves).unwrap();
        assert_eq!(e.project().clip(a).unwrap().timeline_start, 10.0);
        assert_eq!(e.project().clip(c).unwrap().timeline_start, 15.0);
        e.undo();
        assert_eq!(e.project().clip(b).unwrap().timeline_start, 10.0);
        assert_eq!(e.project().clip(c).unwrap().timeline_start, 5.0);
    }

    #[test]
    fn move_clips_refuses_overlap() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        e.add_clip(0, s, 30.0).unwrap();
        let c = e.add_clip(1, s, 0.0).unwrap();
        let moves = [(a, 0, 25.0), (c, 1, 25.0)];
        assert!(!e.can_move_clips(&moves));
        assert_eq!(e.move_clips(&moves), Err(EditError::Overlap));
        assert_eq!(e.project().clip(a).unwrap().timeline_start, 0.0);
    }

    #[test]
    fn delete_clips_is_one_undo_step() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        let b = e.add_clip(1, s, 0.0).unwrap();
        e.delete_clips(&[a, b]).unwrap();
        assert!(e.project().clip(a).is_none() && e.project().clip(b).is_none());
        e.undo();
        assert!(e.project().clip(a).is_some() && e.project().clip(b).is_some());
    }

    #[test]
    fn gesture_is_one_undo_step() {
        let (mut e, _) = editor_with_source(1.0);
        e.begin_gesture();
        let i = e.set_lane_point(LaneRef::Crossfader, 1.0, 0.5);
        e.move_lane_point(LaneRef::Crossfader, i, 2.0, -0.5);
        e.end_gesture();
        e.undo();
        assert!(e.project().crossfader.points.is_empty());
        assert!(!e.can_undo());
    }

    #[test]
    fn replace_all_shortens_removes_and_undoes() {
        let (mut e, s) = editor_with_source(300.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        e.trim_clip(a, 0.0, 200.0).unwrap(); // plays 0:00–3:20
        let b = e.add_clip(1, s, 0.0).unwrap();
        e.trim_clip(b, 240.0, 300.0).unwrap(); // plays 4:00–5:00
        let short = e.add_source("moved.wav".into(), 180.0, 44100, 2);
        assert_eq!(e.replace_source(s, short, None), Ok(1));
        assert_eq!(e.project().tracks[1].clips.len(), 0);
        let c = e.project().clip(a).unwrap();
        assert_eq!((c.source, c.source_end), (short, 180.0));
        e.undo();
        assert_eq!(e.project().clip(a).unwrap().source, s);
        assert_eq!(e.project().tracks[1].clips.len(), 1);
    }

    #[test]
    fn replace_blocked_by_overlap() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        e.trim_clip(a, 0.0, 5.0).unwrap();
        e.add_clip(0, s, 5.0).unwrap();
        // Same length, but the new file's detected tempo makes the clip play slower and longer.
        let slow = e.add_source("other.wav".into(), 10.0, 44100, 2);
        e.set_detected_bpm(slow, Some(100.0));
        e.set_target_bpm(a, Some(80.0)).unwrap(); // no base BPM yet: speed stays 1
        assert_eq!(e.replace_source(s, slow, Some(a)), Err(EditError::Overlap));
        assert_eq!(e.project().clip(a).unwrap().source, s);
    }

    #[test]
    fn from_parts_keeps_ids_unique() {
        let (mut e, s) = editor_with_source(10.0);
        let a = e.add_clip(0, s, 0.0).unwrap();
        let src: Vec<_> = e.sources().values().cloned().collect();
        let mut e2 = Editor::from_parts(e.project().clone(), src);
        assert!(!e2.can_undo());
        let b = e2.add_clip(1, s, 0.0).unwrap();
        assert_ne!(a, b);
    }
}
