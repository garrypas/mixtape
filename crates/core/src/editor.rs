//! The only way to change a project. Enforces editing rules and records undo history.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use crate::TIME_EPSILON;
use crate::mixer::{CrossfaderCurve, EqMode};
use crate::project::{Clip, ClipId, LaneRef, Oversampling, Project, Source, SourceId};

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
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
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
            },
        );
        id
    }

    pub fn set_detected_bpm(&mut self, id: SourceId, bpm: Option<f64>) {
        if let Some(s) = self.sources.get_mut(&id) {
            s.detected_bpm = bpm;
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
        if let Some(p) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.project, p));
        }
    }

    pub fn redo(&mut self) {
        self.end_gesture();
        if let Some(p) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.project, p));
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

    pub fn delete_clip(&mut self, id: ClipId) -> Result<(), EditError> {
        self.edit(|p, _| take_clip(p, id).map(|_| ()))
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

    pub fn set_preserve_key(&mut self, id: ClipId, on: bool) -> Result<(), EditError> {
        self.update_clip(id, |c| c.preserve_key = on)
    }

    pub fn set_oversampling(&mut self, id: ClipId, o: Oversampling) -> Result<(), EditError> {
        self.update_clip(id, |c| c.oversampling = o)
    }

    fn update_clip(&mut self, id: ClipId, f: impl FnOnce(&mut Clip)) -> Result<(), EditError> {
        self.edit(|p, s| {
            let (track, _) = p.find_clip(id).ok_or(EditError::UnknownClip)?;
            let mut clip = take_clip(p, id)?;
            f(&mut clip);
            insert_clip(p, s, track, clip)
        })
    }

    // ---- Mixer settings ----

    pub fn set_eq_mode(&mut self, mode: EqMode) {
        let _ = self.edit(|p, _| {
            p.eq_mode = mode;
            Ok(())
        });
    }

    pub fn set_crossfader_curve(&mut self, curve: CrossfaderCurve) {
        let _ = self.edit(|p, _| {
            p.crossfader_curve = curve;
            Ok(())
        });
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

    fn editor_with_source(dur: f64) -> (Editor, SourceId) {
        let mut e = Editor::new();
        let s = e.add_source("song.wav".into(), dur, 44100, 2);
        (e, s)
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
}
