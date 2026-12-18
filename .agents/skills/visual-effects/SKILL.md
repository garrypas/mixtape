---
name: visual-effects
description: How Mixtape's MP4 music-video export draws its visual effects (Kaleidoscope, Tunnel, Aurora and so on, like Windows Media Player's visualisations), follows the beat and energy of the mix, picks an effect and look per song, mixes between them, and draws the song captions with cover art. Use before any work on the dj-video crate, its GLSL shaders, the MP4 export, or when effects look wrong, flicker, feel flat, draw nothing, or fall out of time with the music. Covers flash-safety limits, recipes that make an effect feel good, and how to see one.
---

# Visual effects (MP4 export)

Ported from the Playlists app's visualiser (github.com/garrypas/playlists, `.claude/skills/visual-effects`, `src/renderer/src/visuals/`), whose WebGL effects were tuned by eye. Here they run offline on the GPU with wgpu, one frame at a time, from the rendered mix.

If the code and this file disagree, the code wins: say so, and fix this file in the same task.

## Rules
1. **Flash safety comes first.** See below. It limits every other choice.
2. **Energy is movement, not brightness.** When an effect feels flat, make it move more on the beat and in lively passages. Don't make it flash.
3. **Look at it.** The naga test only proves a shader compiles. A shader isn't done until you've rendered it and looked at the pictures (see "Seeing it").
4. **Never change what's heard.** The video is drawn from the exported audio; the audio is the same as an audio export.

