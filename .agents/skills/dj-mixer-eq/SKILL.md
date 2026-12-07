---
name: dj-mixer-eq
description: EQ band frequencies and filter shapes for the app's 4-band (Allen & Heath Xone:92) and 3-band (Pioneer DJM-750MK2) EQ modes, with sources and confidence. Use when implementing, tuning or explaining the EQ DSP or EQ mode switching.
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

## Filter knob: Pioneer DJM Sound Colour FX "Filter"

Behaviour (Pioneer manuals, DJM-750MK2 / DJM-900NXS2): one knob per channel. Centre is off; turning left lowers a low-pass cutoff, turning right raises a high-pass cutoff. A separate PARAMETER knob sets resonance (not modelled).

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
