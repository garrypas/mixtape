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
| `crates/video/src/effects/mod.rs` | `Effect`, `Batch`, `PRELUDE` (inputs and helpers, GLSL 450 compiled by wgpu's naga), `SCENES` (helpers shared by the scene batches), `MAIN`, `source`, `EFFECTS` (Rave, Club, Nature, Rock, joined at first use); test that each compiles and validates |
| `crates/video/src/effects/rave.rs` | The Rave batch's shaders (`EFFECTS`) |
| `crates/video/src/effects/club.rs` | The Club batch's shaders (`EFFECTS`) and their own `PRELUDE` (the dancer) |
| `crates/video/src/effects/nature.rs` | The Nature batch's shaders (`EFFECTS`) and their own `PRELUDE` (`fbm`, `stars`, `trip`, `sky`) |
| `crates/video/src/effects/rock.rs` | The Rock batch's shaders (`EFFECTS`) and their own `PRELUDE` (`smoke`, `stage`, `rocker`, `arm`, `guitar`) |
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
- **Batches and the export's choice**: effects come in four batches (`Batch`): **Rave** (the 17 abstract patterns) and **Club** (15 scenes: Dancer, Cocktail bar, Dancefloor, Hands up, Mirror ball, Glow sticks, Acid smiley, Decks, Sound system, Main stage, Sunset terrace, Laser sky, Bottle service, Silent disco, Lights up) and **Nature** (12 trippy landscapes: Flower field, Ocean, Nebula, Desert, Forest, Mountains, Jellyfish, Mushroom glade, Galaxy, Planetrise, Sunflower, Butterflies) and **Rock** (10 scenes: Guitar solo, Drum kit, Amp wall, Singer, Strings, Horns up, Stadium, Pyro, Light rig, Crowd surfer). The export dialog has an **Effects** drop-down choosing one batch (`ui/files.rs`, `effect_batch`; saved as `VideoPrefs::effects`, `"rave"`, `"club"`, `"nature"` or `"rock"`, unknown → Rave); individual effects can't be picked. `Batch::effects()` gives the batch's indices, `VideoPlan::effects` carries them and `looks` deals only those (empty means all).
- **Mixes**: when a song starts while the one in charge is still playing for at least 1 s more, the effects mix over the overlap (`mix_share`, from Playlists' `blend.ts`: a fade, with cuts on the incoming song's beats that show it 1, then 2, then 3 beats in 4; the first eighth only fades). A song inside a longer one mixes in over at most half its length. No overlap, or a resume: a 1 s fade. Each effect keeps its own trails (frames are per song).
- **Captions** (`cues`, then `caption_times`): due once the faders (`Faders`) have favoured a song for 3 s (`CAPTION_AFTER`): of the songs playing and above −60 dB, the loudest through crossfader curve × volume fader (`fader_gain`) × channel gain, as the renderer applies them; within 1 dB (`LEVEL_TIE_DB`), the side the crossfader leans to, then the newest song. So volume-fader mixes (crossfader centred) and crossfader mixes both work. Followed in 10 ms steps (coarser past ~5.5 h, capped at 2M steps). Not shown again for the same file within 3 minutes (`CAPTION_REPEAT`) of its last shown caption. The tracklist (`chapter_times`) is built from `caption_times`, so chapters and captions agree. Captions show for 8 s with 0.8 s fades; never before 2 s into the export (or half the fade-in, with fades on), only if at least 4 s of it fit before the song ends or the next caption. Text: tags (title, artist or album artist; the album isn't shown), else the file name (`Artist - Title` is split). Artwork: the front cover (else the first picture), cropped square, beside the text. White Ubuntu Light, a soft offset shadow, and a gradient darkening the bottom 45% of the picture. Long lines end in "…". Non-Latin scripts the font lacks show as boxes.
- **Fades**: with the export's fade option on, the picture fades linearly from and to black over the same 15 s (at most half the range) as the audio, caption included.

## Club scenes
Silhouettes against coloured light. Shared helpers in `SCENES` (`effects/mod.rs`, added after the main `PRELUDE` for Club, Nature and Rock): `limb` (tapered capsule), `blob` (ellipse), `rect`, `smin` (smooth union), `neon(h)` (a saturated colour), `noise` (value noise: smoke, water, flames), `dir(t)` (0 up, clockwise), `cone` (a spotlight through haze), `lamp(x, shift)`, `person(p, arms, sway)` (a crowd member, head at the origin). In `club::PRELUDE`: `dancer(p, sway, bob, lift, style)` (a woman in a dress, about 1 tall, feet at the origin: hips sway with `swing`, knees bend with `kick`, arms with `lift`; `style` puts her left hand on her hip or up).
- **Colour**: `lamp(x, shift)` gives a saturated colour that changes as `x`'s whole part changes (blending over the last fifth). Scenes use two: `lamp(phase * 0.25, 0.0)` and `lamp(phase * 0.25, 0.45)`. Two lamps with different seeds came out the same colour (all green): give them the same `x` and a hue shift instead. Keep `x` ≤ 0.3 × `phase` (at most about one change a second).
- **Draw a silhouette**: `d = dancer(...) * scale`, then `mix(col, vec3(0.005) + light * smoothstep(-0.02, 0.0, d), smoothstep(px, -px, d))` with `px = 2.5 / min(size.x, size.y)` (anti-aliasing); the `smoothstep(-0.02, 0, d)` term is the rim light. Mirror a figure with `at.x *= side` and pass `swing * side`.
- **Crowds**: per row, check the cell and both neighbours (arms reach across), and `min` with `q.y - shoulderLine` so the row is one solid mass. Make the back row lighter (lit haze) than the front, or the rows merge.
- **Lit floors** change tile patterns on `floor(phase * 0.3)` with a short blend; fade far tiles (`smoothstep(14, 5, z)`) or they shimmer at the horizon.
- Out-of-focus lights (bokeh) must stay inside their grid cell (radius + jitter < 0.5), or they're clipped square.
- **Things held in a hand** (glow sticks): work out the hand the way `person()` does (`t = mix(2.8, 0.3, raised) + 0.25 * sway`, elbow `(0.14, -0.22) + 0.25 * dir(t)`, hand `elbow + 0.23 * dir(t - 0.3 - 0.2 * sway)`, x mirrored by side), then draw from there.
- **Dark scenes**: silhouettes need something lighter behind them (stage haze, a sky, a glow): against near-black only their rims show. Glow sticks, Bottle service and Silent disco were all too dark at first.
- **Iconic but generic**: no logos, brands or real people (no record labels, club names, DJ likenesses); the smiley, turntables, speakers, glow sticks and so on are generic.
- Stills (120 BPM, luma 4–6 s): Dancer 14–35, Cocktail bar 24–28, Dancefloor 24–34, Hands up 18–37, Mirror ball 14–21, Glow sticks 9–12, Acid smiley 56–65, Decks 21, Sound system 18–19, Main stage 15–23, Sunset terrace 64–65, Laser sky 11–19, Bottle service 45–51, Silent disco 20–23, Lights up 19–33. Bottle service and Decks count many small peaks (sparks, meters) that swing only a level or two.

## Nature scenes
Landscapes made trippy for house and dance. `nature::PRELUDE`: `fbm(p)` (5 octaves of `noise`), `stars(p, share, radius)` (radius in grid cells), `trip(p, amount)` (space swaying, more with energy; 0.012–0.02 is enough), `sky(p, sun, low, high)` (waving bands plus 12 rays turning round the sun).
- **Make it trippy with movement and colour, not flashes**: layers that drift at different speeds (parallax, `phase * 0.015–0.05`), things that breathe with `bass`/`kick` (sun, caps, bells), `lamp(phase * 0.15, …)` colours (slower than the club scenes' 0.25: the skies are big).
- **Waves and hills**: fill below a sum of sines per layer, back to front. Don't swell big areas with `kick` (the first Ocean pulsed 16 times in 2 s: use `bass`).
- **Shading a ridge** (dunes): a hard light/shade switch on the slope's sign makes vertical columns; blend by `clamp(slope * 40, -1, 1)` and darken with depth below the crest.
- **Haze over far layers**: mix towards a plain sky gradient, not the sky with its sun and rays, or the sun shows through the mountains.
- **Reflections** (the lake): mirror with a stretch (`lake + (lake - y) * 1.8`) so the water reflects the sky, not only the dark near ridge.
- Don't use `pow` on a value that can be negative (undefined in GLSL): square it.
- Stills (120 BPM, luma 4–6 s): Flower field 67–80 (the sky's colour changing), Ocean 40–41, Nebula 17–22, Desert 65–72, Forest 13–23, Mountains 42–43, Jellyfish 14–15, Mushroom glade 22–24, Galaxy 11–12, Planetrise 8–11, Sunflower 51–54, Butterflies 89–91.

## Rock scenes
A rock show in warm stage colours. `rock::PRELUDE`: `smoke(p)` (drifting haze, 0–1: multiply beams by it), `stage(shift)` (a lamp pulled 30% towards amber), `rocker(p, lean, bob, headbang)` (a player, legs apart, long hair, feet at the origin, about 1 tall; no arms), `chestOf`/`headOf` (where to hang arms and mics), `arm(p, from, to, bend)`, `guitar(p, at, t)` (body at `at`, neck along `dir(t)`).
- **Players**: draw body, then guitar, then arms, each with its own rim light, so the guitar reads against the body and the hands sit on top. Headbang and knee bend with `kick`; lean with `swing`; the fret hand runs up the neck with a slow `sin(phase)`.
- **Things hit on the beat** (drum sticks, fists): angle by `kick` for one hand and `abs(swing)` for the other, so they alternate.
- **Strings**: `wave()` drives them, so keep the amplitude about 0.02 (thin lines only). Fret positions are `L * (1 - 2^(-n/12))`; find the space a point is in with `ceil` of the index, not the nearest fret, or the markers are cut in half.
- **Hands making shapes** (the horns): compute the hand as `person()` does (see Club scenes) and add fingers along the forearm; they need to be about 0.15 long and 0.016 thick (crowd units) to read.
- Stills (120 BPM, luma 4–6 s): Guitar solo 15–18, Drum kit 26–31, Amp wall 27–29, Singer 19–22, Strings 27–32, Horns up 13–16, Stadium 15–16, Pyro 19–28 (flames on the beat in lively passages), Light rig 13–16, Crowd surfer 13–27.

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
Add `Effect { id, name, batch, shader }` to its batch's file (`effects/rave.rs`, `club.rs`, `nature.rs` or `rock.rs`); a new batch gets its own file, a `Batch` variant, and a place in `EFFECTS` (`effects/mod.rs`). Appending keeps earlier effects' indices. Looks, mixes and the stills example pick it up. The shader defines `vec3 effect(vec2 p)`: `p` has the shorter side from −1 to 1 and **y up** (`MAIN` flips wgpu's top-left frag coords, and `before()` flips back when sampling). The picture is already mirrored/zoomed for the song's look before `effect` sees `p`.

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

All 54 effects (17 Rave, 15 Club, 12 Nature, 10 Rock) were looked at this way on an M3 Max (Metal). Windows (DX12/Vulkan) hasn't been checked by eye.

## Tests
- `effects/mod.rs`: every shader parses and validates with naga (no GPU; runs in CI).
- `levels.rs`: one pulse a beat from the sound; grid beats keep the tempo and the flash limit; silence.
- `motion.rs`: lively vs calm and the clock's top speed; tempo factor.
- `plan.rs`: looks deal every effect, seeds repeat, only the chosen effects are used; the batches split the effects between them; scenes, mixes and gaps; resuming an earlier song; cuts on the beat; caption timing (crossfader, volume faders, 3-minute repeat, tracklist agreeing).
- `caption.rs`: drawn low down, long names cut short.
- `io/video.rs`: encodes a short MP4 when FFmpeg with H.264 is installed; a dropped encoder leaves nothing; refuses to overwrite a source.

## Recipes
- **Add an effect:** write it, `cargo test -p dj-video`, run the stills example, fix what it shows, run it again.
- **More or less energy everywhere:** `motion.rs` and `camera()`; recheck Tunnel and Night drive's road against the pattern limit.
- **Out of time with the music:** check the song's BPM and downbeat (the `analyse` example prints them) and the nudging in `Visualiser::next_frame`.
- **An effect is black:** the naga test prints the compile error.

## Keeping this file current
Update it in the same task when a change alters levels, motion, limits, shader inputs, looks, mixes, captions, the renderer, the encoder, the stills example or the tests, or teaches something about what looks good.
