//! The Club Effects: scenes from clubs and bars of the last 30 years (dancers, the bar, the
//! dancefloor, decks, sound systems, crowds), lit in lamp colours that change and pulse with the
//! music. Their shaders also get [`super::SCENES`] and [`PRELUDE`]. See the `visual-effects` skill.

use super::{Batch, Effect};

/// The club scenes' own helpers (added after [`super::SCENES`]): the dancer.
pub const PRELUDE: &str = r#"
// A woman dancing, feet at the origin, about 1 tall. sway (-1 to 1) moves her hips, bob (0-1)
// bends her knees, lift (0-1) raises her right arm; with style under 0.5 her left hand is on
// her hip, else it rises as the right comes down.
float dancer(vec2 p, float sway, float bob, float lift, float style) {
  vec2 hip = vec2(0.045 * sway, 0.47 - 0.035 * bob);
  vec2 waist = hip + vec2(-0.02 * sway, 0.12);
  vec2 chest = waist + vec2(-0.025 * sway, 0.13);
  vec2 neck = chest + vec2(-0.008 * sway, 0.085);
  vec2 head = neck + vec2(0.012 * sway, 0.07);
  vec2 footL = vec2(-0.1, 0.0);
  vec2 footR = vec2(0.085 + 0.025 * sway, 0.0);
  vec2 kneeL = mix(hip + vec2(-0.05, 0.0), footL, 0.5) + vec2(0.012 + 0.03 * bob, 0.0);
  vec2 kneeR = mix(hip + vec2(0.05, 0.0), footR, 0.5) - vec2(0.008 + 0.03 * bob, 0.0);
  float d = limb(p, hip + vec2(-0.05, 0.0), kneeL, 0.05, 0.032);
  d = min(d, limb(p, kneeL, footL + vec2(0.0, 0.035), 0.032, 0.017));
  d = min(d, limb(p, hip + vec2(0.05, 0.0), kneeR, 0.05, 0.032));
  d = min(d, limb(p, kneeR, footR + vec2(0.0, 0.035), 0.032, 0.017));
  d = min(d, limb(p, footL + vec2(0.0, 0.035), footL + vec2(-0.05, 0.004), 0.015, 0.008));
  d = min(d, limb(p, footR + vec2(0.0, 0.035), footR + vec2(0.05, 0.004), 0.015, 0.008));
  // A short dress, flaring with her hips.
  vec2 s = p - hip;
  float t = clamp((0.08 - s.y) / 0.27, 0.0, 1.0);
  d = min(d, max(abs(s.x + 0.05 * sway * t) - mix(0.075, 0.15, t), max(s.y - 0.08, -0.19 - s.y)) * 0.85);
  d = smin(d, limb(p, hip + vec2(0.0, 0.03), waist, 0.08, 0.042), 0.02);
  d = smin(d, limb(p, waist, chest + vec2(0.0, 0.02), 0.042, 0.068), 0.02);
  d = smin(d, blob(p, chest + vec2(0.012 * sway, -0.02), vec2(0.078, 0.05)), 0.02);
  vec2 shL = chest + vec2(-0.072, 0.03);
  vec2 shR = chest + vec2(0.072, 0.03);
  d = smin(d, limb(p, shL, shR, 0.028, 0.028), 0.03);
  d = smin(d, limb(p, chest, neck, 0.022, 0.019), 0.02);
  d = smin(d, blob(p, head, vec2(0.047, 0.058)), 0.015);
  // Long hair, swinging out behind.
  vec2 tip = head + vec2(-0.1 - 0.07 * sway, -0.2 + 0.05 * bob);
  d = smin(d, limb(p, head + vec2(-0.012, 0.012), mix(head, tip, 0.5) + vec2(-0.025, 0.0), 0.05, 0.034), 0.015);
  d = smin(d, limb(p, mix(head, tip, 0.5) + vec2(-0.025, 0.0), tip, 0.034, 0.008), 0.01);
  float up = mix(2.5, 0.35, lift) + 0.15 * sway;
  vec2 elbowR = shR + 0.15 * dir(up);
  vec2 handR = elbowR + 0.14 * dir(up - mix(0.3, 0.7, lift));
  d = smin(d, limb(p, shR, elbowR, 0.024, 0.018), 0.01);
  d = min(d, limb(p, elbowR, handR, 0.018, 0.012));
  d = min(d, blob(p, handR, vec2(0.016, 0.022)));
  vec2 elbowL = shL + vec2(-0.1, -0.09);
  vec2 handL = hip + vec2(-0.08, 0.075);
  if (style >= 0.5) {
    float upL = -mix(2.5, 0.35, 1.0 - lift) + 0.15 * sway;
    elbowL = shL + 0.15 * dir(upL);
    handL = elbowL + 0.14 * dir(upL + mix(0.3, 0.7, 1.0 - lift));
  }
  d = smin(d, limb(p, shL, elbowL, 0.024, 0.018), 0.01);
  d = min(d, limb(p, elbowL, handL, 0.018, 0.012));
  return d;
}
"#;

