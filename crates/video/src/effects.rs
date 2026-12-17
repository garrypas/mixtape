//! The visual effects, as GLSL fragment shaders (compiled by wgpu through naga). Ported from
//! the Playlists app's WebGL effects, plus some new ones; see the `visual-effects` skill.
//!
//! Each defines `vec3 effect(vec2 p)`: the colour at `p`, where the shorter side of the picture
//! runs from -1 to 1 and y points up. They share these inputs:
//!   phase, kick, swing   how the picture moves with the music, see `Motion`
//!   camera(p) `p` pushed, swayed and rippled by the beat; use it for what's drawn, not for `before`
//!   bass, mid, treble, energy, beat   see `Levels`
//!   before(p) the last frame at `p`, for trails; `keep(x)` is how much of it to keep, given the
//!             share kept per 60th of a second
//!   wave(x)   the sound wave itself, -1 to 1, for x from 0 to 1
//!   variant   0-1, chosen per song: effects use it for counts (mirrors, petals, arms)
//! Per song, the picture is also tinted (`hue`), mirrored and zoomed, so no two songs look alike.
//! `kick` is for movement only: light things with `beat`, which is held back while a mix cuts
//! between effects. Full-screen brightness changes must stay gentle (`glow`).

pub struct Effect {
    /// Stable name, for tests and the stills example.
    pub id: &'static str,
    pub name: &'static str,
    pub shader: &'static str,
}

/// The inputs, in the order of the uniform block (std140: a vec2, then floats, padded to 80 bytes).
pub const PRELUDE: &str = r#"#version 450
layout(set = 0, binding = 0) uniform Inputs {
  vec2 size;
  float phase;
  float kick;
  float swing;
  float ripple;
  float rippleStrength;
  float seconds;
  float bass;
  float mid;
  float treble;
  float energy;
  float beat;
  float tint;
  float variant;
  float flip;
  float zoom;
};
layout(set = 0, binding = 1) uniform texture2D lastFrame;
layout(set = 0, binding = 2) uniform texture2D soundWave;
layout(set = 0, binding = 3) uniform sampler smoothly;
layout(location = 0) out vec4 outColor;
const float TAU = 6.2831853;

mat2 turn(float a) { float c = cos(a), s = sin(a); return mat2(c, -s, s, c); }
float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
vec3 hue(float t, vec3 shift) { return 0.5 + 0.5 * cos(TAU * (t + tint + shift)); }
float wave(float x) { return texture(sampler2D(soundWave, smoothly), vec2(x, 0.5)).r * 2.0 - 1.0; }
vec3 before(vec2 p) {
  vec2 s = vec2(p.x * flip, p.y) * zoom * min(size.x, size.y) / size;
  vec2 uv = (s + 1.0) * 0.5;
  return texture(sampler2D(lastFrame, smoothly), vec2(uv.x, 1.0 - uv.y)).rgb;
}
float keep(float share) { return pow(share, seconds * 60.0); }
float glow() { return 0.5 + 0.4 * energy + 0.22 * beat; }
vec2 camera(vec2 p) {
  p = turn(swing * 0.2) * p * (1.0 - 0.17 * kick) + 0.07 * energy * vec2(sin(phase * 0.8), cos(phase * 0.63));
  float r = length(p) + 0.001;
  float d = r - ripple;
  return p - p / r * 0.13 * rippleStrength * exp(-d * d * 30.0);
}
vec2 mirrors(vec2 p, float count) {
  float wedge = TAU / count;
  float a = mod(atan(p.y, p.x), wedge);
  a = abs(a - wedge * 0.5);
  return length(p) * vec2(cos(a), sin(a));
}
"#;

pub const MAIN: &str = r#"
void main() {
  vec2 at = vec2(gl_FragCoord.x, size.y - gl_FragCoord.y);
  vec2 p = (at * 2.0 - size) / min(size.x, size.y);
  p = vec2(p.x * flip, p.y) / zoom;
  outColor = vec4(clamp(effect(p), 0.0, 1.0), 1.0);
}
"#;

/// The full fragment shader for an effect.
pub fn source(effect: &Effect) -> String {
    format!("{PRELUDE}{}{MAIN}", effect.shader)
}

