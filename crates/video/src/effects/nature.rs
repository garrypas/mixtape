//! The Nature Effects: fields, oceans, space, deserts, forests and the like, made trippy for
//! house and dance: colours that drift and pulse with the music, swaying space, things that
//! breathe on the beat. Their shaders also get [`super::SCENES`] and [`PRELUDE`]. See the
//! `visual-effects` skill.

use super::{Batch, Effect};

/// The nature scenes' own helpers (added after [`super::SCENES`]).
pub const PRELUDE: &str = r#"
// Fractal noise, 0-1 (clouds, rock, dust).
float fbm(vec2 p) {
  float v = 0.0;
  float amp = 0.5;
  for (int i = 0; i < 5; i++) {
    v += amp * noise(p);
    p = p * 2.03 + vec2(17.1, 9.2);
    amp *= 0.5;
  }
  return v;
}
// Stars: a share of the cells of p's grid hold one, `radius` across (in cells).
float stars(vec2 p, float share, float radius) {
  vec2 c = floor(p);
  vec2 at = vec2(hash(c + 3.1), hash(c + 7.7)) * 0.6 + 0.2;
  float h = hash(c);
  return step(1.0 - share, h) * smoothstep(radius, 0.0, length(fract(p) - at)) * (0.4 + 0.6 * fract(h * 13.0));
}
// The trip: space swaying gently, more in lively passages.
vec2 trip(vec2 p, float amount) {
  return p + amount * (0.4 + 0.6 * energy) * vec2(sin(p.y * 3.0 + phase * 0.4), sin(p.x * 2.5 - phase * 0.35));
}
// A sky from `low` (near the sun's height) to `high`, in waving bands, with rays turning
// round the sun.
vec3 sky(vec2 p, vec2 sun, vec3 low, vec3 high) {
  vec3 c = mix(low, high, smoothstep(-0.1, 1.0, p.y - sun.y + 0.08 * sin(p.x * 2.0 + phase * 0.2)));
  vec2 q = p - sun;
  float r = 0.5 + 0.5 * sin(atan(q.y, q.x) * 12.0 + phase * 0.15);
  return c * (0.45 + 0.2 * energy) + mix(low, vec3(1.0), 0.3) * r * 0.12 * exp(-length(q) * 0.8);
}
"#;

