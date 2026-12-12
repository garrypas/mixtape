---
name: dj-mixer-eq
description: EQ band frequencies and filter shapes for the app's 4-band (Allen & Heath Xone:92) and 3-band (Pioneer DJM-750MK2) EQ modes, and the Color knob's DJM-750MK2 SOUND COLOR FX (Dub Echo, Sweep, Noise, Filter), with sources and confidence. Use when implementing, tuning or explaining the EQ or Color FX DSP, or EQ mode switching.
---

# DJ mixer EQ reference

Researched 2026-12-07. AGENTS.md always wins: the app's EQ range is −24 dB to +24 dB on every band, whatever the real mixers do.

## 4-band: Allen & Heath Xone:92 MK2 (music channels 1–4)

Source: Allen & Heath Xone:92 MK2 technical specification sheet (mirror: allfordj.ru, `rukovodstvo_polzovatelya_allen_heath_xone_92_mk2.pdf`), "Channel EQ 1-4".

| Band | Frequency | Mixer range | Shape used in the app |
|---|---|---|---|
| HI (Treble) | 2.4 kHz | +6 dB / −∞ (total kill) | High shelf, turnover 2.4 kHz |
| HM (Mid) | 1.8 kHz | +6 / −30 dB | Peaking, centre 1.8 kHz |
| LM (Low-mid) | 320 Hz | +6 / −30 dB | Peaking, centre 320 Hz |
| LO (Low) | 220 Hz | +6 dB / −∞ (total kill) | Low shelf, turnover 220 Hz |

- Confidence: high for the frequencies (manufacturer sheet). The sheet doesn't give slopes or Q; the shelf/peak shapes and Q are engineering choices.
- The Xone:92's mic/return channels use a different EQ (12 kHz, 2.7 kHz, 270 Hz, 60 Hz, ±15 dB). Don't use those.

## 3-band: Pioneer DJM-750MK2

Sources: Pioneer DJ product pages and retailer spec listings (B&H). Pioneer says the 750MK2's EQ curves are "equivalent to those on the DJM-900NXS2".

| Band | Published figure | Mixer range | Shape used in the app |
|---|---|---|---|
| HI (Treble) | 20 kHz (measurement point) | −26 / +6 dB | High shelf, turnover 8 kHz (estimate) |
| MID | 1 kHz | −26 / +6 dB | Peaking, centre 1 kHz |
| LOW | 20 Hz (measurement point) | −26 / +6 dB | Low shelf, turnover 150 Hz (estimate) |

- Confidence: medium for MID (1 kHz is published). Low for the shelf turnovers: Pioneer only publishes the frequency the range is *measured* at (20 Hz, 20 kHz), not the crossover points. A DJM-900NXS2 user reports the LOW knob audibly cuts up to about 150 Hz. Tune HI and LOW by ear if needed.
- The DJM-900NXS2 also has an isolator mode (−∞ to +6 dB). The app doesn't model it.

## Implementation notes

- Filters: RBJ "Audio EQ Cookbook" biquads. Shelves use slope S = 1. Peaking bands use Q = 0.9 (4-band) and Q = 0.7 (3-band).
- At exactly 0 dB a band is bypassed, so an untouched EQ is bit-transparent.
- Switching 4-band → 3-band keeps the low-mid automation but ignores it. The Low, Mid and Treble lanes are reused with the 3-band frequencies.

## Color knob: Pioneer DJM-750MK2 SOUND COLOR FX

Researched 2026-12-12. Source: Pioneer DJ, *DJM-750MK2 Operating Instructions* (DRI1470B), "Using the SOUND COLOR FX function" (p. 11) and "Types of SOUND COLOR FX effects" (p. 14). The PDF was read from a retailer mirror (leisuretec.co.uk, `DJM-750MK2_User_Manual.pdf`); docs.pioneerdj.com now redirects to a dead AlphaTheta link.

How it works on the mixer (high confidence, from the manual):

