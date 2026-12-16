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
- Stage 1: autocorrelation of a kick-weighted (one-pole low-passed) onset-strength envelope, hop 128. Half/double errors possible, hence the user override.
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