pub const EFFECTS: &[Effect] = &[
    Effect {
        // Rolling hills of spinning flowers under a sunburst.
        id: "flower-field",
        name: "Flower field",
        batch: Batch::Nature,
        shader: r#"
float hill(float x, float i) {
  return -0.05 - 0.22 * i + 0.07 * sin(x * (1.1 + 0.3 * i) + i * 2.0 + phase * 0.05 * (i + 1.0)) + 0.03 * sin(x * 3.1 + i + phase * 0.07);
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  p = trip(p, 0.02);
  vec2 sunAt = vec2(0.0, 0.35);
  vec3 col = sky(p, sunAt, a, b);
  float sr = 0.16 + 0.03 * bass + 0.03 * kick;
  float sd = length(p - sunAt);
  col = mix(col, mix(vec3(1.0, 0.95, 0.7), a, 0.25), smoothstep(sr + px, sr - px, sd));
  col += vec3(1.0, 0.9, 0.6) * 0.25 * exp(-max(sd - sr, 0.0) * 5.0) * (0.6 + 0.4 * energy);
  for (int layer = 0; layer < 4; layer++) {
    float i = float(layer);
    float top = hill(p.x, i);
    vec3 land = mix(neon(0.28 + 0.07 * i), b, 0.25) * (0.16 + 0.08 * i);
    if (p.y < top) {
      col = land * (1.0 - 0.4 * smoothstep(0.0, 0.25, top - p.y));
    }
    float w = 0.1 + 0.06 * i;
    float cell = floor(p.x / w);
    for (int k = -1; k <= 1; k++) {
      float c = cell + float(k);
      float s = hash(vec2(c, i + 7.0));
      float x = (c + 0.5 + 0.35 * (s - 0.5)) * w;
      float ground = hill(x, i);
      float near = 0.6 + 0.35 * i;
      vec2 head = vec2(x + (0.02 * swing + 0.01 * sin(phase * 0.5 + s * 6.0)) * near, ground + (0.06 + 0.05 * s) * near + 0.008 * kick * i);
      float stem = limb(p, vec2(x, ground - 0.05), head, 0.004 * near, 0.003 * near);
      vec2 q = p - head;
      float petalSize = (0.022 + 0.01 * s) * near;
      float ang = atan(q.y, q.x) + phase * 0.2 * (s - 0.5);
      float flower = length(q) - petalSize * (0.65 + 0.35 * cos(ang * (5.0 + floor(s * 3.0))));
      col = mix(col, land * 0.6, smoothstep(px, -px, stem));
      col = mix(col, neon(s * 2.0 + 0.1 * i) * (0.55 + 0.25 * energy + 0.25 * beat * step(0.6, s)), smoothstep(px, -px, flower));
      col = mix(col, vec3(1.0, 0.85, 0.3), smoothstep(px, -px, length(q) - petalSize * 0.3));
    }
  }
  return col;
}"#,
    },
    Effect {
        // Layer on layer of stylised waves rolling under a big moon.
        id: "ocean",
        name: "Ocean",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.5);
  float px = 2.5 / min(size.x, size.y);
  float horizon = 0.12;
  vec2 moon = vec2(-0.5, 0.5);
  vec3 col = sky(p, moon, b * 0.6, a * 0.25);
  col += vec3(1.0) * stars(p * 30.0, 0.05, 0.1) * smoothstep(0.2, 0.7, p.y) * (0.5 + 0.5 * treble);
  float md = length(p - moon);
  float mr = 0.13 + 0.02 * bass;
  col = mix(col, vec3(1.0, 0.97, 0.88), smoothstep(mr + px, mr - px, md));
  col += vec3(0.9, 0.9, 1.0) * 0.2 * exp(-max(md - mr, 0.0) * 4.0);
  if (p.y < horizon) { col = b * 0.12; }
  for (int layer = 0; layer < 7; layer++) {
    float i = float(layer);
    float t = i / 6.0;
    float base = mix(horizon - 0.02, -0.95, t * t * 0.6 + t * 0.4);
    float amp = mix(0.01, 0.12, t) * (0.85 + 0.3 * bass);
    float x = p.x * mix(14.0, 3.0, t) + phase * (0.6 + 0.4 * t) * (mod(i, 2.0) < 0.5 ? 1.0 : -1.0) + i * 1.7;
    float crest = base + amp * (sin(x) + 0.35 * sin(x * 2.1 + 1.0));
    if (p.y < crest) {
      float depth = crest - p.y;
      col = mix(a, b, 0.5 + 0.5 * sin(i * 1.3)) * (0.25 + 0.25 * t) * (1.0 - 0.5 * smoothstep(0.0, 0.25, depth));
      col += vec3(0.9, 0.95, 1.0) * smoothstep(0.012 + 0.01 * t, 0.0, depth) * (0.5 + 0.3 * energy + 0.1 * beat);
      float path = smoothstep(0.12 + 0.2 * t, 0.0, abs(p.x - moon.x)) * smoothstep(0.06, 0.0, depth);
      col += vec3(1.0, 0.95, 0.8) * 0.3 * path * smoothstep(0.4, 0.7, noise(vec2(p.x * 12.0, i * 3.0 + phase * 0.3)));
    }
  }
  return col;
}"#,
    },
    Effect {
        // Swirling clouds of gas in deep space, stars flying past.
        id: "nebula",
        name: "Nebula",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.4);
  vec2 q = turn(phase * 0.02) * p;
  vec3 col = vec3(0.005, 0.004, 0.015);
  vec2 drift = vec2(fbm(q * 2.0 + phase * 0.03), fbm(q * 2.0 - phase * 0.025));
  float n = fbm(q * 1.3 + drift * 1.5);
  vec3 cloud = mix(a, b, smoothstep(0.3, 0.7, fbm(q * 0.8 + 5.0)));
  col += cloud * smoothstep(0.35, 0.85, n) * (0.5 + 0.25 * energy + 0.15 * beat);
  col += cloud * cloud * pow(smoothstep(0.55, 0.95, n), 2.0) * 0.6;
  for (int i = 0; i < 3; i++) {
    float z = fract(phase * 0.04 + float(i) / 3.0);
    float zoomBy = mix(12.0, 1.5, z);
    float fade = smoothstep(0.0, 0.3, z) * smoothstep(1.0, 0.8, z);
    col += vec3(0.9, 0.95, 1.0) * stars(q * zoomBy + float(i) * 7.3, 0.12, zoomBy * mix(0.003, 0.009, z)) * fade * (0.7 + 0.5 * treble);
  }
  return col;
}"#,
    },
    Effect {
        // Dunes sliding past a banded sun, cacti and heat haze.
        id: "desert",
        name: "Desert",
        batch: Batch::Nature,
        shader: r#"
float cactus(vec2 p) {
  float d = limb(p, vec2(0.0), vec2(0.0, 0.3), 0.03, 0.025);
  d = min(d, limb(p, vec2(0.0, 0.12), vec2(0.08, 0.14), 0.018, 0.018));
  d = min(d, limb(p, vec2(0.08, 0.14), vec2(0.08, 0.24), 0.018, 0.015));
  d = min(d, limb(p, vec2(0.0, 0.17), vec2(-0.07, 0.19), 0.016, 0.016));
  return min(d, limb(p, vec2(-0.07, 0.19), vec2(-0.07, 0.26), 0.016, 0.013));
}
float dune(float x, float i) {
  float s = x * (0.9 + 0.4 * i) + phase * 0.02 * (i + 1.0) + i * 3.1;
  return -0.02 - 0.2 * i + (0.06 + 0.03 * i) * (1.0 - abs(sin(s))) + 0.03 * sin(s * 0.37 + i);
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.4);
  float px = 2.5 / min(size.x, size.y);
  vec2 sunAt = vec2(0.35, 0.18);
  vec2 w = p + vec2(0.006 * sin(p.y * 70.0 + phase * 2.0) * smoothstep(0.4, 0.0, abs(p.y)), 0.0);
  vec3 col = sky(w, sunAt, mix(vec3(1.0, 0.55, 0.2), a, 0.3), mix(vec3(0.35, 0.1, 0.45), b, 0.4));
  float sr = 0.28 + 0.03 * bass;
  float sd = length(w - sunAt);
  float low = smoothstep(sunAt.y + 0.1, sunAt.y - sr, w.y);
  float bands = step(0.0, sin((w.y - sunAt.y) * 40.0 - phase * 0.4) + 0.9 - 1.6 * low);
  col = mix(col, mix(vec3(1.0, 0.85, 0.4), vec3(1.0, 0.35, 0.3), low), smoothstep(sr + px, sr - px, sd) * bands);
  col += vec3(1.0, 0.6, 0.3) * 0.2 * exp(-max(sd - sr, 0.0) * 3.0) * (0.6 + 0.3 * energy + 0.2 * beat);
  for (int layer = 0; layer < 4; layer++) {
    float i = float(layer);
    float top = dune(w.x, i);
    if (w.y < top) {
      vec3 sand = mix(vec3(0.95, 0.6, 0.35), a, 0.3) * (0.35 + 0.15 * i);
      float slope = clamp((dune(w.x + 0.01, i) - top) * 40.0, -1.0, 1.0);
      sand *= (0.8 + 0.2 * slope) * (1.0 - 0.35 * smoothstep(0.0, 0.3, top - w.y));
      sand += vec3(1.0, 0.7, 0.4) * 0.12 * smoothstep(0.012, 0.0, top - w.y);
      col = mix(sand, b * 0.15, 0.3 * (1.0 - i / 3.0));
    }
    if (layer == 1) {
      for (int k = 0; k < 3; k++) {
        float fk = float(k);
        float x = -1.3 + fk * 1.1 + 0.3 * sin(fk * 4.0);
        vec2 l = (w - vec2(x, dune(x, 1.0) - 0.02)) / 0.6;
        l.x *= k == 1 ? -1.0 : 1.0;
        col = mix(col, vec3(0.05, 0.02, 0.06), smoothstep(px, -px, cactus(l) * 0.6));
      }
    }
  }
  return col;
}"#,
    },
    Effect {
        // Light pouring through swaying trees, fireflies drifting.
        id: "forest",
        name: "Forest",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = trip(p, 0.015);
  vec2 r = q - vec2(0.1 * sin(phase * 0.05), 1.3);
  float beams = pow(0.5 + 0.5 * sin(atan(r.x, -r.y) * 22.0 + 0.6 * sin(phase * 0.13)), 6.0);
  vec3 col = mix(a * 0.05, b * 0.35, smoothstep(-1.0, 1.0, q.y));
  col += mix(a, vec3(1.0), 0.4) * beams * 0.25 * exp(-length(r) * 0.5) * (0.6 + 0.3 * energy + 0.2 * beat);
  for (int layer = 0; layer < 4; layer++) {
    float i = float(layer);
    float w = 0.35 + 0.15 * i;
    float x = q.x + i * 1.37 + 0.02 * sin(q.y * 2.0 + phase * 0.1 + i);
    float cell = floor(x / w);
    float s = hash(vec2(cell, i + 3.0));
    float cx = (cell + 0.5 + 0.4 * (s - 0.5)) * w;
    float wide = (0.02 + 0.015 * s) * (1.0 + 0.8 * i) * (1.0 + 0.3 * smoothstep(-0.3, -1.0, q.y));
    float fog = 1.0 - i / 4.0;
    vec3 bark = mix(b * 0.08, vec3(0.01), i / 3.0) + col * 0.3 * fog;
    col = mix(col, bark, smoothstep(px, -px, abs(x - cx) - wide) * step(s, 0.85));
    float ground = -0.55 - 0.12 * i + 0.03 * sin(q.x * 2.0 + i);
    col = mix(col, mix(a, b, 0.5) * 0.08 * fog + vec3(0.005), smoothstep(px, -px, q.y - ground));
  }
  for (int k = 0; k < 2; k++) {
    float fk = float(k);
    vec2 g = q * (5.0 + 3.0 * fk) + vec2(phase * 0.05, sin(phase * 0.07 + fk));
    vec2 c = floor(g);
    float s = hash(c + fk * 9.0);
    vec2 at = c + 0.5 + 0.3 * vec2(sin(phase * 0.3 + s * 20.0), cos(phase * 0.25 + s * 13.0));
    float d = length(g - at);
    float twinkle = 0.5 + 0.5 * sin(phase * 1.5 + s * 30.0);
    col += mix(vec3(0.9, 1.0, 0.5), a, 0.3) * step(0.75, s) * (exp(-d * d * 60.0) * 0.5 + smoothstep(0.06, 0.02, d)) * twinkle * (0.6 + 0.4 * treble + 0.3 * beat);
  }
  return col;
}"#,
    },
    Effect {
        // Ranges of mountains under a trippy sky, mirrored in a rippling lake.
        id: "mountains",
        name: "Mountains",
        batch: Batch::Nature,
        shader: r#"
float ridge(float x, float i) {
  float s = x * (1.0 + 0.6 * i) + phase * 0.015 * (i + 1.0) + i * 7.0;
  float n = 1.0 - abs(2.0 * noise(vec2(s, i)) - 1.0);
  return 0.25 - 0.17 * i + (0.28 - 0.04 * i) * (0.75 * n + 0.25 * noise(vec2(s * 4.0, i + 5.0)));
}
vec3 land(vec2 p, vec3 a, vec3 b, float px) {
  vec2 sunAt = vec2(-0.3, 0.3);
  vec3 low = mix(vec3(1.0, 0.5, 0.3), a, 0.4);
  vec3 high = mix(vec3(0.15, 0.1, 0.4), b, 0.4);
  vec3 col = sky(p, sunAt, low, high);
  vec3 haze = mix(low, high, smoothstep(-0.1, 1.0, p.y - sunAt.y)) * (0.45 + 0.2 * energy);
  float sr = 0.15 + 0.03 * bass;
  float sd = length(p - sunAt);
  col = mix(col, vec3(1.0, 0.9, 0.7), smoothstep(sr + px, sr - px, sd));
  col += vec3(1.0, 0.8, 0.5) * 0.2 * exp(-max(sd - sr, 0.0) * 4.0) * (0.6 + 0.3 * energy + 0.2 * beat);
  for (int layer = 0; layer < 4; layer++) {
    float i = float(layer);
    vec3 rock = mix(mix(a, b, i / 3.0), vec3(0.02, 0.01, 0.05), 0.4 + 0.18 * i) * (0.6 - 0.1 * i);
    col = mix(col, mix(rock, haze, 0.45 * (1.0 - i / 3.0)), smoothstep(px, -px, p.y - ridge(p.x, i)));
  }
  return col;
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float lake = -0.38;
  if (p.y > lake) { return land(p, a, b, px); }
  vec2 m = vec2(p.x + 0.008 * sin(p.y * 90.0 + phase * 1.5), lake + (lake - p.y) * 1.8);
  vec3 col = land(m, a, b, px) * 0.75 + b * 0.04;
  col += vec3(0.15) * smoothstep(0.85, 1.0, sin(p.y * 160.0 / (lake - p.y + 0.1) + p.x * 3.0 + phase * 0.5)) * 0.3;
  return col + vec3(0.12) * smoothstep(0.004, 0.0, lake - p.y);
}"#,
    },
    Effect {
        // Glowing jellyfish pulsing on the beat as they rise through deep water.
        id: "jellyfish",
        name: "Jellyfish",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  float px = 2.5 / min(size.x, size.y);
  vec3 col = mix(vec3(0.0, 0.01, 0.03), mix(a, vec3(0.1, 0.4, 0.6), 0.5) * 0.25, smoothstep(-1.0, 1.2, p.y));
  float caustic = fbm(vec2(p.x * 3.0 + sin(p.y * 2.0 + phase * 0.1), p.y * 0.5 + phase * 0.05));
  col += vec3(0.3, 0.6, 0.8) * 0.15 * smoothstep(0.5, 0.8, caustic) * smoothstep(-0.5, 1.0, p.y);
  vec2 g = p * 7.0 + vec2(0.0, -phase * 0.15);
  vec2 gc = floor(g);
  float gs = hash(gc + 0.4);
  col += vec3(0.5, 0.8, 1.0) * 0.25 * step(0.8, gs) * smoothstep(0.02, 0.0, abs(length(fract(g) - 0.5) - 0.06 - 0.06 * fract(gs * 9.0)));
  for (int i = 0; i < 5; i++) {
    float fi = float(i);
    float s = hash(vec2(fi, 4.0));
    float big = 0.6 + 0.6 * s;
    vec2 at = vec2((fi - 2.0) * 0.7 + 0.15 * sin(phase * 0.05 + fi * 2.0), mod(phase * 0.03 * (0.6 + 0.4 * s) + s * 2.8, 2.8) - 1.4);
    float pulse = kick * (0.6 + 0.4 * s);
    vec2 l = (p - at) / big;
    vec3 c = neon(s + 0.3 + 0.15 * fi);
    float light = 0.55 + 0.25 * energy + 0.25 * beat;
    for (int j = 0; j < 6; j++) {
      float fj = float(j);
      float x0 = (fj / 5.0 - 0.5) * 0.22 * (1.0 - 0.15 * pulse);
      float tx = x0 + 0.03 * sin(l.y * 12.0 + phase * 1.2 + fj * 1.7) * (-l.y) * 2.0;
      col += c * 0.003 / (abs(l.x - tx) + 0.003) * smoothstep(-0.55, -0.05, l.y) * step(l.y, 0.0) * 0.35 * light;
    }
    vec2 bellSize = vec2(0.16 * (1.0 - 0.15 * pulse), 0.13 * (1.0 + 0.12 * pulse));
    float bell = max(blob(l, vec2(0.0), bellSize), -0.01 + 0.012 * sin(l.x * 50.0) - l.y);
    vec3 inner = c * (0.2 + 0.6 * smoothstep(-0.04, 0.0, bell) + 0.2 * smoothstep(0.0, 0.13, l.y)) * light;
    col = mix(col, col * 0.4 + inner, smoothstep(px, -px, bell * big));
    col += c * 0.12 * exp(-max(bell, 0.0) * 15.0) * light;
  }
  return col;
}"#,
    },
    Effect {
        // A dark glade of glowing, spotted mushrooms, their caps swelling with the bass.
        id: "mushrooms",
        name: "Mushroom glade",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = trip(p, 0.012);
  vec3 col = mix(b * 0.04, a * 0.14, smoothstep(-0.5, 1.0, q.y));
  vec2 g = q * 9.0 + vec2(sin(phase * 0.05), -phase * 0.1);
  float gs = hash(floor(g) + 1.3);
  col += neon(gs * 3.0) * step(0.85, gs) * smoothstep(0.08, 0.0, length(fract(g) - 0.5)) * (0.4 + 0.4 * treble);
  float groundY = -0.55 + 0.04 * sin(q.x * 2.3);
  if (q.y < groundY) { col = vec3(0.01, 0.015, 0.02) + a * 0.03; }
  for (int i = 0; i < 7; i++) {
    float fi = float(i);
    float s = hash(vec2(fi, 8.0));
    float big = 0.25 + 0.35 * s;
    float x = (fi - 3.0) * 0.5 + 0.2 * (s - 0.5);
    vec2 base = vec2(x, -0.55 + 0.04 * sin(x * 2.3) - 0.05 * s);
    float grow = 1.0 + 0.06 * bass + 0.05 * kick * step(0.5, s);
    vec2 l = (q - base) / big;
    l.x += 0.05 * swing * l.y;
    vec2 top = vec2(0.03 * sin(fi), 0.55);
    float stem = limb(l, vec2(0.0), top, 0.09, 0.06);
    vec2 cl = (l - top) / grow;
    float cap = max(blob(cl, vec2(0.0), vec2(0.42, 0.3)), -cl.y - 0.04);
    vec3 c = neon(s * 2.0 + 0.1 * fi);
    float lit = 0.5 + 0.25 * energy + 0.3 * beat * step(0.5, fract(s * 7.0));
    col = mix(col, vec3(0.85, 0.8, 0.7) * 0.25 * lit + c * 0.1, smoothstep(px, -px, stem * big));
    vec2 sp = cl * 7.0;
    float spot = smoothstep(0.3, 0.2, length(fract(sp) - 0.5)) * step(0.5, hash(floor(sp) + fi));
    vec3 capColour = c * (0.45 + 0.5 * smoothstep(-0.3, 0.3, cl.y)) * lit + vec3(1.0) * spot * 0.5 * lit;
    col = mix(col, capColour, smoothstep(px, -px, cap * big * grow));
    col += c * 0.2 * exp(-max(cap, 0.0) * big * 8.0) * lit;
  }
  return col;
}"#,
    },
    Effect {
        // A spiral galaxy turning, its core pulsing.
        id: "galaxy",
        name: "Galaxy",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.4);
  vec3 col = vec3(0.004, 0.003, 0.012) + vec3(0.9) * stars(p * 40.0, 0.06, 0.08) * (0.5 + 0.5 * treble);
  vec2 q = turn(0.5) * p;
  q.y /= 0.55;
  float r = length(q);
  float ang = atan(q.y, q.x);
  float arms = 2.0 + floor(variant * 2.0);
  float spin = phase * 0.08;
  float spiral = 0.5 + 0.5 * cos(arms * (ang - spin) - log(r + 0.02) * 3.5);
  float dust = fbm(turn(spin) * q * 3.0);
  vec3 c = mix(a, b, smoothstep(0.1, 0.9, r));
  col += c * pow(spiral, 3.0) * exp(-r * 1.4) * (0.5 + 0.6 * dust) * (1.3 + 0.4 * energy + 0.2 * beat);
  col += c * 0.5 * pow(spiral, 6.0) * exp(-r * 2.0) * stars(turn(spin) * q * 30.0, 0.3, 0.15);
  col += mix(vec3(1.0, 0.9, 0.75), a, 0.3) * (0.5 + 0.2 * bass + 0.15 * kick) * exp(-r * 9.0);
  return col;
}"#,
    },
    Effect {
        // The horizon of a giant banded planet, a ringed one in the sky.
        id: "planetrise",
        name: "Planetrise",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec3 col = vec3(0.004, 0.004, 0.012) + vec3(0.9) * stars(p * 35.0, 0.07, 0.08) * (0.5 + 0.5 * treble);
  // The ringed planet: the back of its ring, the planet, then the front of the ring.
  vec2 rp = p - vec2(0.85, 0.45 + 0.02 * sin(phase * 0.04));
  vec2 rq = turn(0.35) * rp;
  float ring = abs(length(rq * vec2(1.0, 3.2)) - 0.21) - 0.035;
  vec3 ringColour = mix(b, vec3(1.0), 0.3) * (0.4 + 0.2 * sin(length(rq * vec2(1.0, 3.2)) * 120.0));
  col = mix(col, ringColour, smoothstep(px, -px, ring) * step(0.0, rq.y));
  float body = length(rp) - 0.12;
  vec3 globe = mix(a, b, 0.5 + 0.5 * sin(rq.y * 40.0 + 2.0 * noise(rq * 8.0))) * (0.25 + 0.5 * smoothstep(0.12, -0.12, rp.x + rp.y));
  col = mix(col, globe, smoothstep(px, -px, body));
  col = mix(col, ringColour, smoothstep(px, -px, ring) * step(rq.y, 0.0));
  // The giant planet below.
  vec2 l = p - vec2(0.0, -2.6);
  float d = length(l) - 2.0;
  float band = fbm(vec2(atan(l.x, l.y) * 6.0 + phase * 0.02, l.y * 15.0 + 2.0 * fbm(vec2(l.x * 3.0, l.y * 8.0 + phase * 0.03))));
  vec3 surface = mix(a, b, band) * (0.35 + 0.55 * band) * (0.6 + 0.4 * smoothstep(-0.6, 0.6, l.x / 2.0 + 0.2));
  col += mix(a, vec3(1.0), 0.3) * 0.45 * exp(-max(d, 0.0) * 12.0) * step(0.0, d) * (0.6 + 0.3 * energy + 0.2 * beat);
  col = mix(col, surface, smoothstep(px, -px, d));
  return col + a * 0.3 * smoothstep(0.03, 0.0, abs(d + 0.012)) * step(d, 0.0);
}"#,
    },
    Effect {
        // A giant sunflower turning, its seeds in golden spirals, over turning rays.
        id: "sunflower",
        name: "Sunflower",
        batch: Batch::Nature,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float pr = length(p);
  float rays = step(0.0, sin(atan(p.y, p.x) * 10.0 - phase * 0.1 + 3.0 * pr * sin(phase * 0.05)));
  vec3 col = mix(a, b, rays) * (0.25 + 0.1 * energy) * (1.0 - 0.3 * smoothstep(0.5, 1.8, pr));
  vec2 q = turn(phase * 0.04 + 0.15 * swing) * p;
  float r = length(q);
  float ang = atan(q.y, q.x);
  float R = 0.32 + 0.03 * bass + 0.04 * kick;
  float L = 0.28 + 0.04 * energy;
  float t1 = fract(ang / TAU * 18.0) * 2.0 - 1.0;
  float t2 = fract(ang / TAU * 18.0 + 0.5) * 2.0 - 1.0;
  vec3 yellow = mix(vec3(1.0, 0.8, 0.1), a, 0.25);
  col = mix(col, yellow * 0.55, smoothstep(px, -px, r - (R + L * 0.9 * (1.0 - t2 * t2))));
  col = mix(col, yellow * (0.75 + 0.25 * (1.0 - abs(t1))), smoothstep(px, -px, r - (R + L * (1.0 - t1 * t1))));
  float lr = log(r + 0.001);
  float v = sin(ang * 21.0 + lr * 30.0) * sin(ang * 34.0 - lr * 30.0);
  vec3 seeds = mix(vec3(0.15, 0.07, 0.02), vec3(0.45, 0.25, 0.06), smoothstep(0.1, 0.5, v) * smoothstep(0.02, 0.06, r));
  seeds *= 0.7 + 0.3 * r / R;
  float wavefront = (r / R - ripple) * 8.0;
  seeds += b * 0.4 * exp(-wavefront * wavefront) * rippleStrength;
  return mix(col, seeds, smoothstep(px, -px, r - R));
}"#,
    },
    Effect {
        // Butterflies flapping across a dreamy meadow.
        id: "butterflies",
        name: "Butterflies",
        batch: Batch::Nature,
        shader: r#"
float wings(vec2 l, float open) {
  float o = max(open, 0.12);
  vec2 w = vec2(abs(l.x) / o, l.y);
  float upper = blob(turn(-0.7) * (w - vec2(0.05, 0.03)), vec2(0.0), vec2(0.065, 0.032));
  float lower = blob(turn(0.8) * (w - vec2(0.03, -0.03)), vec2(0.0), vec2(0.04, 0.022));
  return min(upper, lower) * o;
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.15, 0.0);
  vec3 b = lamp(phase * 0.15, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = trip(p, 0.015);
  vec2 sunAt = vec2(-0.6, 0.55);
  vec3 col = sky(q, sunAt, mix(vec3(1.0, 0.85, 0.6), a, 0.4), mix(vec3(0.4, 0.6, 1.0), b, 0.4));
  col += vec3(1.0, 0.95, 0.8) * 0.4 * exp(-length(q - sunAt) * 3.0);
  for (int layer = 0; layer < 3; layer++) {
    float i = float(layer);
    float top = -0.2 - 0.25 * i + 0.08 * sin(q.x * (1.3 + 0.4 * i) + i * 2.0 + phase * 0.03);
    if (q.y < top) { col = mix(neon(0.3 + 0.08 * i), b, 0.3) * (0.22 + 0.06 * i); }
  }
  vec2 bq = q * 3.0 + vec2(phase * 0.03, 0.0);
  vec2 bc = floor(bq);
  float bs = hash(bc + 2.2);
  vec2 bo = bc + 0.5 + 0.2 * vec2(sin(bs * 20.0), cos(bs * 11.0));
  col += neon(bs * 3.0) * 0.25 * smoothstep(0.25, 0.12, length(bq - bo)) * step(0.55, bs) * smoothstep(-0.2, -0.6, q.y);
  for (int i = 0; i < 9; i++) {
    float fi = float(i);
    float s = hash(vec2(fi, 12.0));
    float big = 1.0 + 1.0 * s;
    float h = hash(vec2(fi, 13.0));
    vec2 at = vec2(mod(phase * 0.04 * (0.6 + 0.6 * s) + fi * 0.49 + s, 4.4) - 2.2, (h - 0.5) * 1.5 + 0.2 * sin(phase * 0.1 + s * 6.0));
    float tilt = 0.4 * sin(phase * 0.2 + s * 9.0);
    vec2 l = turn(tilt) * (p - at) / big;
    float open = abs(sin(phase * 2.0 + s * 10.0));
    float d = wings(l, open) * big;
    vec3 c = neon(s * 2.5 + 0.2 * fi);
    float eye = smoothstep(0.016, 0.01, length(vec2(abs(l.x) / max(open, 0.12), l.y) - vec2(0.07, 0.045)));
    vec3 wingColour = c * (0.5 + 0.3 * energy + 0.2 * beat) * (0.6 + 0.4 * smoothstep(0.0, 0.06, abs(l.x))) + vec3(1.0) * eye * 0.5;
    wingColour *= 1.0 - 0.7 * smoothstep(-0.008, 0.0, d);
    col = mix(col, wingColour, smoothstep(px, -px, d));
    col = mix(col, vec3(0.03), smoothstep(px, -px, limb(l, vec2(0.0, -0.045), vec2(0.0, 0.04), 0.008, 0.006) * big));
  }
  return col;
}"#,
    },
];