- The DJM-750MK2 has exactly four SOUND COLOR FX: **DUB ECHO, SWEEP, NOISE, FILTER**. (Other DJMs add SPACE and CRUSH; the 750MK2 doesn't have them.)
- One set of selection buttons chooses the effect for **every channel** ("The same effects are set in [CH1] and [CH4]"). Each channel's [COLOR] knob then applies it to that channel. Centre is off.
- One shared [PARAMETER] knob adjusts the selected effect.
- In the app: `ColorFx` in `dj_core::mixer`. Which one is in use is automation, not a setting: the stepped `LaneRef::ColorFx` lane (`LaneRange::COLOR_FX`, 0..=3 = Dub Echo, Sweep, Noise, Filter; default Filter), read per render block with `Project::color_fx_at`. The DJM has no way to automate this; it's the app's addition. The Color lane (`TrackParam::Filter`, −100..+100 %, labelled "Color") is shared by all four effects. **PARAMETER is not modelled**: each effect uses a fixed setting, the constants in `dj_core::mixer::color`.

The manual's table, verbatim:

| Effect | Description | [COLOR] control | [PARAMETER] control |
|---|---|---|---|
| DUB ECHO | Applies an echo effect, with the sound delayed slightly after the original sound output several times and gradually attenuated. | Counterclockwise: applies the echo effect to the mid-range only. Clockwise: applies the echo effect to the high-range only. | Turning the control to the right increases feedback. |
| SWEEP | Turning the control to the left produces a gate effect, and turning it to the right produces a band pass filter effect. | Counterclockwise: produces a gate effect making the sound tighter, with a reduced sense of volume. Turn to right: steadily decreases the band pass filter bandwidth. | With [COLOR] left, adjusts the gate effect; turn right to tighten the sound. With [COLOR] right, adjusts the centre frequency; turn right to increase it. |
| NOISE | White noise generated inside this unit is mixed in to the sound of the channel via the filter and output. | Counterclockwise: gradually decreases the cut-off frequency of the filter through which the white noise passes. Clockwise: gradually increases it. | Turn to the right to increase white noise volume. (The noise's tone can also be adjusted with the EQ.) |
| FILTER | Outputs sound that has passed through a filter. | Counterclockwise: gradually decreases the low-pass filter's cut-off frequency. Clockwise: gradually increases the high-pass filter's cut-off frequency. | Turn to the right to increase resonance. |

Pioneer publishes no numbers (delay time, frequencies, slopes, levels) for any of them. Everything below is an engineering estimate, to be tuned by ear.

### Dub Echo

| Setting | Value | Confidence |
|---|---|---|
| Delay time | ½ beat of the playing clip's tempo (target BPM, else override, else detected); 120 BPM if none | Low. The manual gives no time. Beat FX on the same mixer sync to BPM, and the 900NXS2 Beat FX delay has a free 1–4000 ms TIME control, but neither is documented for Color FX Dub Echo |
| Feedback | 0.6 per repeat (about −4.4 dB) | Low: PARAMETER's centre position, guessed |
| Mid range (knob left) | Band-pass at 1 kHz, Q 0.7 | Estimate |
| High range (knob right) | High-pass at 3 kHz, 12 dB/octave | Estimate |
| Amount | How far the knob is turned sets how much of the channel is sent to the echo; the dry sound is unchanged | Estimate, from how the effect is used |

- The band filter is inside the feedback loop, so each repeat is filtered again and thins out, as dub echoes do.
- The repeats carry on fading after the knob returns to the centre (dropping the fader or turning back leaves an echo tail); once they're inaudible the effect is bypassed and the channel is bit-exact again.
- If the delay should be ¾ beat (dotted eighth) or 1 beat, change `ECHO_BEATS`.

### Sweep

| Setting | Value | Confidence |
|---|---|---|
| Knob left: gate | A downward expander against the recently peaking level (envelope 0.5 ms attack / 40 ms release; peak falls over about 600 ms). Ratio rises from 1:1 next to the centre to 4:1 fully left | Low: the manual only says "tighter, with a reduced sense of volume" |
| Knob right: band-pass | High-pass then low-pass (12 dB/octave each) around 1 kHz, from 10 octaves wide (just right of centre, effectively open) to ½ octave (fully right), linear in octaves | Low: centre frequency is PARAMETER's, guessed; widths estimated |

### Noise

| Setting | Value | Confidence |
|---|---|---|
| Noise | White, generated in the app (repeatable, so exports match playback), independent left and right | High that it's white noise (manual) |
| Level | −20 dBFS RMS fully turned, fading in from silence as the knob turns away from the centre | Low: PARAMETER sets the level on the mixer; the fade-in is an estimate |
| Knob left | Low-pass (12 dB/octave) on the noise, 20 kHz → 150 Hz, exponential | Estimate |
| Knob right | High-pass (12 dB/octave) on the noise, 20 Hz → 12 kHz, exponential | Estimate |

- Only the noise is filtered; the channel's own sound passes unchanged. The noise is added after the EQ (the app applies Color FX after the EQ), so unlike the DJM the EQ doesn't shape it.

### Filter

Behaviour (Pioneer manuals, DJM-750MK2 / DJM-900NXS2): one knob per channel. Centre is off; turning left lowers a low-pass cutoff, turning right raises a high-pass cutoff. PARAMETER: "Turn to the right to increase resonance" (not modelled).

Pioneer publishes no slope or cutoff range. What the app uses:

| Setting | Value | Confidence |
|---|---|---|
| Slope | 12 dB/octave (2-pole, resonant) | Low: unpublished. The common understanding is that it's a resonant 2-pole filter |
| Resonance | Q = 1.2 (about +1.6 dB at the cutoff) | Low: a Pioneer forum reply says the filter raises some frequencies "by a couple of dB" at default settings |
| Low-pass sweep | 20 kHz (just left of centre) → 40 Hz (fully left), exponential | Estimate |
| High-pass sweep | 20 Hz (just right of centre) → 10 kHz (fully right), exponential | Estimate |

- The knob value is stored as −100..+100 % (`LaneRange::FILTER`); `dj_core::mixer::channel_filter` maps it to a cutoff.
- DSP: a TPT state-variable filter (Simper), with the cutoff interpolated per sample so sweeps and automation don't zipper. Exactly 0 is bypassed (bit-transparent).
- If it should sound steeper, switch to two cascaded stages (24 dB/octave); the constants live in `dj_core::mixer::filter`.
