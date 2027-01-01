---
name: security-checklist
description: Mixtape's security checklist: its trust boundaries (project files, audio files, plugins, FFmpeg, settings), the rules each must follow, and how to audit dependencies. Use after implementing any feature or change, before calling it done, and when adding a dependency.
---

# Security review

Run this after every feature or change, before reporting it done. Fix what it finds in the
same change; record anything accepted (with the reason) below or in `.cargo/audit.toml`.

## 1. Dependencies

- `cargo audit` (install once: `cargo install cargo-audit --locked`). It must report no
  vulnerabilities. CI's `security-audit` job runs it on every push.
- New or bumped crate: prefer maintained, widely used crates; check `cargo audit` after.
- Yanked or unsound warnings: `cargo update -p <crate>` first. If no fix exists, check
  whether the affected API is reachable, and if not, add it to `.cargo/audit.toml` with the
  reason and date.

## 2. Trust boundaries (what an attacker controls)

A `.djmix` project or an audio file can come from anyone (shared mixes, downloads). Treat
them as hostile: opening one must never run code, write files, or crash the app.

| Input | Where it's handled | Rules |
|---|---|---|
| Project file (`.djmix`) | `io/project_file.rs` → `Project::validate`, `Project::normalise` (core) | Size cap before reading. Every new field from the file: range-check it in `validate`, or force it to a safe value in `normalise`. Nothing read from the file may be used as an allocation size, loop count, or `clamp` bound without a check (`f64::clamp` panics if min > max). |
| Plugin references in a project | `plugins/lib.rs` `Host::find` | Plugins are resolved by format + ID against the locally scanned catalogue, **never** by a path from the project. Keep it that way. Plugin state from the file goes only to that plugin's own `set_state`. |
| Source paths in a project | `project_file.rs`, `io/decode.rs`, `io/stream.rs` | Only ever opened read-only and decoded as audio. Never written (see AGENTS.md: source files are never modified), never executed, never copied elsewhere. Export refuses to overwrite a source. |
| Audio files | Symphonia (`decode.rs`, `stream.rs`) | Decode errors are errors, not panics. Don't trust header values (frame counts, rates, channels) for allocation sizes. |
| Tags and cover art in audio files | `io/tags.rs`, drawn by `video/caption.rs`, written to the tracklist by `io/tracklist.rs` | Tracklist lines: control characters replaced (one song per line), at most 300 characters. Text: control characters removed, at most 200 characters, only ever drawn or written as text (never a path, command or format string). Pictures: JPEG/PNG only, at most 32 MB, 6000 px a side and 256 MB to decode (`image::Limits`), then shrunk to 600 px. Anything unreadable is just left out. |
| External processes (FFmpeg, VST3 scan child) | `io/ffmpeg.rs`, `io/export.rs`, `io/video.rs`, `plugins/scan.rs` | `Command` with separate args, never a shell. Only absolute executable paths (skip relative PATH entries). Output files passed to FFmpeg as `file:<path>`. Child output parsed defensively, with a timeout. Video export: the encoder names come from a fixed list (the hardware probe runs FFmpeg with fixed arguments and the `lavfi` colour source, writing to the null muxer), the audio input is a WAV this app wrote (in the temp folder, deleted afterwards) and is also passed as `file:<path>`. |
| Settings, plugin cache | `io/settings.rs`, `plugins/scan.rs` | Local to the user; a parse failure falls back to defaults. Values a dialog offers from a fixed list (video size, frame rate) are reset to the default if they aren't one of them. |

## 3. Code checks for the change

- `unsafe` (plugin hosting, audio callback): every block has a comment on why it's sound;
  pointers and lengths from plugins are bounds-checked.
- No `unwrap`/`expect`/indexing on data from a file or another process.
- Files written atomically (temp file + rename) and never over a source file.
- No secrets, tokens or personal paths in code, tests, logs or the project file.
- Release signing: entitlements stay minimal (`packaging/macos/entitlements.plist`); don't add
  any without a reason recorded in the `plugin-hosting` skill.

## 4. Record

If the change adds a new input, process, or boundary, add it to the table above.

## Audit notes

- Expected warnings: ttf-parser, zbus_names, zvariant and zvariant_derive are unmaintained. They're warnings only and don't fail the audit.
- zbus/zvariant come only from egui's Linux accessibility support (accesskit_unix) and aren't built for macOS or Windows, but the audit checks the whole lockfile. Fix their advisories with a semver-compatible `cargo update -p zbus -p zvariant`.
- Don't keep a log of reviews here: git history has it.
