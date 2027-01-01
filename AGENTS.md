# AGENTS

**Mixtape**: a desktop app for building a DJ mix from music files, written in Rust for macOS and Windows.

Update this file whenever appropriate as part of feature work.

Keep [PROJECT_STATE.md](PROJECT_STATE.md) up to date: whenever a feature is added, changed or found to be broken, update what's working, what's not built yet, known limitations and next steps, along with the "Last updated" date.

## Architecture

The app is layered so the UI can be replaced without touching the rest. Use a Cargo workspace with one crate per layer:

- **core**: the project model (tracks, clips, tempo, EQ, automation), the editing rules (e.g. no overlaps), and undo/redo. All edits are commands applied through this layer. No UI, audio-device or file-format code.
- **engine**: real-time playback and offline rendering (resampling, time-stretching, EQ, crossfader, volume, metering). Runs on its own audio thread and never blocks on the UI.
- **io**: decoding input files, BPM detection, waveform data, export encoding (native and FFmpeg), and project save/load.
- **plugins**: hosting third-party audio plugins (VST3 on macOS and Windows, Audio Units on macOS) for the master channel: scanning, loading, processing, settings and their editor windows.
- **video**: the MP4 music video's pictures: visual effects (GLSL shaders run with wgpu) that follow the mix's beat and energy, a different effect and look per song, and song captions. Takes the rendered audio a frame at a time and returns RGBA frames; reads no files and runs no processes.
- **ui**: the egui (eframe) front end. It only reads state and sends commands through the public APIs of the other layers. It holds no business logic.

Dependencies point downwards only: `ui` depends on `engine`, `io`, `plugins`, `video` and `core`; `engine`, `io`, `plugins` and `video` depend on `core`; `core` depends on none of them. Nothing depends on `ui`. Replacing the UI should mean writing a new `ui` crate and nothing else.

### Building and running

- Run the app: `cargo run -p dj-ui --release` (the binary is named `Mixtape`, so that name shows in the Dock and task manager)
- Run tests: `cargo test --workspace`
- Analyse audio files from the command line (probe, BPM, loudness, tags and cover size): `cargo run -p dj-io --release --example analyse -- <files...>`
- Tests that need an audio device, and a render benchmark, are ignored by default: `cargo test -p dj-engine --release -- --ignored --nocapture`
- See every visual effect (needs a GPU): `cargo run -p dj-video --release --example stills -- <folder> [effect id...]` saves pictures of each; look at them (see the `visual-effects` skill).
- Try plugin hosting from the command line (scans, then runs a loud sine through each matching plugin): `cargo run -p dj-plugins --example probe -- "Pro-L 2"`
- CI: [.github/workflows/ci.yml](.github/workflows/ci.yml) builds and runs the tests on macOS and Windows for every push and pull request, and runs `cargo audit` (fails on any known vulnerability; reviewed exceptions are in [.cargo/audit.toml](.cargo/audit.toml)). FFmpeg isn't installed there, so the MP3/M4A/MP4 export tests skip themselves; the shaders are checked by compiling them with naga (no GPU needed).
- Dependency audit locally: `cargo audit` (install with `cargo install cargo-audit --locked`).
- Dependabot: [.github/dependabot.yml](.github/dependabot.yml) raises PRs only for vulnerable Cargo crates and GitHub Actions (routine version bumps are off). It relies on Dependabot alerts and security updates being enabled in the repository settings.
- Releases: pushing a `vX.Y.Z` tag runs [.github/workflows/release.yml](.github/workflows/release.yml), which tests, then builds a universal macOS DMG ([packaging/macos/build-dmg.sh](packaging/macos/build-dmg.sh)) and a Windows installer (Inno Setup, [packaging/windows/mixtape.iss](packaging/windows/mixtape.iss)) and publishes them as a GitHub release. Developer ID builds are signed with [packaging/macos/entitlements.plist](packaging/macos/entitlements.plist) (`disable-library-validation`, needed to load third-party plugins under the hardened runtime). macOS signing and notarization happen only if the `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGN_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_APP_PASSWORD` secrets are set; otherwise the app is ad-hoc signed. The bundle ID comes from the `MACOS_BUNDLE_ID` repository variable.
- App icon: a cassette tape, drawn by [packaging/icon/make_icon.py](packaging/icon/make_icon.py) (numpy only). It writes `icon.png` (window icon, embedded in the binary), `icon.icns` (macOS bundle) and `icon.ico` (Windows exe via `crates/ui/build.rs`, and the installer). Edit the script and rerun it to change the icon; commit the generated files.

