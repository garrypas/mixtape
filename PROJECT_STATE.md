# Project state

Last updated: 2027-01-01. Requirements are in [AGENTS.md](AGENTS.md); this file records how far the build has got.

## Summary

The app is called **Mixtape** (renamed from "DJ Mix": window title, installers, macOS bundle and settings folder; settings are read from the old folder if the new one has none). The project extension `.djmix`, the crate names (`dj-*`) and the Windows installer AppId are unchanged, so old projects open and installs upgrade in place. The `dj-ui` binary is named `Mixtape`, so an unbundled run shows that in the Dock. App icon: a cassette tape (window, macOS bundle, Windows exe and installer); the macOS bundle was checked locally, the Windows exe icon is only built on Windows CI.

Every feature in AGENTS.md is built: editing, real audio playback, DSP, export, save/load and missing-file handling.

- Workspace builds with no warnings (two pre-existing clippy style lints in `timeline.rs`).
- 101 tests pass (`cargo test --workspace`), plus 2 ignored ones (audio device, render speed).
- Toolchain: Rust 1.100, egui/eframe 0.38, wgpu 30 (with naga's GLSL front end), ab_glyph 0.2, image 0.25 (JPEG/PNG), Symphonia 0.6, cpal 0.18, rustfft 6, hound 3.5, flacenc 0.5, rfd 0.18, vst3 0.3, objc2 0.6 (AppKit, AudioToolbox, CoreAudioKit).

## Crates

| Crate | State |
|---|---|
| `core` | Project model, editing rules, undo/redo, serde derives, EQ band filter parameters, loading from saved state, undoable source replacement. |
| `engine` | Renderer (resampling, time-stretching, EQ, volume, crossfader, master), real-time `Player`, sample-accurate meter. |
| `io` | Decoding (whole-file analysis and seekable streaming), tags and cover art, BPM detection, waveforms, export (WAV, AIFF, FLAC native; MP3, M4A, MP4 video via FFmpeg), FFmpeg detection, project files, settings. |
| `video` | MP4 music video pictures: 54 GLSL effects in four batches (Rave, Club, Nature, Rock Concert) on the GPU (wgpu), music follower and motion, per-song effect and look, mixes between effects, song captions with cover art. |
| `plugins` | VST3 and Audio Unit hosting for the master channel: scanning (in a child process, cached), loading, processing, settings, editor windows, offline copies for export. |
| `ui` | Full app: timeline, mixer, transport, file menu, export dialog (audio and video), settings, missing-file controls. |

## Added in this round

**Export track metadata (2026-12-29)**
- Export dialog checkbox "Export track metadata" (unchecked by default, not remembered; any format). After the export it writes `<name> tracklist.txt` beside it: `MM:SS - Artist - Title` per song (`H:MM:SS` for mixes of an hour or more), ready for a YouTube description's chapters. Names from tags, else the file name; times from the start of the exported range, at exactly the moments the video captions show (same `caption_times`). First line `00:00`; lines under 10 s apart are dropped.
- If the audio is exported but the tracklist can't be written, the export reports an error saying so (the audio file is kept).
- Not checked in the running app yet (unit tests only).

**Rock Concert Effects (2026-12-18)**
- A fourth batch, **Rock Concert Effects**, in the export's Effects drop-down: 10 scenes in warm stage colours. **Guitar solo** (headbanging in the spotlight, the fret hand running up the neck), **Drum kit** (sticks coming down on the beat, cymbals swaying, the bass drum head rippling), **Amp wall** (stacks with grille cloth, pumping speakers behind it, pilot lights), **Singer** (tilted mic stand, fist pumping, backlit through smoke), **Strings** (a guitar neck close up, the strings shaking with the sound wave), **Horns up** (a crowd throwing the horns), **Stadium** (the band on a far stage, screens, lit stands, a sea of heads), **Pyro** (the band behind spark fountains and flame columns), **Light rig** (moving lights switching formations), **Crowd surfer** (carried across on raised hands, a spotlight following).
- `person` (a crowd member) moved from the club prelude to the shared `SCENES`.
- Checked: all ten rendered and looked at (stills example, M3 Max); fixed half-drawn fret markers, an empty stage, dark grille cloth and small horns.

**Nature Effects (2026-12-18)**
- A third batch, **Nature Effects**, in the export's Effects drop-down: 12 landscapes made trippy for house and dance (colours that drift and pulse, space that sways, things that breathe on the beat). **Flower field** (rolling hills of spinning flowers, sunburst), **Ocean** (layered stylised waves, foam, moon path), **Nebula** (swirling gas, stars flying past), **Desert** (sliding dunes, banded retro sun, cacti, heat haze), **Forest** (wobbling trunks, light pouring through, fireflies), **Mountains** (ranges mirrored in a rippling lake), **Jellyfish** (glowing, pulsing on the beat, rising), **Mushroom glade** (glowing caps swelling with the bass), **Galaxy** (turning spiral, pulsing core), **Planetrise** (a giant banded planet's horizon, a ringed planet), **Sunflower** (turning, golden-spiral seeds), **Butterflies** (a swarm over a meadow).
- The general shape and colour helpers moved from the club prelude to `effects/mod.rs` (`SCENES`), shared by Club and Nature.
- Checked: all twelve rendered and looked at (stills example, M3 Max); fixed ocean artefacts and flashing, blocky dune shading, mountains showing the sun through them and a dark lake, and blobby butterflies.