pub const EFFECTS: &[Effect] = &[
    Effect {
        // Chips of coloured glass tumbling between mirrors.
        id: "kaleidoscope",
        name: "Kaleidoscope",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p);
  float r = length(p);
  vec2 q = mirrors(turn(phase * 0.12) * p, 8.0 + 2.0 * floor(variant * 4.0));
  q = abs(turn(0.6 + 0.3 * sin(phase * 0.17)) * q - vec2(0.35 + 0.1 * bass, 0.12));
  q = q * (2.6 - 0.5 * kick + 0.3 * swing) + vec2(phase * 0.2, sin(phase * 0.21));
  vec2 cell = floor(q);
  vec2 local = fract(q);
  vec2 nearestCell = cell;
  float nearest = 9.0;
  float second = 9.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      vec2 side = vec2(float(x), float(y));
      float seed = hash(cell + side);
      vec2 chip = side + 0.5 + 0.42 * sin(phase * 0.5 + TAU * vec2(seed, fract(seed * 17.0))) - local;
      float d = dot(chip, chip);
      if (d < nearest) { second = nearest; nearest = d; nearestCell = cell + side; }
      else if (d < second) { second = d; }
    }
  }
  float seed = hash(nearestCell + 3.7);
  float edge = sqrt(second) - sqrt(nearest);
  vec3 glass = hue(seed * 0.8 + phase * 0.02, vec3(0.0, 0.36, 0.62));
  glass = mix(glass * glass, vec3(1.0, 0.93, 0.8), 0.45 * smoothstep(0.75, 0.0, sqrt(nearest)) * seed);
  glass *= 0.35 + 0.75 * smoothstep(0.0, 0.22, edge);
  glass *= 1.0 + 0.9 * beat * step(0.68, fract(seed * 7.0)) + 0.4 * treble * step(0.8, seed);
  return glass * glow() * (1.25 - 0.35 * r);
}"#,
    },
    Effect {
        // The sound wave bent into a mirrored flower, its trails blooming outwards.
        id: "bloom",
        name: "Bloom",
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = camera(p);
  float r = length(q);
  float a = abs(fract(atan(q.y, q.x) / TAU * (4.0 + floor(variant * 4.0)) + phase * 0.05) * 2.0 - 1.0);
  float petal = 0.26 + 0.1 * bass + 0.2 * kick + 0.2 * a * sin(phase * 0.6) + 0.42 * wave(a * 0.5 + 0.02);
  float outer = 0.0035 * energy * energy / (abs(r - 0.75 - 0.25 * kick + 0.3 * a * cos(phase * 0.45) - 0.3 * wave(0.9 - a * 0.4)) + 0.005);
  float line = 0.0055 / (abs(r - petal) + 0.0045);
  float inner = 0.003 / (abs(r - petal * 0.45) + 0.005);
  vec3 ink = hue(phase * 0.045 + a * 0.22 + r * 0.3, vec3(0.02, 0.3, 0.55));
  vec3 trail = before(turn(seconds * (0.5 * sin(phase * 0.2) + 1.6 * swing)) * p * (1.0 - seconds * (0.3 + 1.3 * energy + 2.2 * kick)));
  trail = max(trail * keep(0.975) - 0.004, 0.0);
  return max(trail, (ink * line + ink.gbr * inner + ink.brg * outer) * (0.45 + 0.55 * energy + 0.2 * beat));
}"#,
    },
    Effect {
        // Flying down a twisting, tiled pipe.
        id: "tunnel",
        name: "Tunnel",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p) + (0.16 + 0.16 * energy) * vec2(sin(phase * 0.37), cos(phase * 0.29));
  float r = length(p) + 0.001;
  float depth = 0.55 / r;
  float tiles = 10.0 + 2.0 * floor(variant * 4.0);
  float a = atan(p.y, p.x) / TAU + (0.06 + 0.05 * energy) * sin(depth * 0.7 + phase * 0.3) + 0.04 * swing * depth;
  vec2 q = vec2(a * tiles + phase * 0.12, depth * 2.4 + phase * 0.8);
  q.x += 0.5 * mod(floor(q.y), 2.0);
  vec2 tile = vec2(mod(floor(q.x), tiles), floor(q.y));
  vec2 f = abs(fract(q) - 0.5);
  float face = smoothstep(0.5, 0.38, max(f.x, f.y));
  float seed = hash(tile + 0.5);
  vec3 c = hue(tile.y * 0.035 + seed * 0.16 + phase * 0.02, vec3(0.55, 0.78, 0.0));
  float lit = 0.2 + 0.3 * seed * mid + 0.4 * beat * step(0.7, seed) + 0.2 * treble * step(0.85, seed);
  float ring = smoothstep(0.35, 0.0, abs(fract(depth * 0.28 + phase * 0.35) - 0.5)) * bass;
  c = c * face * (lit + 0.25 * ring) + c * 0.04;
  return c * smoothstep(0.02, 0.5, r) * (0.55 + glow()) * (1.0 - 0.3 * smoothstep(0.6, 1.8, r));
}"#,
    },
    Effect {
        // Sparks streaming past, stretched into streaks when the music lifts.
        id: "starburst",
        name: "Starburst",
        shader: r#"
vec3 effect(vec2 p) {
  vec3 c = vec3(0.0);
  vec2 q = turn(phase * 0.08) * camera(p);
  for (int i = 0; i < 5; i++) {
    float layer = float(i);
    float near = fract(layer / 5.0 + phase * 0.16);
    vec2 s = q * mix(9.0, 0.5, near) + layer * 17.3;
    vec2 cell = floor(s);
    float seed = hash(cell);
    vec2 d = fract(s) - 0.5 - 0.32 * (vec2(seed, fract(seed * 31.0)) * 2.0 - 1.0);
    float spot = 0.018 + 0.02 * bass + 0.025 * beat;
    float spark = spot * spot / (dot(d, d) + 0.0004) * smoothstep(0.5, 0.15, length(d));
    vec3 tint = hue(seed * 0.5 + phase * 0.03, vec3(0.0, 0.14, 0.42));
    c += step(0.35, seed) * spark * tint * smoothstep(0.0, 0.25, near) * smoothstep(1.0, 0.8, near);
  }
  float r = length(p);
  c += hue(phase * 0.03 + 0.5, vec3(0.0, 0.14, 0.42)) * (0.012 + 0.05 * bass * energy) / (r + 0.12);
  vec3 trail = before(turn(seconds * (0.15 + 1.2 * swing)) * p * (1.0 - seconds * (0.4 + 2.4 * energy + 3.0 * kick)));
  trail = max(trail * keep(0.93 + 0.035 * energy) - 0.004, 0.0);
  return max(trail, c * (0.45 + 0.65 * energy + 0.2 * beat));
}"#,
    },
    Effect {
        // Oil on water: slow folds of colour that the bass pushes around.
        id: "oil",
        name: "Oil slick",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p);
  vec2 q = p * 1.15;
  for (int i = 1; i < 6; i++) {
    float n = float(i);
    q += (0.5 + 0.1 * bass + 0.14 * kick) / n * sin(n * q.yx * 1.35 + phase * vec2(0.31, 0.23) + n * vec2(1.7, 4.1) + 0.35 * swing);
  }
  float film = q.x * 0.32 + q.y * 0.22 + 0.05 * beat;
  vec3 c = hue(film + phase * 0.025, vec3(0.0, 0.2, 0.45));
  float fold = 0.5 + 0.5 * sin(q.x * 2.2 + q.y * 3.1);
  c = mix(c * c * 0.75, c, fold);
  float shine = pow(0.5 + 0.5 * sin(film * 19.0 + 2.0 * q.y), 14.0);
  c += shine * (0.12 + 0.35 * treble) * (1.0 - 0.6 * kick);
  return c * glow() * (1.1 - 0.25 * length(p));
}"#,
    },
    Effect {
        // A neon road at night, towards a setting sun behind hills shaped by the sound.
        id: "night-drive",
        name: "Night drive",
        shader: r#"
vec3 effect(vec2 p) {
  p = turn(swing * 0.06) * p * (1.0 - 0.06 * kick);
  float y = p.y + 0.12;
  float dusk = 0.09 * sin(phase * 0.03) - tint;
  vec3 pink = hue(dusk, vec3(0.0, 0.48, 0.17));
  vec3 blue = hue(dusk, vec3(0.42, 0.33, 0.0));
  if (y < 0.0) {
    float z = 0.42 / (0.03 - y);
    float x = p.x * z + 0.05 * (swing + sin(phase * 0.2)) * z * z * 0.35;
    vec2 cell = abs(fract(vec2(x * 1.6, z * 1.1 + phase * 0.75)) - 0.5);
    vec2 blur = vec2(0.02 + 0.012 * z, 0.025 + 0.03 * z);
    vec2 line = smoothstep(0.5 - blur * 1.6, vec2(0.5), cell);
    vec3 c = mix(blue * 0.1, pink, max(line.x, line.y) * (0.5 + 0.4 * energy));
    return c * exp(-z * 0.16) + pink * 0.3 * exp(y * 14.0);
  }
  vec3 c = mix(pink * 0.42, blue * 0.1, smoothstep(0.0, 0.9, y));
  vec2 stars = floor(p * 60.0);
  c += step(0.985, hash(stars)) * smoothstep(0.35, 0.9, y) * (0.3 + 0.4 * treble) * smoothstep(0.5, 0.1, length(fract(p * 60.0) - 0.5));
  float d = length(vec2(p.x, y - 0.42));
  float radius = 0.36 + 0.07 * kick;
  float stripes = smoothstep(0.0, 0.03, abs(fract(y * 9.0 - phase * 0.15) - 0.5) - 0.25 + 0.45 * y);
  c = mix(c, mix(pink, vec3(1.0, 0.82, 0.35), smoothstep(0.1, 0.75, y)), smoothstep(radius, radius - 0.012, d) * stripes);
  c += pink * 0.22 * exp(-max(d - radius, 0.0) * 5.0) * (0.5 + 0.5 * energy);
  float far = abs(p.x);
  float hill = 0.05 + (0.1 + 0.1 * bass) * smoothstep(0.1, 1.3, far) * (1.0 + 0.6 * sin(far * 7.0)) + 0.12 * abs(wave(fract(far * 0.42))) * smoothstep(0.0, 0.5, far);
  c = mix(c, blue * 0.07, smoothstep(hill + 0.004, hill - 0.004, y));
  return c + blue * 0.005 / (abs(y - hill) + 0.006);
}"#,
    },
    Effect {
        // Blobs of glowing wax that swell with the beat, meet and part.
        id: "lava-lamp",
        name: "Lava lamp",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p);
  float field = 0.0;
  float warm = 0.0;
  for (int i = 0; i < 9; i++) {
    float n = float(i);
    vec2 at = vec2(n * 0.36 - 1.44 + 0.3 * sin(n * 2.4 + phase * (0.17 + 0.013 * n)), 0.8 * sin(n * 2.6 + phase * (0.23 + 0.021 * n)));
    vec2 d = p - at;
    d.y *= 0.85 + 0.15 * sin(phase * 0.5 + n);
    float blob = 0.2 + 0.07 * sin(n * 5.1) + 0.05 * bass + 0.05 * beat;
    float pull = blob * blob / (dot(d, d) + 0.004);
    field += pull;
    warm += pull * fract(n * 0.382);
  }
  warm /= field;
  float wax = smoothstep(0.92, 1.12, field);
  vec3 lit = hue(warm * 0.55 + phase * 0.02, vec3(0.0, 0.22, 0.5));
  vec3 inside = mix(lit * lit * 0.7, lit, smoothstep(1.0, 2.6, field)) + 0.22 * smoothstep(2.5, 9.0, field);
  vec3 outside = hue(phase * 0.02 + 0.55 + p.y * 0.12, vec3(0.0, 0.22, 0.5)) * (0.07 + 0.16 * smoothstep(0.3, 1.0, field));
  float rim = smoothstep(0.9, 1.1, field) * smoothstep(1.7, 1.1, field);
  return mix(outside, inside * (0.65 + 0.3 * energy), wax) + lit * rim * 0.3;
}"#,
    },
    Effect {
        // Shells bursting over each other, their sparks falling and fading.
        id: "fireworks",
        name: "Fireworks",
        shader: r#"
vec3 effect(vec2 p) {
  // Not through the camera: its sway would curl the sparks' trails.
  vec2 q = p * (1.0 - 0.05 * energy);
  vec3 c = vec3(0.0);
  for (int i = 0; i < 5; i++) {
    float n = float(i);
    float clock = phase * 0.14 + n * 0.2;
    float age = fract(clock);
    float shell = mod(floor(clock), 64.0) + n * 71.0 + floor(variant * 97.0);
    vec2 luck = vec2(hash(vec2(shell, 1.3)), hash(vec2(shell, 7.9)));
    vec2 d = q - vec2((luck.x - 0.5) * 2.4, luck.y * 0.9 - 0.3) + vec2(0.0, 0.5 * age * age);
    float spokes = 14.0 + floor(luck.x * 5.0) * 4.0;
    for (int ring = 0; ring < 2; ring++) {
      float layer = float(ring);
      float a = (atan(d.y, d.x) / TAU + luck.y + layer * 0.5 / spokes) * spokes;
      float seed = hash(vec2(mod(floor(a), spokes), shell + layer));
      float reach = (0.5 + 0.35 * luck.y) * (1.0 - 0.42 * layer) * (0.75 + 0.35 * seed) * (1.0 - exp(-4.5 * age));
      float across = (fract(a) - 0.5) / spokes * TAU * max(reach, 0.02);
      float off = length(vec2(across, length(d) - reach));
      float spark = 0.00022 / (off * off + 0.00012) * smoothstep(0.09, 0.02, off);
      vec3 tint = hue(luck.x + 0.16 * layer + 0.08 * seed, vec3(0.0, 0.33, 0.67)) + 0.25;
      c += tint * spark * smoothstep(0.0, 0.05, age) * smoothstep(1.0, 0.35, age) * (0.7 + 0.5 * treble * seed);
    }
  }
  vec3 trail = before(p * (1.0 - seconds * 0.12 * energy) + vec2(0.0, 0.1 * seconds));
  trail = max(trail * keep(0.955) - 0.003, 0.0);
  return max(trail, c * (0.5 + 0.5 * energy));
}"#,
    },
    Effect {
        // Endless folded lace, turning itself inside out.
        id: "fractal",
        name: "Fractal",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p);
  vec2 q = turn(phase * 0.05) * p * (0.95 + 0.25 * sin(phase * 0.09));
  vec2 fold = vec2(0.72 + 0.12 * variant + 0.1 * sin(phase * 0.07), 0.52 + 0.1 * cos(phase * 0.053) + 0.03 * kick);
  float nearest = 9.0;
  float line = 9.0;
  float glowing = 0.0;
  for (int i = 0; i < 5; i++) {
    q = abs(q) / clamp(dot(q, q), 0.12, 1.6) - fold;
    q = turn(0.35 + 0.1 * swing) * q;
    nearest = min(nearest, length(q));
    line = min(line, abs(q.x));
    glowing += exp(-7.0 * abs(dot(q, q) - 0.35));
  }
  vec3 c = hue(nearest * 0.8 + phase * 0.02, vec3(0.0, 0.2, 0.45));
  c = c * c * (0.15 + 0.5 * glowing);
  c += hue(phase * 0.02 + 0.5 + nearest * 0.3, vec3(0.0, 0.2, 0.45)) * 0.012 / (line + 0.014);
  return c * (0.55 + 0.4 * energy + 0.12 * beat) * (1.1 - 0.3 * length(p));
}"#,
    },
    Effect {
        // A plasma globe: arcs of lightning that jump about with the sound.
        id: "electric",
        name: "Electric",
        shader: r#"
float rough(float x) {
  float i = floor(x);
  float f = fract(x);
  return mix(hash(vec2(i, 3.1)), hash(vec2(i + 1.0, 3.1)), f * f * (3.0 - 2.0 * f)) * 2.0 - 1.0;
}
vec3 effect(vec2 p) {
  vec2 q = camera(p);
  float r = length(q);
  float globe = 0.93;
  vec3 tint = hue(phase * 0.02, vec3(0.62, 0.4, 0.05));
  vec3 c = tint * 0.1 * smoothstep(globe, 0.0, r);
  for (int i = 0; i < 7; i++) {
    float n = float(i);
    vec2 d = turn(n * TAU / 7.0 + 0.28 * sin(phase * 0.21 + n * 1.9) + phase * 0.06) * q;
    if (d.x < 0.0) { continue; }
    float jag = 0.14 * rough(d.x * 5.0 - phase * 0.9 + n * 19.0) + 0.06 * rough(d.x * 14.0 + phase * 1.3 + n * 7.0) + 0.022 * rough(d.x * 37.0 + n * 3.0);
    float off = abs(d.y - (jag * (0.7 + 0.7 * energy) + 0.07 * wave(fract(d.x * 0.5 + n * 0.13))) * smoothstep(0.05, 0.4, d.x));
    float arc = (0.0035 + 0.004 * energy) / (off + 0.003) * smoothstep(globe, globe - 0.03, d.x);
    c += mix(tint, vec3(1.0), smoothstep(0.5, 2.0, arc) * 0.7) * arc * (0.35 + 0.35 * energy) * smoothstep(0.02, 0.12, d.x);
  }
  c *= smoothstep(globe + 0.01, globe - 0.01, r);
  c += tint * (0.004 / (abs(r - globe) + 0.008) + 0.03 / (r + 0.06) * (0.4 + 0.4 * bass));
  c += tint * 0.05 * smoothstep(1.9, globe, r);
  vec3 trail = max(before(p) * keep(0.93) - 0.004, 0.0);
  return max(trail, c);
}"#,
    },
    Effect {
        // Coloured pens drawing looping curves, as fast as the music goes.
        id: "spirograph",
        name: "Spirograph",
        shader: r#"
vec2 pen(float t, float n) {
  float wheel = 0.4 + 0.1 * sin(phase * 0.04 + n);
  return (0.62 - 0.12 * n + 0.06 * kick) * vec2(cos(t), sin(t)) + wheel * vec2(cos(t * -2.6 + n * 2.0), sin(t * -2.6 + n * 2.0));
}
vec3 effect(vec2 p) {
  float folds = 3.0 + floor(variant * 5.0);
  vec2 q = mirrors(turn(phase * 0.03) * p, folds);
  vec3 c = vec3(0.0);
  for (int n = 0; n < 2; n++) {
    float pens = float(n);
    float off = 9.0;
    float t = phase * (0.8 + 0.25 * pens);
    vec2 from = mirrors(pen(t, pens), folds);
    for (int i = 1; i <= 14; i++) {
      vec2 to = mirrors(pen(t - float(i) * 0.025, pens), folds);
      vec2 along = to - from;
      vec2 d = q - from;
      off = min(off, length(d - along * clamp(dot(d, along) / (dot(along, along) + 0.00001), 0.0, 1.0)));
      from = to;
    }
    off = abs(off + 0.02 * wave(0.5) * energy);
    c += hue(phase * 0.05 + pens * 0.4 + length(p) * 0.2, vec3(0.0, 0.33, 0.67)) * 0.008 / (off + 0.005);
  }
  vec3 trail = before(turn(seconds * (0.12 + 0.7 * swing)) * p * (1.0 - seconds * (0.06 + 0.2 * energy + 0.7 * kick)));
  trail = max(trail * keep(0.988) - 0.002, 0.0);
  return max(trail, c * (0.5 + 0.45 * energy));
}"#,
    },
    Effect {
        // Drops on a pond: rings spreading from drifting points, crossing and catching the light.
        id: "ripples",
        name: "Ripples",
        shader: r#"
float pond(vec2 p) {
  float h = 0.0;
  for (int i = 0; i < 4; i++) {
    float n = float(i);
    vec2 at = 0.75 * vec2(sin(phase * (0.09 + 0.017 * n) + n * 1.7), cos(phase * (0.11 + 0.013 * n) + n * 2.3));
    float d = length(p - at);
    h += sin(d * (11.0 + 5.0 * variant) - phase * 2.4 - n * 1.3) / (1.0 + 2.0 * d);
  }
  return h;
}
vec3 effect(vec2 p) {
  vec2 q = camera(p);
  float h = pond(q);
  float e = 0.004;
  vec2 slope = vec2(pond(q + vec2(e, 0.0)) - h, pond(q + vec2(0.0, e)) - h) / e;
  // Its own blues and violets: a tint sways them only a little.
  float water = 0.36 + 0.3 * (tint - 0.5) - tint + 0.04 * sin(phase * 0.03);
  vec3 deep = hue(water, vec3(0.0, 0.33, 0.67));
  vec3 shallow = hue(water - 0.12, vec3(0.0, 0.33, 0.67));
  vec3 normal = normalize(vec3(-slope * (0.1 + 0.06 * bass), 1.0));
  float facing = dot(normal, normalize(vec3(0.3, 0.45, 1.0)));
  vec3 c = mix(deep * 0.2, shallow * 0.85, smoothstep(0.75, 1.0, facing));
  c += vec3(1.0, 0.96, 0.9) * pow(max(facing, 0.0), 160.0) * (0.4 + 0.35 * treble);
  return c * glow() * (1.2 - 0.3 * length(p));
}"#,
    },
    Effect {
        // Old-school plasma: soft bands of colour flowing into each other.
        id: "plasma",
        name: "Plasma",
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = camera(p) * (2.0 + 1.0 * variant);
  float t = phase * 0.45;
  float v = sin(q.x * 1.6 + t) + sin(q.y * 1.9 - t * 0.8 + swing)
    + sin((q.x + q.y) * 1.2 + t * 0.6)
    + sin(length(q - vec2(1.2 * sin(t * 0.37), cos(t * 0.29))) * 2.8 - t * 1.3);
  v += 0.8 * bass * sin(length(q) * 2.5 - phase * 1.2);
  vec3 c = hue(v * 0.12 + phase * 0.015, vec3(0.0, 0.12, 0.25));
  float band = 0.5 + 0.5 * sin(v * 3.0);
  c = c * c * (0.3 + 0.7 * band) + 0.08 * c;
  return c * glow() * 1.25 * (1.1 - 0.2 * length(p));
}"#,
    },
    Effect {
        // Curtains of the northern lights over a dark ridge, rippling with the sound.
        id: "aurora",
        name: "Aurora",
        shader: r#"
vec3 effect(vec2 p) {
  p = turn(swing * 0.05) * p * (1.0 - 0.05 * kick);
  vec3 c = mix(vec3(0.01, 0.015, 0.04), vec3(0.02, 0.02, 0.07), smoothstep(-0.6, 1.0, p.y));
  vec2 stars = floor(p * 70.0);
  c += step(0.988, hash(stars)) * smoothstep(0.5, 0.1, length(fract(p * 70.0) - 0.5)) * (0.25 + 0.35 * treble);
  // Its own greens and violets: a tint sways them only a little.
  float sway = 0.25 * (tint - 0.5) - tint;
  for (int i = 0; i < 3; i++) {
    float n = float(i);
    float x = p.x * (0.8 + 0.25 * n) + phase * (0.04 + 0.015 * n) + n * 3.1 + variant * 5.0;
    float edge = -0.25 + 0.22 * n + 0.16 * sin(x * 1.7 + phase * 0.13) + 0.07 * sin(x * 4.3 - phase * 0.21)
      + 0.03 * wave(clamp(0.5 + p.x * 0.25, 0.0, 1.0));
    float above = p.y - edge;
    float rays = 0.55 + 0.45 * sin(x * 31.0 + sin(x * 7.0 + phase * 0.3) * 2.0);
    float curtain = smoothstep(-0.01, 0.025, above) * exp(-max(above, 0.0) * (6.5 - 2.5 * energy - bass)) * rays;
    vec3 tint = mix(hue(0.67 + sway + 0.04 * n, vec3(0.0, 0.33, 0.67)), hue(0.2 + sway, vec3(0.0, 0.33, 0.67)), smoothstep(0.02, 0.3, above));
    c += tint * curtain * (0.3 + 0.25 * mid + 0.12 * beat) * (0.6 + 0.4 * energy);
  }
  float ridge = -0.55 + 0.08 * sin(p.x * 2.1 + variant * 6.0) + 0.04 * sin(p.x * 5.3);
  return mix(c, vec3(0.005, 0.006, 0.012), smoothstep(ridge + 0.006, ridge - 0.006, p.y));
}"#,
    },
    Effect {
        // A whirlpool of light: spiral arms winding into the centre, their trails swirling after.
        id: "vortex",
        name: "Vortex",
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = camera(p);
  float r = length(q) + 0.001;
  float arms = 3.0 + floor(variant * 4.0);
  float a = atan(q.y, q.x) / TAU;
  float spiral = a * arms + log(r) * (1.1 + 0.25 * bass) - phase * 0.25;
  float d = abs(fract(spiral) - 0.5) * r;
  vec3 ink = hue(phase * 0.03 + r * 0.4 + floor(fract(spiral * 0.5) * 2.0) * 0.3, vec3(0.0, 0.28, 0.56));
  vec3 c = ink * (0.006 + 0.004 * energy) / (d + 0.006) * smoothstep(0.02, 0.25, r) * smoothstep(1.9, 0.6, r);
  c += ink.brg * 0.05 / (r + 0.15) * (0.3 + 0.5 * bass);
  vec3 trail = before(turn(seconds * (0.6 + 1.2 * energy + 1.5 * swing)) * p * (1.0 + seconds * (0.25 + 0.6 * energy + 1.5 * kick)));
  trail = max(trail * keep(0.95) - 0.004, 0.0);
  return max(trail, c * (0.45 + 0.5 * energy + 0.15 * beat));
}"#,
    },
    Effect {
        // An oscilloscope: the sound wave traced in glowing lines, its echoes drifting apart.
        id: "scope",
        name: "Scope",
        shader: r#"
vec3 effect(vec2 p) {
  vec3 c = vec3(0.0);
  for (int i = 0; i < 3; i++) {
    float n = float(i);
    float y = (n - 1.0) * (0.42 + 0.08 * sin(phase * 0.13 + n)) + 0.04 * swing;
    float x = clamp(p.x * (0.26 - 0.02 * n) + 0.5, 0.0, 1.0);
    float w = wave(x * 0.8 + 0.1 * n * variant) * (0.1 + 0.05 * energy);
    float off = abs(p.y - y - w);
    vec3 tint = hue(phase * 0.03 + n * 0.25, vec3(0.0, 0.33, 0.67));
    c += tint * (0.0035 + 0.002 * bass) / (off + 0.0045) * (0.4 + 0.45 * energy);
  }
  vec3 trail = before(vec2(p.x * (1.0 - seconds * 0.1), p.y * (1.0 - seconds * (0.5 + 1.2 * energy + 2.0 * kick))));
  trail = max(trail * keep(0.94) - 0.004, 0.0);
  return max(trail, c);
}"#,
    },
    Effect {
        // Hexagonal cells drifting past, some lit by the beat.
        id: "honeycomb",
        name: "Honeycomb",
        shader: r#"
vec3 effect(vec2 p) {
  p = camera(p);
  vec2 q = turn(phase * 0.04) * p * (3.2 + 1.2 * variant - 0.4 * kick) + vec2(phase * 0.15, 0.0);
  vec2 span = vec2(1.0, 1.7320508);
  vec2 a = mod(q, span) - span * 0.5;
  vec2 b = mod(q - span * 0.5, span) - span * 0.5;
  vec2 g = a;
  if (dot(b, b) < dot(a, a)) { g = b; }
  vec2 centre = q - g;
  float seed = hash(floor(centre * 2.0 + 0.5) + 0.37);
  float d = max(dot(abs(g), vec2(0.5, 0.8660254)), abs(g.x));
  float face = smoothstep(0.5, 0.42, d);
  vec3 c = hue(seed * 0.6 + phase * 0.02 + length(p) * 0.1, vec3(0.0, 0.25, 0.55));
  float lit = 0.25 + 0.35 * mid * seed + 0.8 * beat * step(0.72, seed) + 0.3 * treble * step(0.88, fract(seed * 13.0));
  c = c * c * face * lit * 1.6 + c * 0.04 + c * 0.25 * smoothstep(0.4, 0.5, d) * energy;
  return c * glow() * (1.2 - 0.3 * length(p));
}"#,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every effect compiles and validates (without a graphics card, so this runs in CI).
    #[test]
    fn every_effect_compiles() {
        let mut ids = std::collections::HashSet::new();
        for e in EFFECTS {
            assert!(ids.insert(e.id), "duplicate id {}", e.id);
            let mut front = naga::front::glsl::Frontend::default();
            let opts = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
            let module = front
                .parse(&opts, &source(e))
                .unwrap_or_else(|err| panic!("{}: {}", e.id, err.emit_to_string(&source(e))));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|err| panic!("{}: {err:?}", e.id));
        }
    }
}
