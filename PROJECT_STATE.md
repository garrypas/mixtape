# Project state

Last updated: 2026-12-07. Requirements are in [AGENTS.md](AGENTS.md); this file records how far the build has got.

## Summary

A UI prototype is built, so the layout and interactions can be iterated on. Editing works end to end in memory. There is no audio output, export or saving yet.

- Workspace builds with no warnings.
- 13 unit tests pass (`cargo test --workspace`).
- Toolchain: Rust 1.100 (installed with rustup), egui/eframe 0.38, Symphonia 0.6.

## Crates

| Crate | State |
|---|---|
| `core` (`dj-core`) | Done for the prototype: project model, clips, automation lanes, EQ mode, crossfader curves, overlap rules, undo/redo. |
| `io` (`dj-io`) | Decoding, waveform summaries and BPM detection done. Export and project save/load not started. |
| `engine` (`dj-engine`) | Meter behaviour and a preview level estimate only. No audio thread, playback or DSP. |
| `ui` (`dj-ui`) | Prototype UI done (see below). |

## Working

**Import**
- Drag MP3, FLAC, WAV, AIFF or M4A files onto Track 1 or Track 2. A drop that would overlap a clip is refused with an alert.
- Each file is decoded on a background thread to build its waveform and detect its BPM. All five formats tested with a generated 126 BPM file; detection gave 126.0 for each.

**Timeline**
- Ruler, cursor and playhead.
- Clips drawn as stereo waveforms (peak with RMS inside, like Audacity).
- Move clips by their top bar, within or between tracks. A green or red outline shows whether the drop fits.
- Trim by dragging clip edges. Split at the cursor (S). Delete (Delete/Backspace).
- Zoom with ⌘/Ctrl+scroll, pinch, ⌘1/⌘3 or the toolbar. Scroll to pan.

**Automation and mixer**
- Each track shows all its lanes: Volume, Low, Low-mid, Mid, Treble. Low-mid is hidden in 3-band mode. Falls back to one lane per track with a menu when the window is too short.
- Lane colours, the same on both tracks: Volume white, Low blue, Low-mid purple, Mid green, Treble yellow. Crossfader pink.
- Crossfader and master volume lanes.
- Click a lane to add a point, drag to move, right-click to delete.
- Mixer panel: EQ and volume knobs per track, master volume knob, crossfader. Changing one writes an automation point at the cursor.
- Knobs, fader and lane points snap to 0 dB or centre like a detent. Double-click resets.
- EQ mode (4-band/3-band) and crossfader curve (Smooth, Linear, Sharp cut) selectable.

**Clip inspector**
- Detected BPM, BPM override (clearable), target BPM (clearable).
- Preserve key checkbox and 1x/2x/4x resampling quality.
- A tempo change that would overlap the next clip is blocked with an alert.

**Other**
- Undo/redo for all edits. A drag is one undo step.
- Play moves the playhead. The meter shows levels estimated from the waveforms, track volume, crossfader and master volume. EQ isn't applied to the estimate.
- Level meter styled after Audacity: dB scale to −60, peak bar with RMS inside, 3-second peak hold, clip indicator, 30 updates per second.

## Not built yet

- Audio playback (audio thread and output device).
- DSP: resampling with oversampling, time-stretching for Preserve key, EQ filters, true sample-accurate metering.
- Export (FLAC/WAV/AIFF natively; MP3/M4A via FFmpeg) and the export dialog. The toolbar button is disabled.
- Project save/load. The toolbar button is disabled.
- Missing source file handling (refresh, choose replacement, replace all).
- Research of the Allen & Heath and DJM-750MK2 EQ band frequencies, stored as the `dj-mixer-eq` skill.

## Known limitations

- Not yet confirmed whether macOS reports the pointer position during a file drop. If it doesn't, dropped files go to Track 1 at the cursor.
- BPM detection is a simple onset/autocorrelation estimate. It's only been tested on a synthetic beat; real tracks may give half or double tempo (the override covers this).
- The meter's clipping indicator is approximated from waveform summaries (peak above full scale), not 4 consecutive clipped samples. That needs the real audio engine.
- The meter defaults (30 per second, −60 dB, 3-second hold) are believed to match Audacity but weren't confirmed in its manual.
- The UI has no automated tests; it has only been checked by hand.

## Suggested next steps

1. Audio playback in `engine`: decode clips, apply volume, crossfader and master, and drive the real meter.
2. Resampling and time-stretching per clip, then EQ.
3. Project save/load, then missing-file handling.
4. Export.