**Ten more Club Effects (2026-12-18)**
- Club Effects now has 15 scenes. New: **Glow sticks** (a crowd waving them, with trails), **Acid smiley** (bouncing over a flyer of little ones), **Decks** (two turntables and a mixer from above: records spinning, meters, crossfader), **Sound system** (a wall of speakers, cones pumping with the bass), **Main stage** (LED screen, flame jets in lively passages, crowd), **Sunset terrace** (Balearic sunset over the sea, palms, festoon lights, people at the rail), **Laser sky** (a laser sheet through smoke over hands in the air), **Bottle service** (champagne with sparklers), **Silent disco** (red, green and blue headphones, each channel dancing its own way), **Lights up** (phones and lighters held up to a far-off stage).
- Checked: all ten rendered and looked at (stills example, M3 Max); dim ones (glow sticks, bottle service, silent disco) brightened.

**Club Effects and choosing effects (2026-12-18)**
- The 17 existing video effects are now the **Rave Effects** batch. A second batch, **Club Effects**, draws club and bar scenes in two lamp colours that change with the music and pulse on the beat: **Dancer** (a woman dancing in the spotlights, in silhouette, reflected on the floor), **Cocktail bar** (backlit bottles that light up on the beat, a neon cocktail-glass sign, drinks on the counter, lights out of focus), **Dancefloor** (lit tiles that change in time, 3–4 dancers), **Hands up** (lasers and stage lights over a crowd with hands in the air, jumping on the beat), **Mirror ball** (turning facets, spots sweeping the room, two dancers).
- MP4 export dialog: **Effects** drop-down, Rave Effects (default) or Club Effects (and later Nature Effects). Songs are dealt only that batch's effects. Remembered in the app settings. (A first version let single effects be picked; replaced by the drop-down.)
- Checked: all five club scenes rendered and looked at (stills example, M3 Max). The new dialog row hasn't been looked at in the running app yet.

**Open Recent (2026-12-18)**
- File menu → **Open Recent**: the last 10 projects opened or saved (newest first, full path on hover), plus **Clear Menu**. Stored in the app settings. A project that fails to open is dropped from the list. Asks to save unsaved changes first, like Open.

**Hardware video encoding (2026-12-18)**
- MP4 export dialog: **Encoder** choice, Hardware (default) or Software (libx264), shown when FFmpeg has both. Hardware encoders are found by test-encoding a few frames at startup (in parallel): VideoToolbox on macOS; NVENC, Quick Sync, AMF, then Media Foundation on Windows. Hardware encodes NV12 at about 0.2 bits a pixel. Settings shows the encoders found.
- Checked on an M3 Max: 20 s of 1080p30 took 4.5 s of CPU with VideoToolbox against 38.6 s with libx264 (and half the wall time). The Windows encoders compile but are untested on Windows.