## Files
| File | Role |
|---|---|
| `crates/video/src/effects.rs` | The shaders (GLSL 450, compiled by wgpu's naga): `PRELUDE` (inputs and helpers), `MAIN`, `EFFECTS`; test that each compiles and validates |
| `crates/video/src/levels.rs` | `Analyser` (FFT 2048, Blackman, dB per bin, like Web Audio's analyser) and `MusicFollower` (spectrum → `Levels`) |
| `crates/video/src/motion.rs` | `MotionFollower` (levels → `Motion`), `tempo_factor` |
| `crates/video/src/plan.rs` | `songs` (from the project), `reigns`, `scene`, `looks` (effect + variation per song), `mix_share`, caption timing |
| `crates/video/src/caption.rs` | The lower-third caption, drawn on the CPU (ab_glyph, egui's Ubuntu Light font) |
| `crates/video/src/gpu.rs` | wgpu: per-effect ping-pong frames, the present pass (mix two effects, caption over, fade), readback |
| `crates/video/src/lib.rs` | `Visualiser`: feeds audio in a frame at a time, returns RGBA frames; `RESOLUTIONS`, `FRAME_RATES` |
| `crates/video/examples/stills.rs` | Renders every effect with a made-up 120 BPM song, saves pictures, prints speed and brightness |
| `crates/io/src/video.rs` | `VideoEncoder`: FFmpeg, raw RGBA on stdin + the WAV, H.264 + AAC MP4 |
| `crates/io/src/tags.rs` | `read_tags`: title, artist, album, cover art (JPEG/PNG, with limits) |
| `crates/ui/src/video_export.rs` | The export job: audio to a temp WAV, then frames → encoder; caption text from tags or the file name |

## The export, step by step
1. The mix is rendered (same `Renderer` as playback and audio export, fades included) to a temporary 24-bit WAV.
2. `dj_video::songs` groups the project's clips into songs: consecutive clips of the same file (gap < 0.5 s, either track) are one song. Each gets its playing tempo (target BPM, else override, else detected) and a beat-grid origin (the source's downbeat mapped to the timeline).
3. For each frame (`1/fps` apart) the `Visualiser` takes that frame's audio, analyses the last 2048 samples (mono), updates levels and motion, works out the scene, and draws.
4. Frames go to FFmpeg as raw RGBA with the WAV as the second input: the hardware encoder if chosen (`Ffmpeg::h264_hardware`: `h264_videotoolbox -allow_sw 0` on macOS; `h264_nvenc`, `h264_qsv`, `h264_amf`, `h264_mf -hw_encoding 1` on Windows, the first that passes a test encode at startup) in NV12 at about 0.2 bits a pixel; else libx264 (`-preset fast -crf 19`, yuv420p), else another encoder at about 0.12 bits a pixel (NV12); BT.709, AAC at the chosen bitrate, `+faststart`. Written to `<name>.mp4.part`, renamed when done.

Speed on an M3 Max: 600–1000 frames a second drawn at 720p; with libx264 a 2-minute 720p30 export took about 10 s. 1080p and 4K are slower with libx264, which loads every core (loud fans): 20 s of 1080p30 took 38.6 s CPU / 3.5 s wall with libx264 against 4.5 s CPU / 1.8 s wall with VideoToolbox at 0.2 bits a pixel (and a smaller file). Quick Sync accepts only NV12, which is why hardware encoders get NV12.

## From sound to picture
- **Levels** (`MusicFollower::update`), all 0–1: `bass` (30–150 Hz), `mid` (to 2.5 kHz), `treble` (to 12 kHz), rise 0.1 s, fall 0.7 s; `energy` (power over 0.5 s across 18 dB; rise 0.5 s, fall 1.4 s); `beat`, which jumps to 0.25–1 (higher with more energy) and fades in about 0.16 s. Levels are relative to the loudest lately, which sinks 0.15 dB a second. Same constants as Playlists.
- **Beats follow the song's tempo.** Unlike Playlists (which only listens), each song with a known BPM pulses on its beat grid, so the pulses keep its tempo; a grid beat pulses only when something is audible. Without a BPM, beats come from the sound (lows or mids jumping above their recent level). The grid is nudged towards the beats heard (each onset within a quarter beat moves it 15% of the way; at most half a beat), which fixes a missing or slightly off downbeat. Measured on a real mix: 133 and 125 BPM songs pulsed at 138 and 129 (30 fps quantises the period to whole frames).
- **Motion** (`MotionFollower::update`): `phase` (the clock everything moves by: about 0.12/s in silence, 2.5–3/s at full energy, leaping on beats; the energy term is scaled by `tempo_factor`, BPM/120 clamped to 0.85–1.12), `kick`, `swing` (alternates each beat), `ripple`/`rippleStrength` (a shock wave from each beat).

## Songs, looks and mixes
- **Reigns** (`plan::reigns`): the song in charge is the latest to start of those playing; in a gap, the last one stays. If a later song ends while an earlier one plays on, the earlier one takes back over (quick fade).
- **A different picture per song** (`plan::looks`, seeded per export from the clock, so every export differs): effects are dealt like cards (all used once before any repeats, never the same twice in a row), and each song gets a random `tint` (added to every `hue()`), `variant` (each effect's own counts: mirrors, petals, arms, tiles, spirals), `flip` (mirrored), `zoom` (0.85–1.2) and `phase_offset`. Effects with their own palette (Night drive, Ripples, Aurora) cancel most of the tint: `hue()` adds `tint`, so they pass `x - tint` plus a small sway.
- **Mixes**: when a song starts while the one in charge is still playing for at least 1 s more, the effects mix over the overlap (`mix_share`, from Playlists' `blend.ts`: a fade, with cuts on the incoming song's beats that show it 1, then 2, then 3 beats in 4; the first eighth only fades). A song inside a longer one mixes in over at most half its length. No overlap, or a resume: a 1 s fade. Each effect keeps its own trails (frames are per song).
- **Captions** (`caption_times`): shown when a song first takes over, halfway through the mix into it (or 3 s in without one), for 8 s with 0.8 s fades; never before 2 s into the export (or half the fade-in, with fades on), only if at least 4 s of it fit before the song ends or the next caption. Text: tags (title, artist or album artist; the album isn't shown), else the file name (`Artist - Title` is split). Artwork: the front cover (else the first picture), cropped square, beside the text. White Ubuntu Light, a soft offset shadow, and a gradient darkening the bottom 45% of the picture. Long lines end in "…". Non-Latin scripts the font lacks show as boxes.
- **Fades**: with the export's fade option on, the picture fades linearly from and to black over the same 15 s (at most half the range) as the audio, caption included.

## Flash safety
More than three flashes a second can trigger seizures in people with photosensitive epilepsy. These limits lower the risk; the video hasn't been tested against a photosensitivity standard, so don't claim it has.
- `MIN_BEAT_GAP` (0.35 s, `levels.rs`): faster music pulses on every other beat (a 180 BPM grid pulses 1.5 times a second). Never lower it.
- Mix cuts: `MIN_CUT_GAP` (0.35 s): above about 171 BPM, cuts fall on every other beat.
- While a mix cuts on the beat, the shaders get `beat` 0 (`kick` still moves): cuts and beat flashes together would flash too often.
- In shaders, `kick` is for movement only; light things with `beat`.
- `wave()` changes completely every frame: only thin lines, small amplitude (Electric 0.07, Night drive 0.12, Scope 0.1–0.15, Aurora 0.03).
- Repeating patterns: a bold row or tile passing a point more than about three times a second counts. With `phase` up to about 3 a second, keep `fract(... + phase * k)` patterns at k ≤ 0.8, and `sin(... - phase * k)` at k ≤ 5 (Ripples uses 2.4).
- Stills example, 120 BPM (mean luma of 0–255 over 2 s): most effects pulse about 4 times (once a beat). The biggest swings are Tunnel (32–114) and Kaleidoscope (39–87); calm those first if flashing is a worry. Effects with higher peak counts (Spirograph, Scope) swing only a few levels.

## Writing a shader
Add `Effect { id, name, shader }` to `EFFECTS`. Looks, mixes and the stills example pick it up. The shader defines `vec3 effect(vec2 p)`: `p` has the shorter side from −1 to 1 and **y up** (`MAIN` flips wgpu's top-left frag coords, and `before()` flips back when sampling). The picture is already mirrored/zoomed for the song's look before `effect` sees `p`.

| Input | Use |
|---|---|
| `phase`, `kick`, `swing` | Movement. Multiply `phase` by different small numbers per part, so it never visibly repeats |
| `bass`, `mid`, `treble`, `energy`, `beat` | Size and light |
| `variant` | 0–1 per song: counts and shapes (`floor(variant * 4.0)`) |
| `camera(p)` | `p` with the beat's zoom, sway and shock wave |
| `before(p)`, `keep(share)` | Last frame (trails), and how much to keep per 60th of a second, whatever the frame rate |
| `wave(x)` | The sound wave, for x 0–1 (256 samples, the latest 1024 at every 4th) |
| `mirrors`, `turn`, `hash`, `hue(t, shift)`, `glow()` | Kaleidoscope folding, rotation, noise, colour (with the song's tint), safe overall brightness |

GLSL for naga: `#version 450` style; uniforms are members of an unnamed block (use them by name); don't name a local after a uniform (`size` is one: the ported Starburst and Lava lamp renamed theirs); textures through `texture(sampler2D(tex, smoothly), uv)`, only in the prelude helpers; braces around `continue`/`if` bodies are safest.

**What works** (from Playlists): trails `max(before(q) * keep(0.97) - 0.003, 0.0)` then `max(trail, drawn)` (the subtraction stops 8-bit ghosts); sample a slightly shrunk `p` to stream outwards, grown to pull inwards (Vortex); glowing lines `width / (distance + softness)`; `0.5 + 0.5 * energy` so quiet passages dim.
**What goes wrong**: `before(camera(p))` compounds the camera every frame (use plain `p`); trails drawn through `camera` curl; light adding up to white; too much fine detail shimmers; hue drifting with `phase` in a scene with its own colours (the first Ripples went green: use a `sin` sway).

## Seeing it
```
cargo run -p dj-video --release --example stills -- <folder> [effect id...]
```
Saves `<id>-a.png` (3 s, caption fading in), `<id>-b.png` (5.5 s, caption shown) and `<id>-mix.png` (9 s, mid-mix into the next effect) at 1280×720, and prints frames per second and the 4–6 s brightness (luma) range and peaks. Read the pictures. To see many at once: `ffmpeg -i a.png -i b.png ... -filter_complex xstack=... -pix_fmt rgb24 sheet.png` (without `-pix_fmt rgb24` the sheet shows false banding). It needs a GPU, so it can't run in CI; the naga test does.

All 17 effects were looked at this way on an M3 Max (Metal). Windows (DX12/Vulkan) hasn't been checked by eye.

## Tests
- `effects.rs`: every shader parses and validates with naga (no GPU; runs in CI).
- `levels.rs`: one pulse a beat from the sound; grid beats keep the tempo and the flash limit; silence.
- `motion.rs`: lively vs calm and the clock's top speed; tempo factor.
- `plan.rs`: looks deal every effect, seeds repeat; scenes, mixes and gaps; resuming an earlier song; cuts on the beat; caption timing.
- `caption.rs`: drawn low down, long names cut short.
- `io/video.rs`: encodes a short MP4 when FFmpeg with H.264 is installed; a dropped encoder leaves nothing; refuses to overwrite a source.

## Recipes
- **Add an effect:** write it, `cargo test -p dj-video`, run the stills example, fix what it shows, run it again.
- **More or less energy everywhere:** `motion.rs` and `camera()`; recheck Tunnel and Night drive's road against the pattern limit.
- **Out of time with the music:** check the song's BPM and downbeat (the `analyse` example prints them) and the nudging in `Visualiser::next_frame`.
- **An effect is black:** the naga test prints the compile error.

## Keeping this file current
Update it in the same task when a change alters levels, motion, limits, shader inputs, looks, mixes, captions, the renderer, the encoder, the stills example or the tests, or teaches something about what looks good.
