---
name: audio-dsp
description: The app's audio DSP choices (resampling, time-stretching, BPM detection, loudness, vinyl crackle, tape hiss, metering), with the algorithms, key constants and where each lives. Use when changing or tuning any of these, before searching the web or reading the DSP code in depth.
---

# Audio DSP reference

What each piece does, why it was chosen, and its key values. The code is the source of truth for exact numbers; update this file when they change. EQ and Color FX are in the `dj-mixer-eq` skill; meter behaviour in `audacity-ui`.

## Signal chain

Per clip: source → time-stretch (Preserve key only) → resampler → loudness gain (`Clip::gain_db`) → vinyl crackle.
Per track: EQ → Color FX → gain (trim) → volume fader → crossfader. Then master plugins (`MasterFx`, latency-compensated; see the `plugin-hosting` skill) → master volume → tape hiss → export fades (export only: `Renderer::set_fades`, gain = x² of the way through each fade, 15 s or half the range).
Playback and export use the same `engine::Renderer` (`crates/engine/src/render.rs`).

## Resampling (`engine/src/dsp/resample.rs`)

- Windowed-sinc, Kaiser window (beta 9). Used for turntable-style tempo changes (speed and pitch together) and sample-rate conversion.
- Oversampling 1x/2x/4x sets kernel length and table density (sharper anti-aliasing, less interpolation error, more CPU).
- Original speed and same rate: samples pass through untouched (bit-exact).

## Time-stretching (`engine/src/dsp/stretch.rs`)

- Phase vocoder with identity phase locking (Laroche & Dolson 1999), via `rustfft`, 4x overlap.
- Only when the clip has Preserve key on; its output then goes through the resampler for the rate change.

## BPM detection (`io/src/bpm.rs`)

- Range 60–200 BPM; estimates below 90 are doubled (taken as half-time).
- Stage 1: autocorrelation of a kick-weighted (one-pole low-passed, 200 Hz) onset-strength envelope, hop 128. The onset comes from energy over a longer triangular window (2 × 8 hops, ~46 ms), minus a 1.5 s local mean. Candidates are scored by the autocorrelation at 1, 2 and 4 beats, weighted equally, times a gentle preference for ~120 BPM. Half/double errors possible, hence the user override.
  - Why the long window (Dec 2026): a sustained sub-bass note's energy ripples at twice its pitch; summed per 2.9 ms hop it aliases into spikes all over the autocorrelation, which outscored the beat (e.g. 177 for a 133 BPM dub, 189 for a 142 BPM track: both 4/3 of the true tempo). Low-passing the onset afterwards doesn't help: the aliasing has already happened. The hop-accurate envelope is still used for refinement and the beat grid.
  - Why the local mean: without it, breakdowns and drops make the autocorrelation flat and positive at every lag.
  - Why equal 1/2/4-beat weights: syncopated (3/4-beat) patterns can match at 1 beat, but not at a 4-beat bar. Checked on 82 library tracks: near-whole-number BPMs rose from 51 to 61 (producers use whole BPMs, so this is a rough proxy for correct). Still wrong on some tracks, e.g. a hard trance track read as 93.3 (2/3 of 140).
- Stage 2: Fourier comb (beat frequency plus harmonics) over the whole track, refining to ~0.005 BPM for beatmatching.
- Beat grid: fold the track at the beat period to find where kicks land; bar starts are where kicks return after a gap.
- CLI check: `cargo run -p dj-io --release --example analyse -- <files...>`.

## Loudness

- Measured on import as RMS dBFS over the whole file (`io/src/decode.rs`, `analyse`).
- Default target −16 dB RMS per clip; clip gain = target − measured RMS. Transparent to the user (it's "full volume").

## Vinyl crackle (`engine/src/dsp/vintage.rs`, per clip, levels 0–5)

Models a well-kept record that's been played a fair bit, not a worn-out one:

- Quiet surface-noise bed, swelling slightly once per revolution (33⅓ rpm = 1.8 s).
- Fine ticks in small clusters (most tiny), dust specks that tick once per revolution until knocked off, rare louder pops (lower and longer).
- Each tick rings through a two-pole resonator (stylus/cartridge), high-passed (no thump), with a different mix per channel (dust sits on one groove wall).
- Per level 1→5: surface −76/−72/−68/−64/−60 dBFS; ticks 3/6/11/18/28 per s; specks 1/1/2/3/4; pops 0.01/0.02/0.04/0.06/0.1 per s.
- Fixed-seed xorshift64* noise, so a render from the same reset is identical. Level 0 leaves the signal untouched.

## Tape hiss (same file, whole mix, levels 0–5)

- White noise tilted to the top end (mostly above ~1.5 kHz), rolled off above ~14 kHz, after master volume.
- RMS per level 1→5: −64/−58/−53/−48/−43 dBFS (calibrated by a unit test).

## Output meter (`engine/src/meter.rs`)

- 30 Hz refresh, −60 dB floor, 3 s peak hold, clip latch after 4 consecutive full-scale samples (Audacity defaults).
- Measured on the audio thread for every sample, so no peak is missed between redraws.

## Real-time rules

- The audio callback (`engine/src/player.rs`) only drains a ring buffer and meters: no locks, no allocation.
- Rendering runs on its own thread. New project snapshots replace the old; unchanged clips keep playing seamlessly.