**MP4 music video export (2026-12-17)**
- Export dialog: **MP4 video** format (needs FFmpeg with H.264, preferably libx264, and AAC), with Picture (720p, 1080p, 4K) and Frame rate (24, 25, 30, 60) choices, remembered in the app settings. AAC sample rate and bitrate as for M4A.
- New `video` crate: 17 effects (11 ported from the Playlists app's visualiser: Kaleidoscope, Bloom, Tunnel, Starburst, Oil slick, Night drive, Lava lamp, Fireworks, Fractal, Electric, Spirograph; 6 new: Ripples, Plasma, Aurora, Vortex, Scope, Honeycomb), run as GLSL on the GPU through wgpu off screen.
- Each song gets its own effect (dealt so all are used before any repeats) and a random tint, variation (mirror/petal/arm/tile counts), mirroring, zoom and start point, from a seed that changes per export.
- Movement follows each song's tempo: beat pulses on its BPM grid (nudged to the beats heard; from the sound if there's no BPM), drift scaled gently by tempo, energy and bass/mid/treble from the mix. Flash limits from Playlists kept (pulses and cuts at least 0.35 s apart, no beat flashes during cuts).
- Overlapping songs mix their effects over the overlap, cutting on the incoming song's beats; a song that ends inside an earlier one hands back to it. Otherwise a 1 s fade.
- Captions: as each song comes in, artist / "title" at the bottom left (the album was dropped 2026-12-18), with the file's cover art, for 8 s (tags, else the file name, splitting "Artist - Title").
- Caption timing (2027-01-01): a song comes in once the faders have favoured it for 3 s: the loudest playing song through crossfader × volume fader × channel gain (as the renderer applies them); within 1 dB, the side the crossfader leans to, then the newest song. Works for crossfader and volume-fader mixing. Not shown again for the same file within 3 minutes. Followed in 10 ms steps. Limitation: EQ, Color FX and master volume aren't counted.
- With the export's fade option on, the picture fades from and to black over the same 15 s as the audio.
- How it runs: the mix is rendered to a temporary 24-bit WAV (deleted afterwards), then drawn a frame at a time and piped as raw RGBA into FFmpeg with the WAV (libx264 `-preset fast -crf 19`, else VideoToolbox/Media Foundation by bitrate; BT.709; `+faststart`). Progress shows "Rendering the audio…" then "Drawing the video…"; Cancel works in both.
- Checked: all 17 effects rendered and looked at (stills example); a real two-song mix (133 and 125 BPM, 20 s overlap, fades, one file with cover art) exported to a 120 s 720p MP4 in about 10 s on an M3 Max, video and audio both exactly 120 s; pulses measured at the songs' tempos (within 30 fps quantisation); captions, mix, cover art and fades looked at in extracted frames.

### Security review (2026-12-17)

- Dependencies: `cargo update` (yanked serde 1.0.229 → 1.0.230 and others). `cargo audit` reports no vulnerabilities. `heapless` 0.8 (unsound, via `flacenc`, no newer flacenc) is accepted in `.cargo/audit.toml`: flacenc only uses `heapless::Vec`, not the affected types. Remaining warnings are unmaintained transitive crates with no fix (ttf-parser via egui fonts; zbus crates, Linux only).
- Opening a project is hardened against crafted files: a 256 MiB size cap; `Project::validate` refuses out-of-range sample rates, channels, lengths, clip positions, tempos, loudness, unknown sources and too many plugins; `normalise` resets every lane's range (a crafted range made the app panic on open), sorts automation points and clamps gain and effect levels.
- FFmpeg: relative PATH entries are skipped when looking for it, and the export file is passed as `file:<path>`.
- CI runs `cargo audit`; the `security-checklist` skill is run after every change (see AGENTS.md).

**Export fades (2026-12-16)**
- The export dialog has a "Fade in and out (15 s)" checkbox, off by default. When on, the master output fades up over the first 15 s of the exported range (whole timeline or chosen range) and down over the last 15 s (each at most half the range), after the tape hiss so the file starts and ends silent. The fade curve is squared (gain = x²), which sounds even rather than jumping up at the start. Export only; playback is unchanged.
- The choice is saved in the project as soon as it's ticked or unticked (`export_fades`; not an undo step, but it marks the project as changed). Older projects open with it off.

