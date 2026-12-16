//! Effects on the master channel. The engine doesn't load plugins itself (that's the `plugins`
//! crate's job); the app hands the renderer a [`MasterFx`] that runs them.

/// Most frames [`MasterFx::process`] is given at once.
pub const MAX_FX_BLOCK: usize = 128;

/// The master channel's insert effects, run on the mix before the master volume.
pub trait MasterFx: Send {
    /// Whether anything would change the audio. When false (no plugins, or all bypassed) the
    /// mix goes straight past.
    fn active(&self) -> bool;
    /// Delay the effects add, in frames. The renderer compensates, so the output stays lined
    /// up with the timeline.
    fn latency(&self) -> usize;
    /// Process stereo frames in place: at most [`MAX_FX_BLOCK`] at a time.
    fn process(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Forget held audio (delay lines, look-ahead), e.g. after a seek.
    fn reset(&mut self);
}
