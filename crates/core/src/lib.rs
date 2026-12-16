//! Project model, editing rules and undo/redo.
//!
//! No UI, audio-device or file-format code lives here. Every edit goes through [`Editor`].

pub mod automation;
pub mod editor;
pub mod mixer;
pub mod plugins;
pub mod project;

pub use automation::{AutoPoint, Lane, LaneRange};
pub use editor::{EditError, Editor};
pub use mixer::{BandSettings, ColorFx, CrossfaderCurve, EqBand, EqMode, EqSettings, ShelfSlope};
pub use plugins::{MAX_PLUGIN_SLOTS, PluginFormat, PluginRef, PluginSlot, SlotId};
pub use project::{
    Clip, ClipId, DEFAULT_LOUDNESS_DB, EXPORT_FADE_SECS, LOUDNESS_RANGE_DB, LaneHeights, LaneRef,
    MAX_EFFECT_LEVEL, Oversampling, Project, Source, SourceId, Track, TrackParam,
};

/// Two clips closer than this (seconds) are treated as touching, not overlapping.
pub const TIME_EPSILON: f64 = 1e-6;