pub const EFFECTS: &[Effect] = &[
    Effect {
        // A woman dancing in the spotlights, a silhouette against the coloured light.
        id: "dancer",
        name: "Dancer",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = p * (1.0 - 0.04 * kick);
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float floorY = -0.9;
  vec3 col = a * (0.04 + exp(-dot(q, q) * 1.6) * (0.35 + 0.25 * energy + 0.2 * beat));
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    float aim = (fi - 1.5) * 0.3 + 0.3 * sin(phase * (0.13 + 0.04 * fi) + fi * 1.7);
    col += mix(a, b, mod(fi, 2.0)) * cone(q, vec2((fi - 1.5) * 0.6, 1.2), aim, 0.08) * (0.25 + 0.15 * energy + 0.15 * beat);
  }
  float scale = 1.75;
  float lift = 0.5 + 0.5 * sin(phase * 0.45);
  if (q.y < floorY) {
    // A shiny floor, with her reflection.
    float below = floorY - q.y;
    col = col * 0.35 + b * 0.25 * exp(-q.x * q.x * 3.0) * exp(-below * 8.0) * (0.6 + 0.4 * energy);
    float m = dancer(vec2(q.x, below) / scale, swing, kick, lift, variant) * scale;
    col *= 1.0 - 0.8 * smoothstep(px, -px, m);
  }
  float d = dancer((q - vec2(0.0, floorY)) / scale, swing, kick, lift, variant) * scale;
  float rim = smoothstep(-0.025, 0.0, d);
  vec3 body = vec3(0.006) + b * rim * (0.5 + 0.3 * energy + 0.2 * beat);
  return mix(col, body, smoothstep(px, -px, d));
}"#,
    },
    Effect {
        // Behind a cocktail bar: backlit bottles on the shelves, a neon sign, drinks on the
        // counter and lights out of focus.
        id: "bar",
        name: "Cocktail bar",
        batch: Batch::Club,
        shader: r#"
float bottle(vec2 p, float tall, float wide) {
  float d = rect(p, vec2(0.0, tall * 0.33), vec2(wide, tall * 0.33), 0.014);
  d = smin(d, blob(p, vec2(0.0, tall * 0.64), vec2(wide * 0.95, tall * 0.12)), 0.02);
  return smin(d, limb(p, vec2(0.0, tall * 0.66), vec2(0.0, tall), 0.016, 0.012), 0.02);
}
float martini(vec2 p) {
  float bowl = max(p.y - 0.26, (abs(p.x) - (p.y - 0.13) * 0.72) * 0.8);
  float stem = rect(p, vec2(0.0, 0.07), vec2(0.006, 0.07), 0.0);
  return min(min(bowl, stem), blob(p, vec2(0.0, 0.006), vec2(0.05, 0.008)));
}
float highball(vec2 p) {
  return min(rect(p, vec2(0.0, 0.1), vec2(0.045, 0.1), 0.008), limb(p, vec2(0.01, 0.12), vec2(0.05, 0.27), 0.004, 0.004));
}
vec3 effect(vec2 p) {
  vec2 q = p * (1.0 - 0.02 * kick) + vec2(0.06 * sin(phase * 0.05), 0.0);
  vec3 a = lamp(phase * 0.2, 0.0);
  vec3 b = lamp(phase * 0.2, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec3 col = mix(vec3(0.03, 0.02, 0.025), a * 0.08, smoothstep(-0.4, 1.0, q.y));
  // Two shelves of bottles, lit from below.
  for (int row = 0; row < 2; row++) {
    float shelf = -0.1 + 0.4 * float(row);
    float y = q.y - shelf;
    vec3 strip = row == 0 ? a : b;
    float light = 0.6 + 0.3 * energy + 0.2 * beat;
    col += strip * 0.3 * exp(-max(y, 0.0) * 6.0) * step(0.0, y) * light;
    float w = 0.15;
    float cell = floor(q.x / w + 0.5);
    float seed = hash(vec2(cell, float(row) + 5.0));
    float tall = 0.22 + 0.11 * seed;
    float d = bottle(vec2(q.x - cell * w + (seed - 0.5) * 0.02, y - 0.012), tall, 0.034 + 0.016 * fract(seed * 7.3));
    vec3 glass = hue(seed * 0.7 + 0.15 * float(row), vec3(0.0, 0.33, 0.67));
    glass *= glass;
    float lit = 0.35 + 0.3 * energy + 1.1 * beat * step(0.65, fract(seed * 13.0 + floor(phase * 0.25) * 0.37));
    float liquid = step(y, tall * (0.3 + 0.35 * fract(seed * 3.1)));
    vec3 inBottle = glass * (0.12 + 0.5 * liquid) * lit + strip * 0.3 * liquid * exp(-max(y, 0.0) * 4.0) * light;
    inBottle += vec3(0.25) * smoothstep(-0.01, 0.0, d);
    col = mix(col, inBottle, smoothstep(px, -px, d));
    col = mix(col, strip * 0.5 + 0.06, smoothstep(0.012, 0.004, abs(y + 0.006)));
  }
  // A neon cocktail glass on the wall.
  vec2 n = (q - vec2(0.0, 0.66)) / 0.75;
  float neon = min(abs(martini(n)), abs(length(n - vec2(0.03, 0.2)) - 0.018)) * 0.9;
  col += b * 0.004 / (neon + 0.004) * (0.55 + 0.25 * energy + 0.25 * beat);
  // The counter, with drinks on it.
  float top = -0.45;
  if (q.y < top) {
    float y = top - q.y;
    vec3 wood = vec3(0.05, 0.026, 0.015) * (0.75 + 0.25 * sin(q.x * 37.0 + 2.0 * sin(q.y * 19.0)));
    wood *= 0.7 + 0.3 * smoothstep(0.0, 0.01, abs(fract(q.x * 1.4) - 0.5) - 0.01);
    col = wood + a * 0.25 * exp(-y * 40.0) * (0.6 + 0.4 * energy) + b * 0.04 * exp(-y * 3.0);
  }
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    vec2 g = q - vec2(-1.1 + 0.72 * fi + 0.1 * sin(fi * 3.0), top - 0.01);
    bool tall = mod(fi, 2.0) > 0.5;
    float d = tall ? highball(g) : martini(g);
    float wet = tall ? step(0.012, g.y) * step(g.y, 0.15) : step(0.14, g.y) * step(g.y, 0.235);
    vec3 drink = lamp(phase * 0.2 + fi * 0.27, fi * 0.29) * (0.35 + 0.25 * energy + 0.3 * beat);
    vec3 fill = mix(col * 0.7 + 0.02, drink, wet) + vec3(0.35) * smoothstep(-0.006, 0.0, d);
    col = mix(col, fill, smoothstep(px, -px, d));
  }
  // Lights out of focus, close up.
  vec2 bq = q * 2.2 + vec2(phase * 0.05, 0.3 * sin(phase * 0.03));
  vec2 bc = floor(bq);
  float bs = hash(bc + 0.5);
  vec2 centre = bc + 0.5 + 0.2 * vec2(sin(bs * 20.0 + phase * 0.1), cos(bs * 13.0 + phase * 0.08));
  float r = 0.14 + 0.14 * bs;
  float bokeh = smoothstep(r, r - 0.05, length(bq - centre)) * step(0.55, bs);
  return col + mix(a, b, fract(bs * 5.0)) * bokeh * (0.06 + 0.06 * mid + 0.05 * beat);
}"#,
    },
    Effect {
        // A lit dancefloor, its tiles changing with the music, and people dancing on it.
        id: "dancefloor",
        name: "Dancefloor",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = p * (1.0 - 0.03 * kick);
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float horizon = 0.1;
  vec3 col;
  if (q.y > horizon) {
    col = a * (0.03 + 0.3 * exp(-(q.y - horizon) * 4.0) * (0.6 + 0.3 * energy));
    for (int i = 0; i < 6; i++) {
      float fi = float(i);
      vec3 c = mod(fi, 2.0) < 0.5 ? a : b;
      vec2 at = vec2((fi - 2.5) * 0.55, 0.9);
      float aim = 0.4 * (fi - 2.5) / 2.5 + 0.3 * sin(phase * 0.15 + fi * 1.3);
      float light = 0.5 + 0.3 * energy + 0.3 * beat;
      col += c * (0.012 / (length(q - at) + 0.02) + 0.15 * cone(q, at, aim, 0.07)) * light;
    }
    col = mix(col, vec3(0.06), smoothstep(0.014, 0.006, abs(q.y - 0.94)));
  } else {
    float z = 0.45 / (horizon + 0.02 - q.y);
    vec2 f = vec2(q.x * z, z) * 2.2;
    vec2 tile = floor(f);
    vec2 inTile = abs(fract(f) - 0.5);
    float gap = smoothstep(0.5, 0.45 - 0.01 * z, max(inTile.x, inTile.y));
    float e = phase * 0.3;
    float s0 = step(0.55, hash(tile + floor(e) * vec2(3.7, 1.3)));
    float s1 = step(0.55, hash(tile + floor(e + 1.0) * vec2(3.7, 1.3)));
    float on = mix(s0, s1, smoothstep(0.85, 1.0, fract(e)));
    vec3 c = mix(a, b, step(0.5, hash(tile + 0.3)));
    float light = (0.08 + on * (0.45 + 0.25 * energy + 0.3 * beat)) * gap;
    col = c * light * exp(-z * 0.08) * smoothstep(14.0, 5.0, z) + a * 0.04 + b * 0.15 * exp((q.y - horizon) * 10.0);
  }
  float count = 3.0 + floor(variant * 2.0);
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    if (fi >= count) { break; }
    float depth = 0.8 * (count - 1.0 - fi) / (count - 1.0);
    float scale = mix(1.0, 0.5, depth);
    float side = mod(fi, 2.0) < 0.5 ? -1.0 : 1.0;
    float x = side * (0.2 + 0.75 * fract(fi * 0.618 + variant)) + 0.1 * sin(fi * 2.3 + phase * 0.07);
    vec2 at = (q - vec2(x, mix(-0.98, -0.3, depth))) / scale;
    at.x *= side;
    float d = dancer(at, swing * side, kick, 0.5 + 0.5 * sin(phase * 0.4 + fi * 1.9), fract(variant * 3.0 + fi * 0.5)) * scale;
    float rim = smoothstep(-0.02 * scale, 0.0, d);
    vec3 body = vec3(0.005) + (side > 0.0 ? a : b) * rim * (0.4 + 0.3 * energy);
    col = mix(col, body, smoothstep(px, -px, d));
  }
  return col;
}"#,
    },
    Effect {
        // In the crowd at the front: lasers and lights from the stage, hands in the air.
        id: "crowd",
        name: "Hands up",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = p;
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 stage = vec2(0.0, 0.2);
  vec3 col = a * (0.03 + 0.3 * exp(-length((q - stage) * vec2(0.6, 1.6))) * (0.6 + 0.3 * energy + 0.2 * beat));
  float count = 5.0 + floor(variant * 4.0);
  float fan = 0.9 + 0.5 * sin(phase * 0.21);
  float aim = 0.35 * sin(phase * 0.13);
  for (int i = 0; i < 8; i++) {
    float fi = float(i);
    if (fi >= count) { break; }
    float t = aim + fan * (fi / (count - 1.0) - 0.5);
    vec2 way = vec2(sin(t), cos(t));
    vec2 r = q - stage;
    float along = dot(r, way);
    float off = abs(r.x * way.y - r.y * way.x);
    float laser = 0.0025 / (off + 0.0025 + 0.004 * max(along, 0.0)) * step(0.0, along) * exp(-along * 0.5);
    col += mix(b, vec3(1.0), 0.2) * laser * (0.35 + 0.35 * energy + 0.3 * beat);
  }
  col += b * cone(q, vec2(-1.7, 1.1), 0.8 + 0.3 * sin(phase * 0.17), 0.12) * (0.3 + 0.2 * beat);
  col += a * cone(q, vec2(1.7, 1.1), -0.8 - 0.3 * sin(phase * 0.19), 0.12) * (0.3 + 0.2 * beat);
  for (int row = 0; row < 2; row++) {
    float fr = float(row);
    float scale = mix(0.5, 0.95, fr);
    float headY = mix(-0.32, -0.6, fr);
    float w = 0.36 * scale;
    float cellX = floor(q.x / w);
    float d = q.y - (headY - 0.3 * scale);
    for (int k = -1; k <= 1; k++) {
      float c = cellX + float(k);
      float s = hash(vec2(c, fr + 11.0));
      float jump = kick * (0.03 + 0.05 * s) * step(0.3, s);
      vec2 head = vec2((c + 0.5 + 0.3 * (s - 0.5)) * w, headY + (0.04 * (s - 0.5) + jump) * scale);
      float up = 0.75 + 0.25 * sin(phase * 0.5 + s * 6.0);
      vec2 arms = vec2(step(0.5, fract(s * 3.7)), step(0.45, fract(s * 5.3))) * up;
      float sway = swing * (fract(s * 9.1) < 0.5 ? 1.0 : -1.0);
      d = min(d, person((q - head) / scale, arms, sway) * scale);
    }
    float rim = smoothstep(-0.015, 0.0, d);
    vec3 body = col * (0.3 - 0.27 * fr) + a * rim * (0.25 + 0.2 * energy) * (1.0 - 0.5 * fr);
    col = mix(col, body, smoothstep(px, -px, d));
  }
  return col;
}"#,
    },
    Effect {
        // A mirror ball turning above the floor, throwing spots of light around the room.
        id: "mirror-ball",
        name: "Mirror ball",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec2 q = p;
  vec3 a = lamp(phase * 0.2, 0.0);
  vec3 b = lamp(phase * 0.2, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 ball = vec2(0.0, 0.5 + 0.015 * kick);
  float radius = 0.2;
  vec2 r = q - ball;
  float dist = length(r);
  vec3 col = mix(vec3(0.015, 0.01, 0.03), a * 0.05, smoothstep(1.0, -1.0, q.y));
  // Spots of light sweeping round the room.
  vec2 sq = q * vec2(4.0, 5.0);
  sq.x += phase * 0.35 + hash(vec2(floor(sq.y), 1.0)) * 7.0;
  vec2 cell = floor(sq);
  float s = hash(cell + 2.0);
  vec2 centre = cell + 0.5 + 0.3 * vec2(s - 0.5, fract(s * 9.0) - 0.5);
  float spot = smoothstep(0.16, 0.08, length((sq - centre) * vec2(1.0, 0.8))) * step(0.35, s);
  vec3 sc = mix(vec3(1.0), s < 0.6 ? a : b, 0.6);
  col += sc * spot * (0.25 + 0.3 * energy + 0.25 * beat) * (1.0 - 0.7 * smoothstep(radius * 2.0, radius, dist));
  // Faint rays through the haze, and the spotlights on the ball.
  float rays = pow(max(sin(atan(r.y, r.x) * 9.0 + phase * 0.2), 0.0), 30.0);
  col += mix(a, b, 0.5) * rays * 0.08 * exp(-dist * 0.8) * step(radius, dist) * (0.5 + 0.5 * energy);
  col += a * cone(q, vec2(-1.5, -1.05), 2.37 + 0.05 * sin(phase * 0.2), 0.06) * 0.35;
  col += b * cone(q, vec2(1.5, -1.05), -2.37 - 0.05 * sin(phase * 0.23), 0.06) * 0.35;
  col += mix(a, b, 0.5) * 0.15 * exp(-max(dist - radius, 0.0) * 6.0) * (0.6 + 0.4 * energy);
  col += vec3(0.12) * smoothstep(px * 1.5, 0.0, abs(q.x - ball.x)) * step(ball.y + radius, q.y);
  float rl = dist / radius;
  if (rl < 1.0) {
    vec3 n = vec3(r / radius, sqrt(1.0 - rl * rl));
    vec2 facet = vec2((atan(n.x, n.z) + phase * 0.15) * 40.0 / TAU, asin(n.y) * 12.0 / 3.14159265);
    vec2 fl = fract(facet);
    float fs = hash(floor(facet) + 4.0);
    float edge = smoothstep(0.0, 0.12, min(min(fl.x, 1.0 - fl.x), min(fl.y, 1.0 - fl.y)));
    float shade = 0.15 + 0.5 * n.z * (0.5 + 0.5 * n.y);
    float sparkle = pow(fs, 12.0) * (0.6 + 0.8 * treble + 0.8 * beat);
    vec3 mirror = (vec3(shade) * mix(vec3(0.6), mix(a, b, fs), 0.5) + vec3(sparkle)) * edge + vec3(0.03);
    col = mix(col, mirror, smoothstep(1.0, 1.0 - px / radius, rl));
  }
  // Two dancers below.
  for (int i = 0; i < 2; i++) {
    float fi = float(i);
    float side = i == 0 ? 1.0 : -1.0;
    vec2 at = (q - vec2(-0.55 * side, -1.02)) / 0.9;
    at.x *= side;
    float d = dancer(at, swing * side, kick, 0.5 + 0.5 * sin(phase * 0.4 + fi * 2.0), side > 0.0 ? variant : 1.0 - variant) * 0.9;
    float rim = smoothstep(-0.02, 0.0, d);
    col = mix(col, vec3(0.005) + (side > 0.0 ? a : b) * rim * (0.4 + 0.3 * energy), smoothstep(px, -px, d));
  }
  return col;
}"#,
    },
    Effect {
        // A dark crowd waving glow sticks, their trails hanging in the air (late-90s raves).
        id: "glow-sticks",
        name: "Glow sticks",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  float px = 2.5 / min(size.x, size.y);
  vec3 trail = max(before(p) * keep(0.88) - 0.006, 0.0);
  vec3 col = a * (0.03 + 0.22 * exp(-length((p - vec2(0.0, -0.1)) * vec2(0.45, 1.3))) * (0.6 + 0.3 * energy));
  vec3 light = vec3(0.0);
  float body = 9.0;
  for (int i = 0; i < 8; i++) {
    float fi = float(i);
    float s = hash(vec2(fi, 3.0));
    float side = mod(fi, 2.0) < 0.5 ? 1.0 : -1.0;
    float scale = 0.75 + 0.15 * s;
    vec2 head = vec2((fi - 3.5) * 0.46 + 0.1 * (s - 0.5), -0.5 + 0.05 * s + 0.03 * kick * step(0.4, s));
    float raised = 0.7 + 0.3 * sin(phase * (0.5 + 0.3 * s) + fi);
    float sw = swing * side;
    // The raised hand, where person() draws it.
    float t = mix(2.8, 0.3, raised) + 0.25 * sw;
    vec2 e = vec2(0.14, -0.22) + 0.25 * dir(t);
    vec2 hand = e + 0.23 * dir(t - 0.3 - 0.2 * sw);
    hand = head + vec2(hand.x * side, hand.y) * scale;
    vec2 local = (p - head) / scale;
    local.x *= side;
    body = min(body, person(local, vec2(0.0, raised), sw) * scale);
    float ang = side * (0.3 + 1.1 * sin(phase * (0.45 + 0.4 * s) + fi * 2.0)) + 0.4 * sw;
    float d = limb(p, hand - 0.04 * dir(ang), hand + 0.2 * dir(ang), 0.007, 0.007);
    vec3 c = neon(s * 3.0 + 0.5 * floor(fi / 3.0));
    light += c * (0.004 / (max(d, 0.0) + 0.004) * (0.5 + 0.3 * energy + 0.2 * beat) + 0.6 * smoothstep(px, -px, d));
  }
  col = max(col + light, trail);
  float rim = smoothstep(-0.015, 0.0, body);
  return mix(col, vec3(0.004) + a * rim * 0.45, smoothstep(px, -px, body));
}"#,
    },
    Effect {
        // The acid house smiley, bouncing over a flyer of little ones.
        id: "smiley",
        name: "Acid smiley",
        batch: Batch::Club,
        shader: r#"
vec2 smiley(vec2 q) {
  float eyes = blob(vec2(abs(q.x), q.y), vec2(0.33, 0.28), vec2(0.11, 0.2));
  float arc = max(abs(length(q - vec2(0.0, 0.2)) - 0.62) - 0.07, q.y + 0.05);
  arc = min(arc, length(vec2(abs(q.x) - 0.567, q.y + 0.05)) - 0.07);
  return vec2(length(q) - 1.0, min(eyes, arc));
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 g = turn(0.35) * p * 2.6 + vec2(phase * 0.12, phase * 0.04);
  vec2 cell = floor(g);
  float check = mod(cell.x + cell.y, 2.0);
  vec2 sm = smiley((fract(g) - 0.5) / 0.34) * 0.34 / 2.6;
  vec3 col = mix(a, b, check) * 0.16;
  col = mix(col, mix(b, a, check) * 0.5, smoothstep(px, -px, sm.x));
  col = mix(col, vec3(0.02), smoothstep(px, -px, max(sm.y, sm.x)));
  float radius = 0.55 + 0.05 * bass + 0.06 * kick;
  vec2 c = p - vec2(0.04 * sin(phase * 0.31), 0.03 * sin(phase * 0.5));
  col += a * 0.35 * exp(-max(length(c) - radius, 0.0) * 5.0) * (0.6 + 0.3 * energy + 0.2 * beat);
  vec2 big = smiley(turn(0.25 * swing + 0.1 * sin(phase * 0.23)) * c / radius) * radius;
  vec3 yellow = vec3(1.0, 0.84, 0.1) * (0.82 + 0.1 * energy + 0.1 * beat);
  col = mix(col, vec3(0.02), smoothstep(px, -px, big.x - 0.018));
  col = mix(col, yellow, smoothstep(px, -px, big.x + 0.012));
  return mix(col, vec3(0.02), smoothstep(px, -px, max(big.y, big.x)));
}"#,
    },
    Effect {
        // Two turntables and a mixer from above: records spinning, meters jumping.
        id: "decks",
        name: "Decks",
        batch: Batch::Club,
        shader: r#"
vec3 deck(vec2 q, vec3 col, vec3 a, vec3 b, float px) {
  float body = rect(q, vec2(0.0), vec2(0.6, 0.48), 0.04);
  col = mix(col, vec3(0.15, 0.15, 0.16) + 0.04 * q.y, smoothstep(px, -px, body));
  col += vec3(0.18) * smoothstep(-0.012, 0.0, body) * step(body, 0.0);
  vec2 c = q - vec2(-0.08, 0.0);
  float r = length(c);
  float ang = atan(c.y, c.x);
  // Strobe dots round the platter, and its rim.
  float strobe = length(vec2(r - 0.452, (fract(ang / TAU * 90.0) - 0.5) * 0.0316));
  col = mix(col, b * 0.8, smoothstep(0.008, 0.005, strobe));
  col = mix(col, vec3(0.45), smoothstep(px, -px, abs(r - 0.428) - 0.008));
  if (r < 0.42) {
    float grooves = 0.05 + 0.015 * sin(r * 420.0) * step(0.15, r) * step(r, 0.4);
    float sheen = pow(abs(cos(ang - 0.9)), 30.0) * 0.22 * step(0.14, r);
    vec3 vinyl = vec3(grooves + sheen);
    float spin = phase * 1.2;
    vec3 label = mix(a, b, step(0.0, sin(ang - spin))) * 0.8;
    vinyl = mix(vinyl, label, smoothstep(0.132, 0.128, r));
    vinyl = mix(vinyl, vec3(0.7), smoothstep(0.013, 0.009, r));
    col = mix(col, vinyl, smoothstep(0.42, 0.42 - px, r));
  }
  // The tonearm, resting in the groove.
  vec2 pivot = vec2(0.44, 0.3);
  vec2 stylus = vec2(-0.08, 0.0) + 0.3 * vec2(cos(-0.45), sin(-0.45));
  float arm = limb(q, pivot + vec2(0.04, 0.11), pivot, 0.03, 0.012);
  arm = min(arm, limb(q, pivot, stylus + vec2(0.05, 0.06), 0.011, 0.011));
  arm = min(arm, limb(q, stylus + vec2(0.05, 0.06), stylus, 0.02, 0.018));
  float base = length(q - pivot) - 0.055;
  col = mix(col, vec3(0.06), smoothstep(px, -px, base));
  col = mix(col, vec3(0.55) + 0.2 * smoothstep(-0.01, 0.0, arm), smoothstep(px, -px, arm));
  // Pitch fader and start button.
  col = mix(col, vec3(0.03), smoothstep(px, -px, rect(q, vec2(0.52, -0.15), vec2(0.012, 0.22), 0.005)));
  col = mix(col, vec3(0.6), smoothstep(px, -px, rect(q, vec2(0.52, -0.12 + 0.05 * sin(phase * 0.07)), vec2(0.035, 0.018), 0.005)));
  col = mix(col, vec3(0.3), smoothstep(px, -px, rect(q, vec2(-0.5, -0.4), vec2(0.05, 0.03), 0.008)));
  return col;
}
vec3 desk(vec2 q, vec3 col, vec3 a, vec3 b, float px) {
  float body = rect(q, vec2(0.0), vec2(0.19, 0.48), 0.02);
  col = mix(col, vec3(0.07), smoothstep(px, -px, body));
  // Knobs, their pointers turning with the music.
  for (int i = 0; i < 6; i++) {
    float fi = float(i);
    vec2 k = vec2(mod(fi, 2.0) < 0.5 ? -0.11 : 0.11, 0.36 - 0.1 * floor(fi / 2.0));
    float turnTo = -2.0 + 4.0 * hash(vec2(fi, 9.0)) + 0.4 * sin(phase * 0.1 + fi);
    col = mix(col, vec3(0.2), smoothstep(px, -px, length(q - k) - 0.032));
    col = mix(col, vec3(0.9), smoothstep(px, -px, limb(q, k, k + 0.026 * dir(turnTo), 0.004, 0.004)));
  }
  // Two meters.
  for (int i = 0; i < 2; i++) {
    float x = i == 0 ? -0.025 : 0.025;
    float level = i == 0 ? 0.3 + 0.7 * max(bass, beat) : 0.25 + 0.7 * max(mid, beat * 0.8);
    float seg = floor((q.y + 0.3) / 0.03);
    vec2 cell = vec2(q.x - x, q.y + 0.3 - (seg + 0.5) * 0.03);
    float inSeg = step(abs(cell.x), 0.012) * step(abs(cell.y), 0.01) * step(0.0, seg) * step(seg, 11.0);
    vec3 c = seg < 8.0 ? vec3(0.2, 1.0, 0.3) : (seg < 10.0 ? vec3(1.0, 0.8, 0.1) : vec3(1.0, 0.15, 0.1));
    col = mix(col, c * (step(seg, level * 12.0) * 0.85 + 0.08), inSeg);
  }
  // Channel faders and the crossfader.
  for (int i = 0; i < 2; i++) {
    float x = i == 0 ? -0.11 : 0.11;
    col = mix(col, vec3(0.02), smoothstep(px, -px, rect(q, vec2(x, -0.17), vec2(0.008, 0.14), 0.004)));
    float y = -0.31 + 0.24 * (0.75 + 0.2 * sin(phase * 0.05 + float(i) * 2.0));
    col = mix(col, vec3(0.75), smoothstep(px, -px, rect(q, vec2(x, y), vec2(0.03, 0.014), 0.004)));
  }
  col = mix(col, vec3(0.02), smoothstep(px, -px, rect(q, vec2(0.0, -0.41), vec2(0.12, 0.008), 0.004)));
  col = mix(col, vec3(0.8), smoothstep(px, -px, rect(q, vec2(0.08 * swing, -0.41), vec2(0.016, 0.03), 0.004)));
  return col;
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = p * (1.05 - 0.02 * kick);
  vec3 col = vec3(0.012) + a * 0.12 * exp(-length(q - vec2(-1.6, 1.0)) * 1.2) + b * 0.12 * exp(-length(q - vec2(1.6, -1.0)) * 1.2);
  col = deck(q + vec2(0.84, 0.0), col, a, b, px);
  col = deck(q - vec2(0.84, 0.0), col, b, a, px);
  return desk(q, col, a, b, px);
}"#,
    },
    Effect {
        // A wall of speakers, the cones pumping with the bass.
        id: "sound-system",
        name: "Sound system",
        batch: Batch::Club,
        shader: r#"
vec3 speaker(vec2 f, float radius, vec3 col, vec3 light, float px) {
  float r = length(f) / radius;
  col += light * 0.5 * exp(-abs(r - 1.07) * 30.0) * (0.45 + 0.3 * energy + 0.3 * beat);
  if (r > 1.02) { return col; }
  float push = 0.1 * kick + 0.06 * bass;
  vec2 n = f / (length(f) + 0.0001);
  float lit = dot(n, vec2(-0.6, 0.8));
  float rc = r * (1.0 - push);
  float shade;
  if (r > 0.9) {
    shade = 0.07 + 0.06 * lit;
  } else if (r > 0.82) {
    shade = 0.05 + 0.1 * (0.5 + 0.5 * lit * sin((r - 0.82) / 0.08 * 3.14159));
  } else if (rc > 0.3) {
    shade = 0.025 + 0.035 * (1.0 - rc) - 0.02 * lit * rc + 0.006 * sin(rc * 60.0);
  } else {
    shade = 0.06 + 0.14 * (1.0 - rc / 0.3) * (0.7 + 0.3 * lit) + 0.08 * push;
  }
  return mix(col, vec3(shade * 1.5) + light * 0.04, smoothstep(1.02, 1.02 - px / radius, r));
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = p * (1.0 - 0.015 * kick);
  vec3 col = mix(a, b, 0.5 + 0.4 * q.x) * 0.08;
  vec2 box = vec2(0.82, 0.66);
  vec2 g = (q + vec2(1.64, 0.99)) / box;
  vec2 cell = floor(g);
  vec2 f = (fract(g) - 0.5) * box;
  if (cell.x >= 0.0 && cell.x <= 3.0 && cell.y >= 0.0 && cell.y <= 2.0) {
    float cab = rect(f, vec2(0.0), box * 0.5 - 0.012, 0.015);
    col = mix(col, vec3(0.03, 0.03, 0.033), smoothstep(px, -px, cab));
    vec3 light = mod(cell.x + cell.y, 2.0) < 0.5 ? a : b;
    col += light * 0.25 * smoothstep(-0.012, 0.0, cab) * step(cab, 0.0);
    if (cell.y < 2.0) {
      col = speaker(f, 0.27, col, light, px);
    } else {
      float horn = rect(f, vec2(0.0, 0.14), vec2(0.3, 0.1), 0.02);
      float throat = rect(f, vec2(0.0, 0.14), vec2(0.04, 0.025), 0.01);
      vec2 h = (f - vec2(0.0, 0.14)) / vec2(0.3, 0.1);
      float flare = 0.03 + 0.07 * max(abs(h.x), abs(h.y));
      col = mix(col, vec3(flare), smoothstep(px, -px, horn));
      col = mix(col, vec3(0.0), smoothstep(px, -px, throat));
      col = speaker(f - vec2(0.0, -0.12), 0.14, col, light, px);
    }
  }
  // The shock wave of each beat in the air.
  float wavefront = length(q) - ripple * 1.5;
  return col * (1.0 + 0.25 * rippleStrength * exp(-wavefront * wavefront * 40.0));
}"#,
    },
    Effect {
        // A big-room main stage: an LED screen, flames on the drop and the crowd in front.
        id: "main-stage",
        name: "Main stage",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec2 q = p;
  float light = 0.4 + 0.35 * energy + 0.25 * beat;
  vec3 col = vec3(0.01) + a * 0.04;
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    col += mix(a, b, mod(fi, 2.0)) * cone(q, vec2((fi - 1.5) * 0.9, -0.3), 3.14159 + 0.35 * sin(phase * 0.15 + fi * 1.4), 0.05) * 0.5 * light;
  }
  vec2 s = q - vec2(0.0, 0.3);
  vec2 extent = vec2(1.35, 0.55);
  float frame = rect(s, vec2(0.0), extent + 0.04, 0.0);
  col = mix(col, vec3(0.06), smoothstep(px, -px, frame));
  if (abs(s.x) < extent.x && abs(s.y) < extent.y) {
    float pitch = 0.028;
    vec2 c = (floor(s / pitch) + 0.5) * pitch;
    float led = smoothstep(0.5, 0.3, length(fract(s / pitch) - 0.5));
    float n = floor(variant * 3.0);
    float v = fract(abs(c.x) * 1.2 - abs(c.y) * 0.8 - phase * 0.3);
    if (n > 0.5) { v = fract(length(c * vec2(1.0, 1.6)) * 1.5 - phase * 0.3); }
    if (n > 1.5) { v = fract((c.x + c.y) * 1.2 - phase * 0.3); }
    vec3 shown = mix(a, b, step(0.5, v)) * (0.25 + 0.35 * smoothstep(0.0, 0.12, v) * smoothstep(0.5, 0.38, v));
    float diamond = abs(abs(c.x) + abs(c.y) * 1.4 - 0.22 - 0.05 * kick);
    shown = mix(shown, vec3(1.0), smoothstep(0.03, 0.015, diamond) * 0.8);
    col = shown * led * light * 1.3;
  }
  // The stage, with flame jets that fire in lively passages.
  if (q.y < -0.3) {
    col = vec3(0.012) + a * 0.08 * exp((q.y + 0.3) * 10.0);
  }
  float fire = smoothstep(0.45, 0.85, energy);
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    vec2 l = q - vec2((fi - 1.5) * 0.8, -0.3);
    float tall = 0.06 + 0.35 * kick * fire;
    float t = l.y / tall;
    float wobble = noise(vec2(l.x * 14.0, l.y * 9.0 - phase * 3.0));
    float flame = smoothstep(0.0, 0.05, l.y) * smoothstep(1.0, 0.6, t + 0.3 * wobble) * smoothstep(0.06 * (1.0 - t) + 0.01, 0.0, abs(l.x) - 0.02 * (wobble - 0.5));
    col += mix(vec3(1.0, 0.85, 0.45), vec3(1.0, 0.3, 0.02), clamp(t, 0.0, 1.0)) * flame * fire;
    col += vec3(1.0, 0.45, 0.1) * 0.25 * fire * kick * exp(-length(l - vec2(0.0, 0.1)) * 5.0);
  }
  // The crowd.
  float w = 0.3;
  float cellX = floor(q.x / w);
  float d = q.y + 0.95;
  for (int k = -1; k <= 1; k++) {
    float c = cellX + float(k);
    float h = hash(vec2(c, 31.0));
    vec2 head = vec2((c + 0.5 + 0.3 * (h - 0.5)) * w, -0.7 + 0.04 * h + 0.03 * kick * step(0.3, h));
    vec2 arms = vec2(step(0.55, fract(h * 3.7)), step(0.5, fract(h * 5.3))) * (0.75 + 0.25 * sin(phase * 0.5 + h * 6.0));
    d = min(d, person((q - head) / 0.6, arms, swing * (h < 0.5 ? 1.0 : -1.0)) * 0.6);
  }
  return mix(col, vec3(0.004) + a * smoothstep(-0.012, 0.0, d) * 0.3, smoothstep(px, -px, d));
}"#,
    },
    Effect {
        // Sunset on a Balearic terrace: the sun going into the sea, palms, festoon lights and
        // people at the rail.
        id: "sunset",
        name: "Sunset terrace",
        batch: Batch::Club,
        shader: r#"
float palm(vec2 p, float sway) {
  vec2 top = vec2(0.15 + 0.03 * sway, 1.0);
  float d = limb(p, vec2(0.0), vec2(0.1, 0.5), 0.035, 0.028);
  d = min(d, limb(p, vec2(0.1, 0.5), top, 0.028, 0.02));
  for (int i = 0; i < 7; i++) {
    float fi = float(i);
    float ang = -1.9 + fi * 0.63 + 0.08 * sway * sin(fi * 1.3 + 1.0);
    vec2 midway = top + 0.22 * dir(ang);
    vec2 end = midway + 0.22 * dir(ang + sign(ang + 0.001) * 0.7);
    d = min(d, limb(p, top, midway, 0.012, 0.03));
    d = min(d, limb(p, midway, end, 0.03, 0.004));
  }
  return d;
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float horizon = -0.12;
  float glowS = 0.6 + 0.3 * energy + 0.15 * beat;
  vec3 sun = vec3(1.0, 0.8, 0.4);
  vec2 sunAt = vec2(0.3, horizon + 0.1 + 0.01 * sin(phase * 0.02));
  vec3 col;
  if (p.y > horizon) {
    float h = p.y - horizon;
    col = mix(vec3(1.0, 0.45, 0.15), vec3(0.8, 0.2, 0.42), smoothstep(0.0, 0.5, h));
    col = mix(col, vec3(0.12, 0.04, 0.25), smoothstep(0.35, 1.15, h));
    float sd = length(p - sunAt);
    col = mix(col, sun, smoothstep(0.2 + px, 0.2 - px, sd));
    col += sun * 0.3 * exp(-max(sd - 0.2, 0.0) * 4.0) * glowS;
  } else {
    float depth = horizon - p.y;
    col = mix(vec3(0.55, 0.2, 0.25), vec3(0.07, 0.03, 0.13), smoothstep(0.0, 0.45, depth));
    float wide = 0.18 + depth * 0.7;
    float under = smoothstep(wide, wide * 0.4, abs(p.x - sunAt.x));
    float r = noise(vec2(p.x * 5.0 / (depth + 0.08), 2.5 / (depth + 0.04) + phase * 0.3));
    col += sun * smoothstep(0.5, 0.75, r) * under * 0.8 * glowS * exp(-depth * 2.5);
  }
  // People at the rail, then the rail.
  float w = 0.32;
  float cellX = floor(p.x / w);
  float d = p.y + 0.62;
  for (int k = -1; k <= 1; k++) {
    float c = cellX + float(k);
    float h = hash(vec2(c, 41.0));
    vec2 head = vec2((c + 0.5 + 0.3 * (h - 0.5)) * w, -0.4 + 0.05 * h + 0.02 * kick * step(0.4, h));
    vec2 arms = vec2(step(0.6, fract(h * 3.7)), step(0.55, fract(h * 5.3))) * (0.75 + 0.25 * sin(phase * 0.4 + h * 6.0));
    d = min(d, person((p - head) / 0.55, arms, swing * (h < 0.5 ? 1.0 : -1.0)) * 0.55);
  }
  float sway = 0.5 * swing + sin(phase * 0.1);
  d = min(d, palm((p - vec2(-1.55, -0.75)) / 1.3, sway) * 1.3);
  d = min(d, palm(vec2(-1.0, 1.0) * (p - vec2(1.5, -0.75)) / 1.1, -sway) * 1.1);
  vec3 dark = vec3(0.05, 0.015, 0.06);
  col = mix(col, dark + vec3(1.0, 0.5, 0.2) * 0.15 * smoothstep(-0.012, 0.0, d), smoothstep(px, -px, d));
  float rail = min(abs(p.y + 0.6) - 0.012, max(abs(fract(p.x * 4.0) - 0.5) / 4.0 - 0.008, p.y + 0.6));
  col = mix(col, dark * 0.5, smoothstep(px, -px, rail));
  if (p.y < -0.72) { col = dark * 0.6; }
  // Festoon lights strung overhead, lit in turn on the beat.
  float x = p.x;
  float wire = 0.92 - 0.22 * (1.0 - x * x / 3.3);
  col = mix(col, vec3(0.02), smoothstep(px, 0.0, abs(p.y - wire) - 0.002));
  float bulbX = (floor(x / 0.2) + 0.5) * 0.2;
  float bulbY = 0.92 - 0.22 * (1.0 - bulbX * bulbX / 3.3) - 0.035;
  float odd = mod(floor(x / 0.2), 2.0);
  float on = 0.45 + 0.25 * energy + 0.35 * beat * (odd < 0.5 ? max(swing, 0.0) : max(-swing, 0.0));
  float bd = length(vec2(x - bulbX, p.y - bulbY));
  vec3 bc = mix(a, b, odd) * 0.5 + 0.5;
  col = mix(col, bc, smoothstep(0.018, 0.012, bd));
  return col + bc * 0.02 / (bd + 0.02) * on * 0.6;
}"#,
    },
    Effect {
        // A sheet of laser light over the crowd, rolling through the smoke.
        id: "laser-sky",
        name: "Laser sky",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.25 * beat;
  float sheet = 0.05 + 0.06 * sin(p.x * 2.2 + phase * 0.35) + 0.03 * sin(p.x * 5.1 - phase * 0.5);
  float above = p.y - sheet;
  float smoke = 0.6 * noise(p * 3.0 + vec2(phase * 0.1, 0.0)) + 0.4 * noise(p * 7.0 - vec2(0.0, phase * 0.07));
  vec3 col = vec3(0.005) + a * 0.03;
  col += b * 0.01 / (abs(above) + 0.01) * light * 0.5;
  col += b * step(0.0, above) * exp(-above * 2.0) * smoke * smoke * 1.4 * light;
  vec2 src = vec2(0.0, -0.02);
  for (int i = 0; i < 6; i++) {
    float fi = float(i);
    float side = mod(fi, 2.0) < 0.5 ? -1.0 : 1.0;
    float t = side * (1.2 + 0.08 * fi + 0.15 * sin(phase * 0.3 + fi));
    vec2 way = vec2(sin(t), cos(t));
    vec2 r = p - src;
    float along = dot(r, way);
    float off = abs(r.x * way.y - r.y * way.x);
    col += a * 0.002 / (off + 0.002 + 0.003 * max(along, 0.0)) * step(0.0, along) * exp(-along * 0.6) * light;
  }
  for (int row = 0; row < 2; row++) {
    float fr = float(row);
    float scale = mix(0.55, 0.95, fr);
    float headY = mix(-0.4, -0.72, fr);
    float w = 0.34 * scale;
    float cellX = floor(p.x / w);
    float d = p.y - (headY - 0.3 * scale);
    for (int k = -1; k <= 1; k++) {
      float c = cellX + float(k);
      float h = hash(vec2(c, fr + 51.0));
      vec2 head = vec2((c + 0.5 + 0.3 * (h - 0.5)) * w, headY + (0.04 * (h - 0.5) + 0.04 * kick * step(0.3, h)) * scale);
      float up = 0.8 + 0.2 * sin(phase * 0.5 + h * 6.0);
      vec2 arms = vec2(step(0.3, fract(h * 3.7)), step(0.35, fract(h * 5.3))) * up;
      d = min(d, person((p - head) / scale, arms, swing * (fract(h * 9.1) < 0.5 ? 1.0 : -1.0)) * scale);
    }
    vec3 body = col * (0.3 - 0.27 * fr) + b * smoothstep(-0.015, 0.0, d) * 0.35 * (1.0 - 0.4 * fr);
    col = mix(col, body, smoothstep(px, -px, d));
  }
  return col;
}"#,
    },
    Effect {
        // Bottle service: champagne held high, sparklers fizzing on top.
        id: "sparklers",
        name: "Bottle service",
        batch: Batch::Club,
        shader: r#"
float champagne(vec2 p) {
  float d = rect(p, vec2(0.0, 0.16), vec2(0.06, 0.16), 0.02);
  d = smin(d, limb(p, vec2(0.0, 0.3), vec2(0.0, 0.46), 0.05, 0.022), 0.04);
  return min(d, rect(p, vec2(0.0, 0.47), vec2(0.026, 0.025), 0.006));
}
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  vec3 col = mix(vec3(0.01), a * 0.1, smoothstep(-1.0, 1.0, p.y));
  vec2 bq = p * 2.0 + vec2(phase * 0.04, 0.2 * sin(phase * 0.03));
  vec2 bc = floor(bq);
  float bs = hash(bc + 0.7);
  vec2 centre = bc + 0.5 + 0.2 * vec2(sin(bs * 20.0 + phase * 0.1), cos(bs * 13.0 + phase * 0.08));
  float br = 0.14 + 0.14 * bs;
  col += mix(a, b, fract(bs * 5.0)) * smoothstep(br, br - 0.05, length(bq - centre)) * step(0.5, bs) * (0.1 + 0.06 * mid);
  float flick = floor(phase * 12.0);
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    float x = (fi - 1.0) * 0.95 + 0.06 * sin(phase * 0.2 + fi * 2.0);
    vec2 base = vec2(x, -0.55 + 0.1 * sin(fi * 1.7) + 0.03 * kick);
    float tilt = 0.25 * sin(fi * 2.1 + 1.0) + 0.08 * swing;
    float big = 1.5;
    vec2 l = turn(tilt) * (p - base) / big;
    float d = champagne(l) * big;
    float arm = limb(p, base + turn(-tilt) * vec2(0.0, 0.08), vec2(x + 0.25 * (fi - 1.0), -1.3), 0.06, 0.09);
    vec2 tip = base + turn(-tilt) * vec2(0.0, 0.53 * big);
    float warm = 0.6 + 0.2 * energy;
    col += vec3(1.0, 0.7, 0.4) * 0.25 * warm * exp(-length(p - tip) * 1.5);
    col = mix(col, vec3(0.006), smoothstep(px, -px, arm));
    vec3 glass = vec3(0.02, 0.07, 0.035) * (1.0 + 2.0 * smoothstep(0.04, 0.0, abs(l.x + 0.025)))
      + vec3(1.0, 0.75, 0.45) * (smoothstep(-0.012, 0.0, d) * 0.5 + 0.35 * smoothstep(0.012, 0.0, abs(l.x - 0.03)) * step(l.y, 0.3)) * warm;
    glass = mix(glass, vec3(0.75, 0.6, 0.3) * warm, step(0.42, l.y));
    col = mix(col, glass, smoothstep(px, -px, d));
    vec2 s = p - tip;
    float r = length(s);
    float k = fract(atan(s.y, s.x) / TAU) * 48.0;
    float id = floor(k);
    float reach = 0.06 + 0.22 * hash(vec2(id + fi * 50.0, flick));
    float line = abs(fract(k) - 0.5) / 48.0 * TAU * r;
    float ray = smoothstep(0.004, 0.0, line) * step(r, reach) * (1.0 - r / reach) * step(0.35, hash(vec2(id, fi + flick * 0.37)));
    vec3 spark = vec3(1.0, 0.85, 0.55);
    col += spark * (ray * 1.2 + 0.015 / (r + 0.015) * warm + 0.12 * exp(-r * 3.0) * warm);
  }
  return col;
}"#,
    },
    Effect {
        // A silent disco: a crowd in light-up headphones, red, green or blue for the channel.
        id: "silent-disco",
        name: "Silent disco",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  float px = 2.5 / min(size.x, size.y);
  vec3 col = vec3(0.02, 0.02, 0.045) + vec3(0.05, 0.04, 0.09) * smoothstep(-0.5, 0.6, p.y);
  for (int row = 0; row < 3; row++) {
    float fr = float(row) / 2.0;
    float scale = mix(0.35, 0.9, fr);
    float headY = mix(-0.02, -0.62, fr);
    float w = 0.42 * scale;
    float cellX = floor(p.x / w);
    float d = p.y - (headY - 0.3 * scale);
    float hp = 9.0;
    vec3 hpC = vec3(0.0);
    vec3 halo = vec3(0.0);
    for (int k = -1; k <= 1; k++) {
      float c = cellX + float(k);
      float s = hash(vec2(c, float(row) + 21.0));
      float ch = floor(fract(s * 3.3 + floor(phase * 0.05 + s) * 0.618) * 3.0);
      vec3 cc = ch < 0.5 ? vec3(1.0, 0.1, 0.12) : (ch < 1.5 ? vec3(0.1, 1.0, 0.25) : vec3(0.15, 0.35, 1.0));
      float groove = ch < 0.5 ? swing : (ch < 1.5 ? -swing : 0.6 * sin(phase * 0.6));
      float bob = ch > 1.5 ? kick : 0.4 * kick;
      vec2 head = vec2((c + 0.5 + 0.3 * (s - 0.5)) * w + 0.03 * groove * scale, headY + (0.05 * bob + 0.03 * (s - 0.5)) * scale);
      vec2 l = turn(0.15 * groove) * (p - head) / scale;
      float raised = step(0.7, fract(s * 7.7)) * (0.7 + 0.3 * sin(phase * 0.5 + s * 5.0));
      d = min(d, person(l, vec2(raised, 0.0), groove) * scale);
      float band = max(abs(length(l) - 0.105) - 0.013, -l.y);
      float cup = blob(vec2(abs(l.x), l.y), vec2(0.098, -0.01), vec2(0.034, 0.05));
      float here = min(band, cup) * scale;
      if (here < hp) { hp = here; hpC = cc; }
      halo += cc * 0.025 * scale / (max(cup, 0.0) * scale + 0.025 * scale) * 0.12;
    }
    vec3 body = vec3(0.003) + col * (0.3 - 0.27 * fr);
    col = mix(col, body, smoothstep(px, -px, d));
    col = mix(col, hpC * (0.6 + 0.2 * energy + 0.25 * beat), smoothstep(px, -px, hp));
    col += halo * (0.6 + 0.3 * energy + 0.2 * beat);
  }
  return col;
}"#,
    },
    Effect {
        // Phones and lighters held up to a far-off stage, swaying.
        id: "lights-up",
        name: "Lights up",
        batch: Batch::Club,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = lamp(phase * 0.25, 0.0);
  vec3 b = lamp(phase * 0.25, 0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.6 + 0.3 * energy + 0.2 * beat;
  vec3 col = a * (0.02 + 0.3 * exp(-length((p - vec2(0.0, 0.15)) * vec2(0.5, 2.5))) * light);
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    col += mix(a, b, mod(fi, 2.0)) * cone(p, vec2((fi - 1.5) * 0.45, 0.15), 3.14159 + 0.4 * sin(phase * 0.15 + fi * 1.4), 0.05) * 0.45 * light;
  }
  float top = 0.08 + 0.012 * sin(p.x * 37.0 + 2.0 * sin(p.x * 11.0));
  if (p.y < top) { col = vec3(0.006) + a * 0.03 * exp((p.y - top) * 4.0); }
  for (int row = 0; row < 6; row++) {
    float fr = float(row) / 5.0;
    float w = mix(0.1, 0.85, fr * fr);
    float y = mix(0.1, -0.55, fr);
    float off = fr * 3.7;
    float cell = floor(p.x / w + off);
    float s = hash(vec2(cell, float(row) + 61.0));
    float tilt = 0.2 * sin(phase * 0.35 + s * 6.0) + 0.1 * swing;
    vec2 at = vec2((cell + 0.5 + 0.3 * (s - 0.5) - off) * w + 0.12 * w * sin(phase * 0.3 + s * 4.0), y + 0.02 * w * kick);
    vec2 l = turn(tilt) * (p - at) / w;
    bool lighter = s < 0.3;
    if (s > 0.15) {
      float arm = limb(l, vec2(0.0, -0.1), vec2(0.05, -2.0), 0.06, 0.1);
      if (fr > 0.3) { col = mix(col, vec3(0.006), smoothstep(px, -px, arm * w)); }
      if (lighter) {
        float body = rect(l, vec2(0.0, -0.05), vec2(0.035, 0.07), 0.01);
        float flame = blob(l, vec2(0.0, 0.08 + 0.01 * sin(phase * 2.0 + s * 9.0)), vec2(0.025, 0.06));
        col = mix(col, vec3(0.02), smoothstep(px, -px, body * w));
        col = mix(col, vec3(1.0, 0.75, 0.3), smoothstep(px, -px, flame * w));
        col += vec3(1.0, 0.55, 0.15) * 0.04 / (max(flame, 0.0) + 0.04) * 0.25 * (0.4 + 0.6 * fr);
      } else {
        float phone = rect(l, vec2(0.0), vec2(0.09, 0.16), 0.02);
        float glass = rect(l, vec2(0.0), vec2(0.08, 0.145), 0.015);
        vec3 screen = mix(a * 0.6 + 0.2, vec3(0.85, 0.9, 1.0), step(0.6, s)) * (0.55 + 0.2 * light);
        col = mix(col, vec3(0.02), smoothstep(px, -px, phone * w));
        col = mix(col, screen, smoothstep(px, -px, glass * w));
        col += screen * 0.05 / (max(phone, 0.0) + 0.05) * 0.15 * (0.4 + 0.6 * fr);
      }
    }
  }
  return col;
}"#,
    },
];