### Code map

Read this instead of scanning the code. Keep it current: add, rename or re-describe files here in the same change.

- `crates/core/src/`
  - `project.rs`: `Project`, `Source`, `Clip`, `Track`, ids, `Oversampling`, `LaneRef`/`TrackParam`, lane heights; `Project::validate`/`normalise`, which make a loaded (untrusted) project safe to use.
  - `editor.rs`: `Editor`, the only way to change a project; editing rules (overlaps, shortening), moving automation with clips, and undo/redo; `EditError`.
  - `automation.rs`: `Lane`, `AutoPoint`, `LaneRange` (linear interpolation; stepped for Color FX); `Block` (`Lane::lift`/`place`, moving automation with clips).
  - `mixer.rs`: EQ modes/bands/settings, shelf slopes, crossfader curves, `ColorFx` and its parameter maths, gain maths.
  - `plugins.rs`: master plugin slots: `PluginSlot`, `PluginRef`, `PluginFormat`, `SlotId`, `MAX_PLUGIN_SLOTS`; plugin state saved as base64.
- `crates/engine/src/`
  - `render.rs`: `Snapshot` and `Renderer`, the whole signal chain (shared by playback and export), including master-plugin latency compensation.
  - `master.rs`: `MasterFx`, the trait the master plugins are run through (the app plugs in the plugin chain).
  - `player.rs`: `Player`, render thread + ring buffer + lock-free audio callback.
  - `source.rs`: `AudioSource`/`SourceOpener` traits (io plugs in its decoder).
  - `meter.rs`: meter measurement and behaviour.
  - `dsp/`: `resample.rs` (windowed sinc), `stretch.rs` (phase vocoder), `eq.rs` (RBJ biquads), `filter.rs` (Color Filter, SVF), `color.rs` (Dub Echo, Sweep, Noise), `vintage.rs` (vinyl crackle, tape hiss).
- `crates/io/src/`
  - `decode.rs`: Symphonia probing and import analysis (loudness, BPM, waveform).
  - `stream.rs`: `StreamDecoder`, sequential decoding with sample-accurate seeking for playback/export.
  - `bpm.rs`: tempo detection and beat grid. `waveform.rs`: multi-resolution min/max/RMS summary.
  - `export.rs`: native WAV/AIFF/FLAC and FFmpeg MP3/M4A; `ExportFormat::Mp4` (a video, exported via `video.rs`). `ffmpeg.rs`: finding FFmpeg and its encoders (MP3, AAC, H.264, and a hardware H.264 encoder tested with a short encode).
  - `video.rs`: `VideoEncoder`, raw RGBA frames + the mix's WAV → H.264/AAC MP4 via FFmpeg. `tags.rs`: `read_tags` (title, artist, album, cover art; JPEG/PNG decoded with limits).
  - `tracklist.rs`: the export's tracklist text (`format_tracklist`, `track_name`), its path beside the export and writing it safely.
  - `project_file.rs`: `.djmix` save/load. `settings.rs`: app preferences (EQ tuning, FFmpeg path, last export and video settings, recent projects).
  - `examples/analyse.rs`: command-line analysis.
