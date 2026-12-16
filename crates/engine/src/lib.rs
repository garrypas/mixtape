//! Playback, rendering and metering.
//!
//! [`Renderer`] turns a project [`Snapshot`] into audio: per-clip resampling or time-stretching,
//! per-track EQ and volume, crossfader, master plugins ([`MasterFx`]) and master volume. [`Player`] runs it on a render thread
//! feeding the audio device; export runs the same renderer offline.

mod dsp;
mod master;
mod meter;
mod player;
mod render;
mod source;

pub use master::{MAX_FX_BLOCK, MasterFx};
pub use meter::{
    CLIP_RUN, Levels, METER_HZ, METER_MIN_DB, Meter, MeterChannel, MeterTap, PEAK_HOLD_SECS,
};
pub use player::{Player, output_rate};
pub use render::{Renderer, Snapshot};
pub use source::{AudioSource, SourceOpener};
