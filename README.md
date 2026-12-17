<p align="center">
  <img src="packaging/icon/icon.png" width="128" alt="Mixtape icon: a cassette tape">
</p>

![screenshot of mixtape in action (v0.0.5)](documentation/images/screenshot.png)

# Mixtape

Mixtape is a desktop app for building a DJ mix from your own music files. You arrange tracks on a timeline, blend them with a DJ mixer, and export the result. It runs on macOS and Windows.

## Why Mixtape exists

A good DJ mix takes care: choosing the right section of each song, lining up the beats, and blending one track into the next. The usual tools each make part of that difficult:

- **DJ decks and live DJ software** are built for performing. Record a mix that way and one mistimed fade near the end can mean starting again.
- **Audio editors** let you place and cut audio precisely, but they aren't built around a DJ mixer's crossfader, EQ and filter.
- **Music production software** can do all of it, but it's designed for making music from scratch, which is a lot to learn just to join songs together.

Mixtape combines the parts that matter: the timeline of an audio editor, the mixer of a DJ setup, and the automation of a production studio. Like making a mixtape on cassette, you can take your time over every transition. Unlike a cassette, you can undo, and come back to it tomorrow.

Your music files are never changed. Every edit is stored in the project and applied only when you play or export.

## What it does

- **Two channels, one timeline.** Drag songs in, then trim, split and move them. Overlap the two channels to mix.
- **Beat matching.** Detects each song's BPM and draws a beat grid on its waveform, so you can line up the kicks. Type a new tempo to change a song's speed, with or without changing its key.
- **A DJ mixer.** Crossfader with a choice of curves, 3- or 4-band EQ, a filter knob per channel, and volume.
- **Automation.** Draw the mixer's moves on the timeline and adjust them until they're right.
- **Even loudness.** Songs are brought to roughly the same level automatically, and you can adjust each one.
- **Export.** FLAC, WAV and AIFF, plus MP3 and M4A with [FFmpeg](https://ffmpeg.org) installed. Or an MP4 music video: visual effects that move with the music, a different one for each song, and each song's title and cover art as it comes in.

It reads MP3, FLAC, WAV, AIFF and M4A.

## Getting started

Installers, when available, are on the [releases page](https://github.com/garrypas/mixtape/releases). To build it yourself, install [Rust](https://rustup.rs), then:

```sh
git clone https://github.com/garrypas/mixtape.git
cd mixtape
cargo run -p dj-ui --release
```

Then make your first mix:

1. Drag a song onto channel 1 and another onto channel 2.
2. Move the second song so its start overlaps the end of the first.
3. Set their tempos to match, and zoom in to line up the beats.
4. Automate the crossfader across the overlap.
5. Press Space to listen, then export from the ☰ menu.

## Status

Every planned feature is built, but Mixtape is still young: the sound needs more listening tests, and Windows has had little hands-on testing. [PROJECT_STATE.md](PROJECT_STATE.md) lists what's working and the known limitations.

## For developers

Mixtape is written in Rust, as a workspace with one crate per layer, so the UI can be replaced without touching the rest:

| Crate | Role |
|---|---|
| [`core`](crates/core) | Project model, editing rules, undo and redo |
| [`engine`](crates/engine) | Real-time playback and rendering |
| [`io`](crates/io) | Decoding, BPM detection, export, saving and loading |
| [`video`](crates/video) | Visual effects for the music video export |
| [`ui`](crates/ui) | The egui front end |

Run the tests with `cargo test --workspace`. See [AGENTS.md](AGENTS.md) for the full requirements and architecture.