**Master channel plugins (2026-12-16)**
- New `plugins` crate hosts VST3 (macOS, Windows) and Audio Unit (macOS) effects. Up to 16 slots beside the master level; the mix goes through them before the master volume (pre-fader, like Logic's Stereo Out inserts). With none, or all bypassed, they're skipped.
- Slots: "+" opens a picker (by maker, or search; "Rescan plugins"); click a slot to open or close the plugin's own window; power button bypasses; drag a slot to reorder (a line shows where it will go); right-click to open, bypass, move up/down, remove. Insert/remove/move/bypass are undoable; settings changed in a plugin's window aren't, and undo doesn't touch them.
- Settings are read back from the running plugins (once a second while a window is open, when it closes, and before saving or exporting) and saved in the project as base64 (VST3: component + controller state; AU: ClassInfo plist). A plugin that isn't installed is drawn in red, skipped, and keeps its settings.
- Latency is compensated in the renderer (and follows latency changes while playing). Export makes separate offline copies of the plugins at the export rate.
- Scanning: on start-up in the background, VST3 bundles each opened in a child process (`Mixtape --scan-vst3 <bundle>`, 60 s timeout), cached by bundle and modification time in `plugins.json` beside the settings. AUs (`aufx` and `aumf`) are listed by the system.
- Signed macOS builds get the `disable-library-validation` entitlement, which they need to load other developers' plugins.
- Checked on this Mac: the scan found 265 effects (first scan 108 s in a debug build, then instant from the cache). FabFilter Pro-L 2 as VST3 and AU limits a +12 dBFS sine to 0.997 and reports 3115 frames of latency; Apple's AUPeakLimiter runs. In the app, Pro-Q 4 (VST3) and Pro-L 2 (AU) windows open from their slots, and a missing plugin shows in red.

**Automation moves with clips (2026-12-15)**
- When a clip move (one clip or a selection) has automation under it, a dialog asks: **Move automation**, **Clips only** or **Cancel**. With no automation under the clips, it doesn't ask.
- Moved: on each moved clip's track, that track's lanes (Volume, EQ, Color) from the start of its first moved clip to the end of its last; and the shared lanes (Crossfader, Master, Color FX) over the span of all moved clips. If the clips change track, their track automation goes to the new track's lanes. One undo step.
- The moved block replaces the automation where it lands, and the lane keeps its values outside both ranges: points are added at the block's edges (and 1 ms outside it) only where needed to hold the shape.

**Replace a clip's file (2026-12-13)**
- Clip tab: **⇄ Replace…** opens the system file dialog and plays the chosen file in the selected clip (only that clip, even if split parts share the file). Uses the missing-file replacement path: analysed first, then applied as one undo step; it keeps the clip's position, trims (same times within the new file), tempo and other settings, and is refused if it would overlap the next clip. The clip's BPM override, if any, carries over to the new file.

**Vinyl crackle and tape effect (2026-12-13)**
- Clip tab: **Vinyl crackle** drop-down, Off or 1–5, modelled on a well-kept record with some wear (not an old 78). A very quiet surface-noise bed (about 400 Hz–5 kHz, −76 to −60 dBFS RMS) that swells slightly once per revolution (33⅓ rpm); fine ticks that ring briefly like a stylus (a resonance at 3–9 kHz), mostly tiny (power-law sizes), in drifting clusters; one to four dust specks that tick once per revolution, now and then missed, until they're knocked off and new dust lands elsewhere; and a rare louder, lower pop. Ticks differ between the channels. Added after the clip's loudness gain, so it goes through the channel. Changing it doesn't restart the clip's voice. The rotation doesn't follow the clip's tempo change.
- Toolbar: **Tape Effect** drop-down (project-wide), Off or 1–5. Treble-tilted hiss (−64 to −43 dBFS RMS) added to the whole mix after the master volume, so it's heard in gaps between clips too.
- Both off by default, undoable, saved in the project (older projects load with both off). Not yet listened to: levels are first guesses.

**Playhead follow (2026-12-12)**
- While a mouse button is held during playback (dragging automation, turning a knob), the view no longer scrolls to follow the playhead; it catches up when the button is released.

**Folding master lane (2026-12-12)**
- The master volume lane folds away like the Color FX one (folded by default, showing the volume at the cursor).
- Which folding rows are open is saved in the project (`open_lanes`), like lane heights: not an undo step, and projects without it open with both folded.

**Color FX automation (2026-12-12)**
- The Color lane is always called "Color", whatever the effect.
- New "Color FX" row under the master lane, folded by default like an accordion (click ⏵ to open; folded, it shows the effect at the cursor). Its lane is stepped: points snap to Dub Echo, Sweep, Noise or Filter (top to bottom, equally spaced) and hold until the next point. Resizable like the other lanes.
- The mixer's Color FX buttons show the effect at the cursor (following the automation during playback); clicking one writes a point at the cursor. The engine switches effect per render block (an echo tail stops when the effect changes).
- Projects saved with the earlier single Color FX choice load it as a point at 0:00.

**Color FX (2026-12-12)**
- The Mixer tab has a "Color FX" selector: Dub Echo, Sweep, Noise, Filter (default). One choice for all channels, as on the DJM-750MK2 (now automatable, see above). The Color knob's value text and tooltip follow the selected effect.
- Dub Echo: mid-range (left) or high-range (right) echo, ½ beat at the playing clip's tempo, 0.6 feedback filtered on every pass; the tail fades out after the knob is centred.
- Sweep: gate (left, a downward expander up to 4:1) or a band-pass around 1 kHz that narrows from wide open to ½ octave (right).
- Noise: white noise (repeatable) mixed in, low-passed (left) or high-passed (right), fading in up to −20 dBFS RMS.
- The behaviour is from the DJM-750MK2 manual; every number is an estimate (Pioneer publishes none). PARAMETER isn't modelled. Details and sources in the `dj-mixer-eq` skill. Not yet listened to.

**Channel gain and volume fader, inspector tabs, resizable lanes (2026-12-12)**
- Each channel's old "Volume" knob is now **Gain** (−∞ to +9 dB). It isn't automated: one value per channel for the whole mix, undoable, and it has no lane.
- Each channel has a **Volume** fader (vertical slider, 0–10) under the Filter knob, automatable with its own lane. 10 is unity, 0 is silent; gain follows the square of the travel (5 ≈ −12 dB).
- Projects saved before this keep their volume automation: the dB points become fader points (boosts above 0 dB are capped at 10), and gain starts at 0 dB.
- The right-hand panel has **Mixer** and **Clip** tabs. It doesn't switch tabs by itself when a clip is selected.
- Automation lanes can be made taller by dragging the bottom edge of their header (double-click it to reset). The default height is the minimum. Heights are saved in the project, and undo leaves them alone.
- When the rows don't fit, the area below the ruler scrolls vertically (scroll wheel, with a scrollbar indicator); horizontal scrolling or Shift + wheel scrolls the timeline. The old "one lane per track, chosen from a menu" mode for short windows is gone, since the rows can now scroll.
- The crossfader lane has a faint pink tint; automation points are drawn smaller; lanes snap to 0 dB / centre within 3 px instead of 5.

**Multi-clip selection (2026-12-12)**
- Dragging in a clip row now draws a selection rectangle (previously it moved the cursor). It selects clips on both tracks it touches. Shift-click toggles a clip in the selection; Shift-drag adds to it.
- Dragging a selected clip's title bar moves the whole selection, keeping their spacing, with a ghost and beat-grid overlay per clip. One undo step; refused if any clip would overlap. The group changes track only if all clips stay on a track (so a selection spanning both tracks moves in time only).
- Delete removes every selected clip as one undo step. With several selected, the inspector shows the count and a Delete button. Clicking a clip still places the cursor; dragging the cursor is now done in the ruler.

**Clip move preview**
- While a clip is being moved, its ghost now shows the waveform and beat grid at the new position, so it can be lined up with the other channel. Previously these were drawn at the old position and hidden, leaving an empty box.
- Where the moved clip overlaps clips on the other channel, its beat lines are drawn over them in its channel's colour (bars bold, beats fainter), to line up the kicks.

**File drop preview**
- While files are dragged in from outside, the target channel is highlighted and each file is outlined at the length it will occupy (green if it fits, red if it would overlap). Lengths are read in the background. Previously the highlight was drawn underneath the timeline and couldn't be seen.

**Loudness matching**
- Each file's RMS level (whole file, all channels, dBFS) is measured during import analysis and stored on the source.
- Each clip plays at a target loudness, −16 dB RMS by default, by applying gain before the mixer. It's transparent: gain at 0 dB with the fader at 10 means "at this loudness".
- The clip inspector's Tempo section has a Loudness field (−60 to 0 dB RMS) with Reset. Hovering it shows the file's own level (e.g. "RMS: -8.2 dB"). Undoable; splits keep the setting.

**Playback**
- Play from the cursor (Space or ▶), Pause (P or ⏸) keeps the position, Stop (Space or ⏹) returns to where playback started. Clicking the timeline while playing plays from there. Playback stops at the end of the last clip.
- Edits made while playing are heard straight away.
- Meter: measured on the audio thread, every sample. Clip indicator lights after 4 consecutive samples at full scale.

**DSP**
- Resampling: Kaiser-windowed sinc. 1x/2x/4x = 8/16/32 zero crossings, with finer kernel tables. Anti-aliasing cutoff follows the speed.
- Preserve key: phase vocoder (4096-point FFT at 44.1/48 kHz, 4x overlap) with identity phase locking.
- EQ: RBJ shelves and peaks at the frequencies in the `dj-mixer-eq` skill. A band at 0 dB is bypassed. The EQ menu labels the modes "4 Channels" and "3 Channels", with no mixer brand names.
- EQ settings (File → Settings…), app-wide and per mode: band frequency, shelf slope (6/12/18/24 dB/oct; higher orders are Butterworth shelves, a cascade of first- and second-order sections with the gain shared by order) or mid-band Q, and cut/boost limits (−60…0 / 0…+24 dB), with "Reset to defaults" per mode. Saved in settings.json; sent to the renderer in the snapshot, so export matches playback. Limits clamp at render time, so automation is never rewritten; EQ lanes now store the widest range (−60…+24) and older projects are widened on load. EQ knobs keep 0 dB at 12 o'clock with each side scaled separately. Changes apply live while playing.
- Filter knob per channel (silver, after the Pioneer DJM Filter): left = low-pass, right = high-pass, centre = off and bypassed. Resonant 2-pole (12 dB/octave) state-variable filter, automatable like the EQ, with its own lane. Pioneer doesn't publish its slope or cutoff range, so these are estimates (see the `dj-mixer-eq` skill). Older projects load with the filter off.
- Automation editing like Logic Pro: drag in a lane to select a time range (text cursor), Delete removes the points in it as one undo step. Points are added by clicking on the line or double-clicking in the lane, and removed by double-clicking or right-clicking them. While a point is dragged, a vertical guide line runs through every track and lane.
- Worst case (two tracks, 4x quality, one time-stretched, EQ on) renders at about 69x real time in release.

**Export** (⌘E)
- FLAC 16/24-bit, WAV 16/24/32/32-float, AIFF 16/24/32, at 8–192 kHz. 16- and 24-bit use TPDF dither.
- MP3 (libmp3lame) and M4A (libfdk_aac, aac_at or aac, best available) through FFmpeg, with the sample rates and bitrates those formats allow. Disabled with install instructions if FFmpeg isn't found. FFmpeg is looked for on the PATH and in the Homebrew folders, or at a location set in Settings.
- Whole timeline or a typed time range, in minutes and seconds (labelled "(min:sec)", with an example on hover; `h:mm:ss` also accepted). Progress bar with Cancel. Writes to a temporary file and renames, so a cancelled export leaves nothing.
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
- Beat grid on clips: a numbered line per bar, plus beat lines when zoomed in. Labels thin out to every 2, 4, 8… bars when zoomed out. Bars count from the first detected bar start in the file, so numbers stay with the music when a clip is trimmed. Beat phase: the low-band energy is folded at the beat period, and the kick is found where the energy jumps from quiet to loud for about 90 ms (a kick's body), not on the sharpest attack, which in some tracks is the off-beat bass. The beat is then placed at the start of that rise (its sharpest relative step), not where the energy has built up: on ATB – Don't Stop! (X-Cabs Remix) the latter put every line about 45 ms late. Bars before the first detected bar start are drawn too, unnumbered, so a pickup kick isn't left off the grid. Bar start: where kicks come back after 4+ quiet beats (the start of the track, drops after breakdowns), with bars assumed to be 4 beats. Checked on 2D – Hymn: the drop at 1:12.19 lands on bar 49 within 6 ms. Projects saved before this change keep their old grid until the track is re-imported.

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
- Master plugins: not yet clicked through by hand in the app (opening the picker, bypass, reorder, undo, save/reopen with changed settings), nor listened to. Plugins run in the app's process, so a plugin that crashes takes the app with it (scanning is safe). Audio Units that only have a version 3 view (`requestViewController`) get the generic view. Plugin windows aren't scaled for high-DPI on Windows (no `IPlugViewContentScaleSupport`). Plugin processing runs on the render thread, 200 ms ahead, so turning a plugin knob is heard that much later. The Windows plugin code compiles (checked with `cargo check --target x86_64-pc-windows-msvc`) but hasn't been run on Windows.
- Output goes to the system's default device at its default rate; there's no device picker.
- BPM detection: a coarse autocorrelation estimate, then refined over the whole track with a Fourier comb (beat frequency plus 8 harmonics) to about 0.005 BPM. The onset envelope is low-passed before decimating, so sustained bass ripple can't alias into the comb. On real tracks, the two halves of a track analysed separately agree to within 0.005 BPM. The coarse estimate uses a ~46 ms energy window (sub-bass ripple used to alias into it and give 4/3 of the true tempo, e.g. 177 for a 133 BPM track) and weights the 1-, 2- and 4-beat repeats equally. Third-related errors (2/3 or 4/3 of the tempo) still happen on some tracks; the BPM override covers them. Estimates under 90 BPM are doubled, since half-time is the usual error. Tracks whose tempo really changes (live drums, tempo ramps) aren't modelled. Set `DJ_BPM_DEBUG=1` to print how well the beat grid fits.
- Projects saved before this change keep their old, less precise detected BPMs (saved BPMs aren't re-detected on load). Re-import those files to get the new values.
- Loudness matching uses plain RMS over the whole file (not LUFS), so long quiet intros or outros pull the measurement down. Boosting a quiet file can push peaks past full scale; there's no limiter. Until analysis finishes, a clip plays at its file's own level.
- MP4 video: the export dialog's new rows haven't been clicked through by hand (the same pipeline was run end to end from a test program). Drawn on macOS (Metal) only; Windows (DX12/Vulkan) and machines without a usable GPU (export then fails with a message) are untested. Not checked against a photosensitivity standard. 1080p/4K export speed is limited by x264 when Software is chosen. The Windows hardware encoders (NVENC, Quick Sync, AMF, Media Foundation) haven't been tried on Windows. Captions use egui's Ubuntu Light font, so scripts it lacks (e.g. CJK) show as boxes. The temporary WAV needs about 1 GB of free space per hour of mix.
- File drops: winit reports no pointer position during a drag, so the app reads it from the OS (AppKit on macOS, `GetCursorPos` on Windows). The Windows path hasn't been built or tested on Windows yet.

## Suggested next steps

1. Listen: tempo changes at each quality, Preserve key on real tracks, EQ kills and boosts, crossfader curves.
2. Click through save/load, export (all formats) and missing-file replacement by hand.
3. Test on Windows, including VST3 plugins and their windows.
4. Export an MP4 from the app by hand (1080p and 4K, with and without fades) and watch it through; try it on Windows.
5. Click through the master plugin slots by hand with a few plugins (FabFilter, Apple AUs, a free VST3 on Windows); check settings survive save and reopen.