- `crates/video/src/`
  - `lib.rs`: `Visualiser` (audio in, a frame at a time; RGBA frames out), `VideoPlan`, `VideoSettings`, `RESOLUTIONS`, `FRAME_RATES`.
  - `effects/mod.rs`: `Effect`, `Batch` (Rave, Club, Nature or Rock), the shared GLSL prelude, `SCENES` (shapes, colours, noise, spotlights and a crowd member for the scene batches), `source`, and `EFFECTS` (every effect: Rave, Club, Nature, then Rock). `effects/rave.rs`: the Rave Effects' shaders. `effects/club.rs`: the Club Effects' shaders and their own prelude (the dancer). `effects/nature.rs`: the Nature Effects' shaders and their own prelude (fractal noise, stars, skies, the trippy sway). `effects/rock.rs`: the Rock Concert Effects' shaders and their own prelude (smoke, stage colours, the player, arms, a guitar).
  - `gpu.rs`: wgpu off-screen drawing, trails, mixing two effects, caption overlay, fade, readback.
  - `levels.rs`: spectrum analyser and `MusicFollower` (bass/mid/treble/energy/beat; beats from the song's grid or the sound). `motion.rs`: `MotionFollower` (phase, kick, swing, ripple).
  - `plan.rs`: songs from the project, who's in charge when (`reigns`), per-song looks, mixing between effects, caption timing from the crossfader and volume faders (`Faders`, `cues`, `caption_times`), tracklist times (`chapter_times`, the same as the captions). `caption.rs`: the song caption (text and cover art), drawn on the CPU.
  - `examples/stills.rs`: pictures of every effect, for looking at.
- `crates/plugins/src/`
  - `lib.rs`: `Host` (one running plugin per slot, kept in step with the project; editor windows; offline copies for export), `Chain` (what the renderer calls), the `Backend`/`Editor` traits.
  - `scan.rs`: finding plugins, VST3 bundles opened in a child process (`--scan-vst3`), cache in the settings folder (`plugins.json`).
  - `vst3/mod.rs`: loading modules, listing classes, running a VST3 plugin, its editor. `vst3/com.rs`: host-side COM objects (host app, messages, streams, parameter changes, component handler, plug frame).
  - `au.rs`: Audio Units (macOS): listing, running, Cocoa or generic view.
  - `window.rs`: native editor window (NSWindow / Win32).
  - `examples/probe.rs`: command-line check of scanning and processing.
- `crates/ui/src/`
  - `main.rs`: `App`, toolbar, menus, transport, Mixer and Clip tabs.
  - `timeline.rs`: ruler, tracks, clip drawing and dragging, selection, zoom, automation lanes.
  - `widgets.rs`: knob, crossfader, level meter drawing and value formatting.
  - `files.rs`: open/save, missing sources and replacement, export dialog/job (including the video effects drop-down, `effect_batch`), settings window.
  - `video_export.rs`: the MP4 export job (mix → temporary WAV → `Visualiser` frames → `VideoEncoder`), captions.
  - `tracklist.rs`: the "Export track metadata" option: song names from tags or the file name (`song_names`, shared with captions), the tracklist written after an export.
  - `plugins.rs`: master plugin slots in the mixer, plugin picker, background scan, keeping the host in step with the project.
  - `audio.rs`: `FileOpener` (engine ↔ io bridge), `ChainFx` (engine ↔ plugins bridge). `os_pointer.rs`: OS pointer position for file drops.

### Keeping agent context current

So future sessions don't rescan the code or repeat web research:

- Check the skills below and the code map before reading code in depth or searching the web.
- When you research something (on the web or by experiment), record the findings, with sources and confidence, in the relevant skill, or create a new skill (both `.agents` and `.claude` files, and list it under Skills).
- When a DSP algorithm, constant or signal-chain step changes, update the `audio-dsp` skill. When files or responsibilities change, update the code map.

### Security

After every feature or change, before calling it done, work through the `security-checklist` skill: run `cargo audit`, and check the change against the app's trust boundaries (project and audio files are untrusted input; plugins resolved only from the local scan; external processes run without a shell). Fix findings in the same change.

### Current status

See [PROJECT_STATE.md](PROJECT_STATE.md). Keep it up to date as part of feature work.

### How the layers fit together

- `engine` doesn't decode files: it reads them through its `SourceOpener`/`AudioSource` traits, and `ui` plugs in `io`'s `StreamDecoder`. This keeps `engine` and `io` independent.
- `video` doesn't read files or run FFmpeg: `ui` renders the mix to a temporary WAV, reads each song's tags with `io`, feeds the audio to `video`'s `Visualiser` a frame at a time, and passes the frames to `io`'s `VideoEncoder`.
- In the same way, `engine` doesn't host plugins: it runs the master chain through its `MasterFx` trait, and `ui` plugs in a `plugins::Chain`.
- `engine::Renderer` renders a `Snapshot` (a copy of the project and sources). Playback (`Player`) and export use the same renderer, so an export sounds exactly like playback.
- `Player` runs the renderer on a render thread that fills a ring buffer. The audio callback only drains it and measures the meter; it never locks or allocates.
- Edits during playback are sent to the player as a new snapshot. Clips that didn't change keep playing seamlessly.
- Per clip: source → time-stretch (phase vocoder, Preserve key only) → windowed-sinc resampler (tempo and sample-rate conversion). The 1x/2x/4x setting sets the sinc kernel's length and table density. At original speed and the same rate, samples pass through untouched.
- Per clip, after resampling: loudness-matching gain (`Clip::gain_db`: clip loudness minus the source's measured RMS), then vinyl crackle (`dsp::vintage`).
- Per track: EQ (RBJ biquads, see the `dj-mixer-eq` skill), then the Color FX, then gain (trim), volume fader and crossfader gain. Then the master plugins, master volume, then tape hiss, then (export only) the fades.
- Project files are JSON (`.djmix`, a name kept from when the app was called "DJ Mix", so old projects still open), written atomically. Source paths are absolute, plus a relative path that's used if the project and its music move together.
- Source replacement is undoable: the replacement is added as a new source and the clips are re-pointed to it.

## Non-destructive editing

**Source files must never be modified, under any circumstances.** Tempo, volume, EQ, trims, splits and all other changes are stored in the project and applied at playback and export time.

## Timeline

- There are exactly 2 tracks: track 1 and track 2. Each feeds one side of the crossfader.
- Music files are dragged onto either track, like in Audacity. Each dropped file becomes a **clip**.
- A track can hold multiple clips placed one after another in time.
- Clips can be dragged between tracks (1 → 2, 2 → 1) and along the timeline.
- Dragging in a track's clip area (not on a clip's title bar or edge) draws a selection rectangle; every clip it touches is selected, on either track. Shift-click adds or removes a clip; Shift-drag adds to the selection. Dragging any selected clip's title bar moves all selected clips together, as one undo step; they change track together only if every clip still lands on a track. If there is automation under the moved clips, the user is asked whether it moves with them (see Moving automation with clips). The cursor is placed by clicking, or by dragging in the ruler.
- Clips on the same track must not overlap. If a drop (new file or moved clip) would overlap an existing clip on the target track, the drop is not allowed.
- Clips on different tracks are expected to overlap in time; this is how tracks are mixed.
- Clips are displayed as waveforms, as in Audacity.
- Automation lanes can be made taller (never shorter than their default) by dragging the bottom edge of their header, for more precision. Lane heights are saved in the project file but aren't undo steps. When the rows don't fit, they scroll vertically below the ruler.
- The master volume and Color FX lanes are in rows that fold away like an accordion (folded by default; folded, they show the value at the cursor). Which rows are open is saved in the project file but isn't an undo step; projects without it open with both folded.
- The timeline can be zoomed in and out, as in Audacity, so clips can be positioned very precisely. There is no snapping to beats.
- Undo and redo are supported for all edits.

## Clip editing

- A clip is defined as: play the source file from a start point to an end point (positions within the source file), at a given position on the timeline.
- **Trim:** shorten a clip from its start or end.
- **Split:** cut a clip into two clips at a point in time.
- Together these are used to extract the section of a song that's needed.
- **Replace:** the Clip tab's "Replace…" button picks a different file (Finder / Explorer dialog) for the selected clip. It works like replacing a missing file (see Missing source files): the clip keeps its position, trims and settings, the overlap and shortening rules apply, and it can be undone.

## Transport

- The user can position a cursor at any point in time.
- Play, pause and stop.
- During playback the view scrolls to follow the playhead, except while a mouse button is held (e.g. editing automation); it catches up once released.
- Looping is not needed for now.

## Input formats

MP3, FLAC, WAV, AIFF, M4A.

## Tempo

- Each clip's tempo (BPM) is measured on import.
- The user can override the detected BPM. When set, the override is used instead of the detected value as the basis for tempo changes. The override can be deleted, reverting to the detected value.
- Tempo is set per clip by typing a target tempo (e.g. 150 bpm). There is no project-wide tempo.
- Default behaviour is like a turntable: speed and pitch change together (resampling).
- Per clip **Preserve key** checkbox: switches that clip to time-stretching, so tempo changes without changing pitch.
- Tempo changes must be high quality. Per clip resampling quality: 1x, 2x or 4x oversampling.
- A tempo change alters the clip's length. If the new length would overlap the next clip on the same track, block the change and alert the user.

## Loudness

- Each file's loudness (RMS dBFS over the whole file) is measured on import.
- By default each clip is played at −16 dB RMS, so all tracks have roughly equal loudness. This gain is transparent: to the user the clip is playing at full volume, and gain and volume are relative to it.
- The loudness can be changed per clip in the same inspector panel as the BPM.
- The right-hand panel has two tabs: **Mixer** (knobs, faders, meter, crossfader) and **Clip** (the selected clip's settings). Hovering the field shows the file's own loudness, e.g. "RMS: -8 dB".

## Mixer and automation

- Automation works like Logic Pro.
- Editing automation, like Logic Pro:
  - Hovering a lane shows a text cursor; dragging selects a time range in that lane (highlighted), and the points inside it are selected.
  - Clicking on the automation line (crosshair cursor), or double-clicking anywhere in a lane, adds a point. A plain click elsewhere doesn't.
  - Clicking a point selects it; dragging it moves it, with a vertical guide line through every track to line it up. Right-click or double-click deletes a point.
  - Delete/Backspace removes the selected points as one undo step.
- **Moving automation with clips:** when moved clips have automation under them, the user is asked (Move automation / Clips only / Cancel); with none, no prompt. On each moved clip's track, the track's lanes between its first moved clip's start and its last's end move with them (to the other track if they change track); the shared lanes (crossfader, master, Color FX) move over the span of all the moved clips. The moved block replaces what's under its destination; automation outside these ranges keeps its values. One undo step.
- Automatable parameters:
  - Crossfader (track 1 ↔ track 2)
  - Volume fader, per track (0–10)
  - EQ bands, per track
  - Color knob, per channel (controls the selected Color FX)
  - Color FX selection (one of 4 effects, for all channels)
  - Master output volume
- Each channel also has a **Gain** knob (−∞ dB to +9 dB). It is not automatable and has no lane: one value per channel for the whole mix.
- Each channel's **Volume** is a fader (slider) from 0 (silent) to 10 (unity), like a mixer's channel fader.
- Gain, master volume and EQ values are relative to 0 dB (unchanged), and can be boosted (+dB) or cut (−dB).
  - EQ bands: −24 dB to +24 dB by default; the range is set per band in Settings (see EQ settings).
  - Channel gain and master volume: −∞ dB (silence) to +9 dB.
- These values snap to 0 dB when dragged near it, like the centre notch on a mixer knob, so it's easy to return a value exactly to unchanged later in the mix.
- The crossfader snaps to its centre in the same way.

### EQ

- The EQ mode applies to the whole project.
- **4-band EQ** (default): low, low-mid, mid, treble. Band frequencies as on an Allen & Heath 4-band EQ mixer (e.g. Xone:92).
- **3-band EQ**: low, mid, treble. Band frequencies as on a Pioneer DJM-750MK2 or similar.
- Switching from 4-band to 3-band ignores the low-mid automation and maps the other 3 bands. Switching back to 4-band adds low-mid again.
- In the UI the modes are labelled "4 Channels" and "3 Channels" (no brand names).

#### EQ settings

- Settings (File menu) lets the user tune the EQ, separately for 4-band and 3-band. This is application-wide (stored in the app settings, not the project) and applies to playback and export.
- Per band: frequency (shelf turnover or peak centre); slope for the low and treble shelves (6, 12, 18 or 24 dB/octave) or Q for the mid bands; deepest cut (down to −60 dB) and biggest boost (up to +24 dB).
- Each mode has a "Reset to defaults" button. Defaults are the band frequencies above, 12 dB/octave shelves and ±24 dB.
- Narrowing a range never changes automation: points outside it are kept and play (and are drawn) at the nearest limit. EQ knobs keep 0 dB at the centre, with each side scaled to its own limit.

### Filter

- One filter knob per channel, like the Filter on a Pioneer DJM: centre (0) is off, turning left is a low-pass, turning right is a high-pass. It snaps to the centre like the other knobs.
- The knob is silver, as on the Pioneer.
- The knob and its automation lane are both labelled "Color", whichever effect is selected.

### Color FX

- The Color knob controls one of four effects, chosen for the whole project (all channels) like the SOUND COLOR FX buttons on a Pioneer DJM-750MK2: **Dub Echo**, **Sweep**, **Noise** and **Filter** (default). Each behaves as on the DJM-750MK2 (see the `dj-mixer-eq` skill). Centre is always off.
- The DJM's PARAMETER knob isn't modelled; each effect uses a fixed setting.
- The selection is automatable. Its lane is under the master lane, in a folding row (see Timeline). The lane is stepped: points snap to one of the 4 effects, Dub Echo at the top to Filter at the bottom, equally spaced, and each holds until the next point.
- The mixer's Color FX buttons highlight the effect at the cursor, so they follow the automation while playing. Choosing one writes a point at the cursor, like turning a knob.
- Slope and resonance follow the Pioneer as closely as is known (see the `dj-mixer-eq` skill).

### Vinyl crackle and tape effect

- **Vinyl crackle** (per clip, in the Clip tab): a drop-down from 0 (off) to 5. Adds record surface noise, clicks and pops while the clip plays; it goes through the channel (EQ, Color, faders) like the music.
- **Tape Effect** (project setting, in the toolbar): a drop-down from 0 (off) to 5. Adds tape hiss to the whole mix, after the master volume.
- Both are off by default, saved in the project, undoable, not automatable, and apply to playback and export.

### Master channel plugins

Like the master channel (Stereo Out) in Logic Pro, where a limiter such as FabFilter Pro-L 2 goes.

- Beside the master level in the mixer there are up to **16 plugin slots**. The mix goes through the plugins in order; with none (or all bypassed) it goes straight on.
- Like Logic's inserts they are pre-fader: the plugins come before the master volume (so a master fade-out still works after a limiter), then the tape hiss.
- Formats: VST3 (macOS and Windows) and Audio Units (macOS). Effects only. Logic's own plugins can't be used: Apple doesn't make them available to other apps.
- The "+" slot opens a picker (by maker, or search). Clicking a slot opens the plugin's own window (a new plugin opens it straight away); its power button bypasses it; drag a slot to reorder the chain; right-click to open, bypass, move up/down or remove.
- Adding, removing, moving and bypassing are undoable. Changes made in a plugin's own window aren't undo steps in Mixtape (most plugins have their own undo), and undo never resets a running plugin's settings.
- The plugins and their settings are saved in the project file. A plugin that isn't installed is shown in red and skipped, and its settings are kept.
- Plugin latency is compensated, so playback stays lined up with the timeline. Export runs separate copies of the plugins (offline), so it sounds like playback.

### Crossfader curve

The user can choose from the curves commonly found on DJ mixers, e.g.:

- **Smooth** (constant power): gradual blend, no volume dip in the middle.
- **Linear**: straight blend.
- **Sharp cut** (scratch): the incoming track reaches full volume after a very short movement.

## Output meter

Stereo (left/right) level meter matching Audacity's playback meter: a dB scale, a peak level bar with the RMS level shown within it, a peak-hold marker, and a clipping indicator.

Match Audacity's meter behaviour and defaults (see the `audacity-ui` skill):

- Refresh rate: 30 updates per second. The audio thread tracks the true peak and RMS between redraws, so short peaks are never missed.
- dB scale minimum: −60 dB.
- Peak-hold marker: shows the highest peak of the last few seconds (about 3 seconds), and clears when playback stops.
- Clipping indicator: lights when 4 or more consecutive samples exceed full scale, and stays lit until the next playback starts.

## Export

- Formats: FLAC, WAV, AIFF, M4A, MP3, and MP4 (a music video, below).
- FLAC, WAV and AIFF are encoded natively in Rust and are always available.
- MP3, M4A and MP4 use FFmpeg, which is an optional install. Use the system FFmpeg if found on the PATH, or at a user-configured path in settings. If FFmpeg (or the encoder a format needs) is not available, those options are disabled, with a message telling the user how to install FFmpeg.
- Offer the full range of sample rates, bit depths and MP3/M4A bitrates supported on the host.
- By default the whole timeline is exported. The user can choose a time range to export instead, typed in minutes and seconds (labelled as such, so `75:30` isn't read as hours).
- **MP4 music video** (needs FFmpeg with an H.264 encoder, preferably libx264, and AAC): the mix's audio with visual effects like Windows Media Player's (see the `visual-effects` skill). Picture size 720p, 1080p (default) or 4K; 24, 25, 30 (default) or 60 fps; AAC sample rate and bitrate as for M4A.
  - **Encoder:** Hardware (default; VideoToolbox on macOS, NVENC/Quick Sync/AMF/Media Foundation on Windows, whichever works) is quiet and fast; Software (libx264) gives the best picture but works every CPU core. Offered only when both exist; remembered in the app settings.
  - Four batches of effects: **Rave Effects** (17 abstract patterns) and **Club Effects** (15 scenes from clubs and bars of the last 30 years: a dancer's silhouette, a cocktail bar, a lit dancefloor, a crowd with hands up, a mirror ball, glow sticks, the acid smiley, decks, a sound system, a main stage, a Balearic sunset terrace, a laser sky, bottle service sparklers, a silent disco, phones and lighters held up; lamp colours that change and pulse with the music) and **Nature Effects** (12 trippy landscapes for house and dance: a flower field, ocean, nebula, desert, forest, mountains and lake, jellyfish, a mushroom glade, a galaxy, a planetrise, a sunflower, butterflies) and **Rock Concert Effects** (10 scenes: a guitar solo, the drummer, an amp wall, the singer at the mic, guitar strings shaking with the sound, horns up, a stadium, pyro, a light rig, a crowd surfer). The export dialog has an **Effects** drop-down to choose one batch (Rave by default; remembered in the app settings); individual effects can't be picked.
  - Each song gets a different effect from the chosen batch, plus a random tint, variation, mirroring, zoom and starting point, so no two songs (or exports) look alike. Effects are dealt so all are used before any repeats, never the same twice in a row.
  - The movement fits each song's tempo: pulses on its beat grid (BPM and downbeat, nudged to the beats heard), faster drift for faster songs, livelier in energetic passages. Flash limits: at most about three pulses or cuts a second.
  - Where songs overlap, the effects mix over the overlap, cutting between them on the incoming song's beats; otherwise a quick fade.
  - As each new song comes in, its title is shown at the bottom left like an old music video's caption: artist and "title", with the file's cover art if it has any (tags, else the file name). Shown for 8 s.
  - A song comes in once the faders have favoured it for 3 seconds: of the songs playing, the loudest through the crossfader, its channel's volume fader and gain, so both crossfader mixes and volume-fader mixes work. Songs within 1 dB of each other count as equal: then the one on the side the crossfader leans to, else the song that started last. The caption shows at that moment. The same song's caption isn't shown again within 3 minutes of the last time (e.g. when the crossfader goes back and forth), but can be after that.
  - With fades on, the picture fades in and out over the same 15 s as the audio.
- **Export track metadata** (a checkbox, unchecked by default, for every format): also writes `<name> tracklist.txt` beside the export, a YouTube-ready description: one line per song, `MM:SS - Artist - Title` (`H:MM:SS` for mixes an hour or longer), from the file's tags (else its file name), timed from the start of the exported range. A song's time is when its video caption shows (see MP4 music video: 3 s after the crossfader or volume faders bring it in; not again within 3 minutes), so the two always agree, whatever the format; the first line is `00:00`, and songs less than 10 s after the previous line are left out (YouTube ignores chapters that short).
- **Fades:** an export option (off by default) fades the master output up over the first 15 seconds of the exported range and down over the last 15 (each at most half the range). It's applied to the final output, tape hiss included, so the file starts and ends in silence. It only affects export, not playback. The choice is saved in the project file (not an undo step), so the next export starts with it.

## Projects

- The user chooses where to save the project file.
- The project references source files by path. Source files are not copied into the project.
- The project stores everything else: clip positions, trims and splits, detected and overridden BPMs, tempo settings, EQ mode, crossfader curve, mixer settings and automation.
- Load a saved project.
- **Open Recent** (File menu): the 10 most recently opened or saved projects, newest first, with **Clear Menu**. Kept in the app settings, not the project. A project that can't be opened is removed from the list.

### Missing source files

- When a project is loaded, clips whose source files can't be found are clearly marked as missing.
- Each missing clip offers:
  - A **refresh** icon, to check the original path again.
  - **Choose replacement**, to pick the file from its new location (usually it has just moved).
- If other clips (e.g. from splits) reference the same missing source file, offer **Replace all**, which applies the replacement to every clip using that file.
- If the replacement is a different recording with a different length, the overlap rules still apply: if the clip would overlap the next clip on the same track, block the replacement and alert the user.
- If the replacement is shorter, so a clip's start or end point is past the end of the file, the clip is shortened to fit. If nothing of the clip is left (e.g. it plays 4:00–5:00 of a 3-minute file), the clip is removed.
- Replacing a file can be undone, so the user can try again with a different file.

## Skills

Store reusable domain knowledge (e.g. EQ band frequencies for the Allen & Heath 4-band and DJM-750MK2 3-band mixers, crossfader curves) as skills.

- Provider-agnostic base: `.agents/skills/<skill-name>/SKILL.md` (e.g. `.agents/skills/dj-mixer-eq/SKILL.md`).
- Claude-specific: `.claude/skills/<skill-name>/SKILL.md` only references the `.agents` skill and adds anything Claude needs that can't live in the provider-agnostic version.

Current skills:

- `audacity-ui`: how Audacity's clips, tracks, waveforms, zoom, timeline, transport, meters, undo/redo and import work. Use it whenever this file says "like Audacity".
- `dj-mixer-eq`: EQ band frequencies and filter shapes for the 4-band (Xone:92) and 3-band (DJM-750MK2) modes, and the DJM-750MK2 Color FX (Dub Echo, Sweep, Noise, Filter), with sources and confidence.
- `audio-dsp`: the resampler, time-stretch, BPM detection, loudness, vinyl crackle, tape hiss and meter: algorithms, key constants and where they live.
- `security-checklist`: the security review to run after each change: dependency audit, trust boundaries (project files, audio files, plugins, FFmpeg) and their rules, last full review.
- `visual-effects`: the MP4 export's visual effects: shaders, how they follow the music, per-song looks, mixes, captions, flash-safety limits, and how to see them.
- `plugin-hosting`: how the app hosts VST3 and Audio Unit plugins, and the platform details found while building it (scan, ids, threading, state, editors, signing).

## Open questions

None at present.
