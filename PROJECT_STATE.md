# Project state

Last updated: 2026-12-07. Requirements are in [AGENTS.md](AGENTS.md); this file records how far the build has got.

## Summary

Every feature in AGENTS.md is built: editing, real audio playback, DSP, export, save/load and missing-file handling.

- Workspace builds with no warnings (two pre-existing clippy style lints in `timeline.rs`).
- 32 tests pass (`cargo test --workspace`), plus 2 ignored ones (audio device, render speed).
- Toolchain: Rust 1.100, egui/eframe 0.38, Symphonia 0.6, cpal 0.18, rustfft 6, hound 3.5, flacenc 0.5, rfd 0.18.

## Crates

| Crate | State |
|---|---|
| `core` | Project model, editing rules, undo/redo, serde derives, EQ band filter parameters, loading from saved state, undoable source replacement. |
| `engine` | Renderer (resampling, time-stretching, EQ, volume, crossfader, master), real-time `Player`, sample-accurate meter. |
| `io` | Decoding (whole-file analysis and seekable streaming), BPM detection, waveforms, export (WAV, AIFF, FLAC native; MP3, M4A via FFmpeg), FFmpeg detection, project files, settings. |
| `ui` | Full app: timeline, mixer, transport, file menu, export dialog, settings, missing-file controls. |

## Added in this round

**Playback**
- Play from the cursor (Space or ▶), Pause (P or ⏸) keeps the position, Stop (Space or ⏹) returns to where playback started. Clicking the timeline while playing plays from there. Playback stops at the end of the last clip.
- Edits made while playing are heard straight away.
- Meter: measured on the audio thread, every sample. Clip indicator lights after 4 consecutive samples at full scale.

**DSP**
- Resampling: Kaiser-windowed sinc. 1x/2x/4x = 8/16/32 zero crossings, with finer kernel tables. Anti-aliasing cutoff follows the speed.
- Preserve key: phase vocoder (4096-point FFT at 44.1/48 kHz, 4x overlap) with identity phase locking.
- EQ: RBJ shelves and peaks at the frequencies in the `dj-mixer-eq` skill. A band at 0 dB is bypassed.
- Filter knob per channel (silver, after the Pioneer DJM Filter): left = low-pass, right = high-pass, centre = off and bypassed. Resonant 2-pole (12 dB/octave) state-variable filter, automatable like the EQ, with its own lane. Pioneer doesn't publish its slope or cutoff range, so these are estimates (see the `dj-mixer-eq` skill). Older projects load with the filter off.
- Automation editing like Logic Pro: drag in a lane to select a time range (text cursor), Delete removes the points in it as one undo step. Points are added by clicking on the line or double-clicking in the lane.
- Worst case (two tracks, 4x quality, one time-stretched, EQ on) renders at about 69x real time in release.

**Export** (⌘E)
- FLAC 16/24-bit, WAV 16/24/32/32-float, AIFF 16/24/32, at 8–192 kHz. 16- and 24-bit use TPDF dither.
- MP3 (libmp3lame) and M4A (libfdk_aac, aac_at or aac, best available) through FFmpeg, with the sample rates and bitrates those formats allow. Disabled with install instructions if FFmpeg isn't found. FFmpeg is looked for on the PATH and in the Homebrew folders, or at a location set in Settings.
- Whole timeline or a typed time range. Progress bar with Cancel. Writes to a temporary file and renames, so a cancelled export leaves nothing.
- Refuses to write over any of the project's source files.

**Projects**
- New, Open, Save, Save as (⌘N, ⌘O, ⌘S, ⇧⌘S) from the ☰ menu. Asks to save unsaved changes before New, Open or quitting. The window title shows the project name and a • when unsaved.
- A project path can be passed on the command line.

**Missing files**
- Missing clips are drawn red with the missing path, and have ⟳ (check again), Replace… and, when the file is shared by several clips, Replace all… buttons on the clip and in the clip inspector.
- A replacement is analysed first so its tempo is known, then applied. Shorter files shorten clips, or remove clips with nothing left (with a message). A replacement that would overlap is refused. Undo restores the missing state.

**Skill**
- `dj-mixer-eq`: Xone:92 MK2 bands from Allen & Heath's spec sheet; DJM-750MK2 mid from Pioneer's specs, shelf turnovers estimated.

**UI fixes (2026-12-07)**
- The output meter is vertical, under the master volume knob in the mixer.
- Clips trim from either edge at any height (previously only near the top corner).
- Beat grid on clips: a numbered line per bar, plus beat lines when zoomed in. Labels thin out to every 2, 4, 8… bars when zoomed out. Bars count from the first detected bar start in the file, so numbers stay with the music when a clip is trimmed. Beat phase: the low-band energy is folded at the beat period, and the beat is placed where the energy jumps from quiet to loud for about 90 ms (a kick's body), not on the sharpest attack, which in some tracks is the off-beat bass. Bar start: where kicks come back after 4+ quiet beats (the start of the track, drops after breakdowns), with bars assumed to be 4 beats. Checked on 2D – Hymn: the drop at 1:12.19 lands on bar 49 within 6 ms. Projects saved before this change keep their old grid until the track is re-imported.

## Verified

- Unit tests for every DSP stage (resampler accuracy for all three qualities, time-stretch keeps pitch and level, EQ responses, meter clip runs), rendering (placement, bit-exact passthrough, tempo, automation), project round-trip, all native export formats decoded back, MP3/M4A export through FFmpeg, replacement rules.
- End-to-end: WAV, FLAC and MP3 files decoded through the real decoder and renderer land at exactly the right sample after seeking.
- Real output device: playback starts, the position advances and stops cleanly.
- The release app launches and loads a project with one missing file without errors.

## Known limitations

- **Not yet listened to.** Playback and DSP are covered by tests, but nobody has judged the sound by ear: time-stretch quality on real music (transients can soften), EQ feel, the estimated DJM shelf frequencies and the filter's slope and sweep range all need a listening pass.
- The new UI (menus, export dialog, missing-file buttons) has been built and launched but not clicked through by hand.
- FLAC export holds the compressed file in memory until it's written (about 300 MB for an hour at 16-bit).
- AIFF export is limited to 4 GB (about 6 hours at 44.1 kHz/24-bit); the app says so if exceeded.
- File dialogs block the window while open.
- Output goes to the system's default device at its default rate; there's no device picker.
- BPM detection: a coarse autocorrelation estimate, then refined over the whole track with a Fourier comb (beat frequency plus 8 harmonics) to about 0.005 BPM. The onset envelope is low-passed before decimating, so sustained bass ripple can't alias into the comb. On real tracks, the two halves of a track analysed separately agree to within 0.005 BPM. Estimates under 90 BPM are doubled, since half-time is the usual error. Tracks whose tempo really changes (live drums, tempo ramps) aren't modelled. Set `DJ_BPM_DEBUG=1` to print how well the beat grid fits.
- Projects saved before this change keep their old, less precise detected BPMs (saved BPMs aren't re-detected on load). Re-import those files to get the new values.
- File drops: winit reports no pointer position during a drag, so the app reads it from the OS (AppKit on macOS, `GetCursorPos` on Windows). The Windows path hasn't been built or tested on Windows yet.

## Suggested next steps

1. Listen: tempo changes at each quality, Preserve key on real tracks, EQ kills and boosts, crossfader curves.
2. Click through save/load, export (all formats) and missing-file replacement by hand.
3. Test on Windows.
