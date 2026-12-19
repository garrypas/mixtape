//! The Rock Concert Effects: the band, the gear, the crowd, the lights and the pyro of a rock
//! show, in warm stage colours that pulse with the music. Their shaders also get
//! [`super::SCENES`] and [`PRELUDE`]. See the `visual-effects` skill.

use super::{Batch, Effect};

/// The rock scenes' own helpers (added after [`super::SCENES`]).
pub const PRELUDE: &str = r#"
// Drifting stage smoke, 0-1.
float smoke(vec2 p) {
  return 0.6 * noise(p * 2.0 + vec2(phase * 0.05, phase * 0.02)) + 0.4 * noise(p * 5.0 - vec2(phase * 0.03, -phase * 0.04));
}
// Stage light colours: the lamps pulled towards the amber of a rock show.
vec3 stage(float shift) { return mix(lamp(phase * 0.2, shift), vec3(1.0, 0.55, 0.2), 0.3); }
// A player standing with legs apart, feet at the origin, about 1 tall, long hair. lean (-1 to
// 1) tips the body, bob (0-1) bends the knees, headbang (0-1) throws the head and hair forward.
// Arms are drawn separately (`arm`), from the shoulders at chestOf() +- (0.1, 0.03).
vec2 chestOf(float lean, float bob, float headbang) {
  return vec2(0.03 * lean, 0.46 - 0.05 * bob) + vec2(0.05 * lean + 0.03 * headbang, 0.25);
}
vec2 headOf(float lean, float bob, float headbang) {
  vec2 neck = chestOf(lean, bob, headbang) + vec2(0.01 * lean + 0.03 * headbang, 0.08 - 0.02 * headbang);
  return neck + vec2(0.015 * lean + 0.05 * headbang, 0.065 - 0.03 * headbang);
}
float rocker(vec2 p, float lean, float bob, float headbang) {
  vec2 hip = vec2(0.03 * lean, 0.46 - 0.05 * bob);
  vec2 chest = chestOf(lean, bob, headbang);
  vec2 head = headOf(lean, bob, headbang);
  vec2 footL = vec2(-0.19, 0.0);
  vec2 footR = vec2(0.17, 0.0);
  vec2 kneeL = mix(hip + vec2(-0.06, 0.0), footL, 0.5) + vec2(-0.03 * bob, 0.0);
  vec2 kneeR = mix(hip + vec2(0.06, 0.0), footR, 0.5) + vec2(0.03 * bob, 0.0);
  float d = limb(p, hip + vec2(-0.05, 0.0), kneeL, 0.05, 0.036);
  d = min(d, limb(p, kneeL, footL + vec2(0.0, 0.03), 0.036, 0.03));
  d = min(d, limb(p, hip + vec2(0.05, 0.0), kneeR, 0.05, 0.036));
  d = min(d, limb(p, kneeR, footR + vec2(0.0, 0.03), 0.036, 0.03));
  d = min(d, limb(p, footL + vec2(0.0, 0.03), footL + vec2(-0.06, 0.012), 0.03, 0.022));
  d = min(d, limb(p, footR + vec2(0.0, 0.03), footR + vec2(0.06, 0.012), 0.03, 0.022));
  d = smin(d, limb(p, hip, chest, 0.075, 0.085), 0.03);
  d = smin(d, limb(p, chest + vec2(-0.1, 0.03), chest + vec2(0.1, 0.03), 0.04, 0.04), 0.03);
  d = smin(d, limb(p, chest, head - vec2(0.0, 0.05), 0.028, 0.024), 0.02);
  d = smin(d, blob(p, head, vec2(0.05, 0.06)), 0.015);
  vec2 fall = vec2(0.02 + 0.09 * headbang, -0.16 + 0.04 * headbang);
  d = smin(d, limb(p, head + vec2(-0.01, 0.02), head + fall + vec2(-0.05 + 0.02 * lean, 0.0), 0.055, 0.02), 0.02);
  return smin(d, limb(p, head + vec2(0.01, 0.02), head + fall + vec2(0.04 + 0.02 * lean, 0.0), 0.05, 0.018), 0.02);
}
// An arm from the shoulder to the hand, the elbow pushed out to one side by `bend`.
float arm(vec2 p, vec2 from, vec2 to, float bend) {
  vec2 along = to - from;
  vec2 elbow = mix(from, to, 0.5) + vec2(-along.y, along.x) / (length(along) + 0.0001) * bend;
  return min(min(limb(p, from, elbow, 0.03, 0.025), limb(p, elbow, to, 0.025, 0.02)), length(p - to) - 0.024);
}
// An electric guitar, body centred at `at`, the neck pointing along dir(t), about 0.58 long.
float guitar(vec2 p, vec2 at, float t) {
  vec2 u = dir(t);
  vec2 v = vec2(u.y, -u.x);
  vec2 q = vec2(dot(p - at, v), dot(p - at, u));
  float body = smin(blob(q, vec2(0.0, -0.03), vec2(0.12, 0.1)), blob(q, vec2(0.0, 0.07), vec2(0.09, 0.075)), 0.04);
  body = min(body, limb(q, vec2(0.05, 0.1), vec2(0.07, 0.16), 0.022, 0.012));
  body = min(body, limb(q, vec2(-0.05, 0.08), vec2(-0.06, 0.13), 0.02, 0.012));
  float neck = rect(q, vec2(0.0, 0.3), vec2(0.018, 0.2), 0.006);
  return min(body, min(neck, rect(q, vec2(0.005, 0.53), vec2(0.03, 0.045), 0.01)));
}
"#;

pub const EFFECTS: &[Effect] = &[
    Effect {
        // A guitarist in the spotlight, headbanging, the fret hand running up the neck.
        id: "guitar-solo",
        name: "Guitar solo",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p);
  vec2 c = p - vec2(0.0, 0.1);
  vec3 col = a * (0.03 + 0.45 * exp(-dot(c, c) * 1.4) * light) * (0.6 + 0.6 * haze);
  col += vec3(1.0, 0.95, 0.85) * cone(p, vec2(0.0, 1.3), 0.0, 0.16) * 0.7 * (0.5 + 0.8 * haze) * light;
  col += b * cone(p, vec2(-1.6, 1.1), 0.9 + 0.2 * sin(phase * 0.2), 0.1) * 0.6 * haze * light;
  col += b * cone(p, vec2(1.6, 1.1), -0.9 - 0.2 * sin(phase * 0.23), 0.1) * 0.6 * haze * light;
  float floorY = -0.85;
  if (p.y < floorY) { col = col * 0.3 + a * 0.15 * exp(-p.x * p.x * 2.0) * exp((p.y - floorY) * 6.0); }
  float scale = 1.6;
  vec2 l = (p - vec2(0.0, floorY)) / scale;
  float lean = swing;
  float bob = kick;
  float bang = 0.5 * kick + 0.3 * smoothstep(0.5, 0.9, energy);
  float d = rocker(l, lean, bob, bang) * scale;
  vec2 chest = chestOf(lean, bob, bang);
  vec2 body = vec2(0.03 * lean, 0.46 - 0.05 * bob) + vec2(0.03, 0.06);
  float t = -1.1 + 0.35 * (0.5 + 0.5 * sin(phase * 0.3));
  float g = guitar(l, body, t) * scale;
  vec2 fret = body + dir(t) * (0.32 + 0.07 * sin(phase * 0.6));
  vec2 strum = body + vec2(0.03, 0.01 + 0.02 * kick);
  float arms = min(arm(l, chest + vec2(-0.1, 0.03), fret, -0.06), arm(l, chest + vec2(0.1, 0.03), strum, 0.07)) * scale;
  vec3 rimA = a * 0.5 * light;
  col = mix(col, vec3(0.004) + rimA * smoothstep(-0.02, 0.0, d), smoothstep(px, -px, d));
  col = mix(col, vec3(0.006) + b * 0.6 * light * smoothstep(-0.012, 0.0, g), smoothstep(px, -px, g));
  col = mix(col, vec3(0.004) + rimA * smoothstep(-0.015, 0.0, arms), smoothstep(px, -px, arms));
  float wedge = min(rect(p, vec2(-0.9, -0.92), vec2(0.18, 0.07), 0.02), rect(p, vec2(0.9, -0.92), vec2(0.18, 0.07), 0.02));
  return mix(col, vec3(0.01) + a * 0.2 * smoothstep(-0.01, 0.0, wedge), smoothstep(px, -px, wedge));
}"#,
    },
    Effect {
        // The drummer behind the kit: sticks coming down on the beat, cymbals swaying.
        id: "drum-kit",
        name: "Drum kit",
        batch: Batch::Rock,
        shader: r#"
vec3 drum(vec2 q, vec3 col, vec2 c, vec2 r, vec3 shell, float px) {
  float d = blob(q, c, r);
  float head = blob(q, c + vec2(0.0, r.y * 0.35), vec2(r.x * 0.97, r.y * 0.6));
  vec3 inside = mix(shell, vec3(0.85, 0.82, 0.75), smoothstep(px, -px, head) * step(c.y, q.y));
  inside += vec3(0.5) * smoothstep(-0.012, 0.0, d);
  return mix(col, inside, smoothstep(px, -px, d));
}
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  vec2 q = p * (1.0 - 0.02 * kick);
  float haze = smoke(q);
  vec3 col = mix(a * 0.05, b * 0.25, smoothstep(-0.5, 1.0, q.y)) * (0.6 + 0.6 * haze);
  col += a * cone(q, vec2(0.0, 1.3), 0.0, 0.3) * 0.6 * haze * light;
  // The drummer: body, then arms and sticks, one hand on the beat, the other on the off-beat.
  vec2 headAt = vec2(0.0, 0.18 - 0.03 * kick);
  float d = person((q - headAt) / 0.9, vec2(0.0), 0.3 * swing) * 0.9;
  float sticks = 9.0;
  for (int i = 0; i < 2; i++) {
    float side = i == 0 ? -1.0 : 1.0;
    float hit = i == 0 ? kick : clamp(abs(swing) - 0.5 * kick, 0.0, 1.0);
    vec2 sh = headAt + vec2(0.13 * side, -0.2) * 0.9;
    vec2 hand = sh + vec2(0.2 * side, -0.08 + 0.16 * (1.0 - hit));
    d = min(d, arm(q, sh, hand, 0.05 * side));
    sticks = min(sticks, limb(q, hand, hand + 0.3 * dir(side * mix(0.5, 2.1, hit)), 0.009, 0.006));
  }
  col = mix(col, vec3(0.004) + a * 0.45 * light * smoothstep(-0.02, 0.0, d), smoothstep(px, -px, d));
  col = mix(col, vec3(0.7, 0.55, 0.35) * light, smoothstep(px, -px, sticks));
  // Cymbals on their stands, swaying when hit.
  for (int i = 0; i < 2; i++) {
    float side = i == 0 ? -1.0 : 1.0;
    vec2 c = vec2(0.78 * side, 0.32);
    col = mix(col, vec3(0.35), smoothstep(px, -px, limb(q, c, vec2(c.x, -1.0), 0.006, 0.008)));
    vec2 cl = turn(side * (0.25 + 0.15 * kick * sin(phase * 3.0 + side))) * (q - c);
    float cym = blob(cl, vec2(0.0), vec2(0.27, 0.03));
    vec3 brass = vec3(0.95, 0.72, 0.3) * (0.35 + 0.65 * pow(abs(sin(cl.x * 9.0 + phase * 0.3)), 6.0)) * light;
    col = mix(col, brass, smoothstep(px, -px, cym));
  }
  vec2 hat = vec2(-0.5, 0.02);
  col = mix(col, vec3(0.35), smoothstep(px, -px, limb(q, hat, vec2(hat.x, -1.0), 0.006, 0.008)));
  col = mix(col, vec3(0.9, 0.7, 0.3) * 0.6 * light, smoothstep(px, -px, blob(q, hat, vec2(0.16, 0.022))));
  // The drums: toms, snare, floor tom, and the bass drum in front.
  vec3 shell = b * 0.45 + 0.05;
  col = drum(q, col, vec2(-0.21, -0.04), vec2(0.15, 0.12), shell, px);
  col = drum(q, col, vec2(0.21, -0.04), vec2(0.15, 0.12), shell, px);
  col = drum(q, col, vec2(-0.55, -0.3), vec2(0.17, 0.08), vec3(0.6), px);
  col = drum(q, col, vec2(0.62, -0.42), vec2(0.21, 0.17), shell, px);
  vec2 k = q - vec2(0.0, -0.6);
  float r = length(k);
  float wavefront = (r / 0.38 - ripple * 1.5) * 6.0;
  vec3 skin = mix(vec3(0.85, 0.82, 0.75), a, smoothstep(0.26, 0.24, r) * smoothstep(0.18, 0.2, r)) * (0.5 + 0.3 * light);
  skin += a * 0.4 * exp(-wavefront * wavefront) * rippleStrength;
  skin = mix(skin, vec3(0.7), smoothstep(0.35, 0.37, r));
  return mix(col, skin, smoothstep(0.38 + px, 0.38 - px, r));
}"#,
    },
    Effect {
        // A wall of amp stacks: grille cloth, control panels, pilot lights glowing.
        id: "amp-wall",
        name: "Amp wall",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  vec2 q = p * (1.0 - 0.012 * kick);
  vec3 col = mix(a, b, 0.5 + 0.4 * q.x) * 0.1;
  col += a * cone(q, vec2(0.0, 1.4), 0.0, 0.5) * 0.25 * light;
  float w = 0.86;
  float cx = floor(q.x / w + 0.5) * w;
  vec2 l = q - vec2(cx, 0.0);
  if (abs(cx) < 1.4) {
    for (int i = 0; i < 2; i++) {
      vec2 c = vec2(0.0, i == 0 ? -0.66 : -0.04);
      float box = rect(l, c, vec2(0.4, 0.3), 0.02);
      col = mix(col, vec3(0.025) + vec3(0.25) * smoothstep(-0.01, 0.0, box), smoothstep(px, -px, box));
      float grille = rect(l, c, vec2(0.35, 0.25), 0.01);
      vec2 g = l - c;
      float weave = 0.5 + 0.5 * sin((g.x + g.y) * 260.0) * sin((g.x - g.y) * 260.0);
      vec2 cone4 = abs(g) - vec2(0.17, 0.12);
      float behind = smoothstep(0.12, 0.0, length(cone4)) * (0.5 + 0.6 * bass + 0.3 * kick);
      vec3 cloth = vec3(0.16, 0.14, 0.12) * (0.65 + 0.35 * weave) * (1.0 + 0.6 * behind) + a * 0.12 * light;
      col = mix(col, cloth, smoothstep(px, -px, grille));
    }
    vec2 hc = vec2(0.0, 0.43);
    float headBox = rect(l, hc, vec2(0.4, 0.13), 0.02);
    col = mix(col, vec3(0.025) + vec3(0.25) * smoothstep(-0.01, 0.0, headBox), smoothstep(px, -px, headBox));
    float panel = rect(l, hc + vec2(0.0, -0.04), vec2(0.36, 0.045), 0.005);
    col = mix(col, vec3(0.6, 0.5, 0.3) * (0.5 + 0.3 * light), smoothstep(px, -px, panel));
    float kx = (floor((l.x + 0.3) / 0.075 + 0.5)) * 0.075 - 0.3;
    float knob = length(l - vec2(kx, hc.y - 0.04)) - 0.018;
    col = mix(col, vec3(0.02), smoothstep(px, -px, knob) * step(abs(kx), 0.23));
    float jewel = length(l - vec2(0.31, hc.y - 0.04)) - 0.016;
    col = mix(col, vec3(1.0, 0.1, 0.05) * (0.7 + 0.3 * beat), smoothstep(px, -px, jewel));
    col += vec3(1.0, 0.15, 0.05) * 0.04 / (max(jewel, 0.0) + 0.04) * 0.15;
  }
  if (q.y < -0.97) { col = vec3(0.015) + a * 0.05; }
  return col;
}"#,
    },
    Effect {
        // A singer at a tilted mic stand, fist pumping, backlit through the smoke.
        id: "singer",
        name: "Singer",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p);
  vec2 r = p - vec2(0.0, 0.3);
  float beams = pow(0.5 + 0.5 * sin(atan(r.y, r.x) * 14.0 + phase * 0.1), 4.0);
  vec3 col = a * (0.04 + (0.35 * exp(-length(r) * 2.0) + 0.35 * beams * exp(-length(r) * 0.8) * haze) * light);
  col += vec3(1.0, 0.95, 0.85) * 0.5 * exp(-length(r) * 9.0) * light;
  col += b * cone(p, vec2(1.6, 1.1), -0.95, 0.1) * 0.5 * haze * light;
  float floorY = -0.9;
  if (p.y < floorY) { col = col * 0.3 + a * 0.1 * exp((p.y - floorY) * 6.0); }
  float scale = 1.55;
  vec2 l = (p - vec2(-0.1, floorY)) / scale;
  float lean = 0.3 * swing;
  float bob = 0.5 * kick;
  float bang = 0.25 * kick;
  float d = rocker(l, lean, bob, bang);
  vec2 chest = chestOf(lean, bob, bang);
  vec2 head = headOf(lean, bob, bang);
  vec2 mic = head + vec2(0.09, -0.02);
  vec2 base = vec2(0.36, 0.0);
  float stand = limb(l, base + vec2(0.0, 0.04), mic + vec2(0.04, -0.03), 0.01, 0.008);
  stand = min(stand, limb(l, base + vec2(0.0, 0.04), base + vec2(-0.1, 0.0), 0.008, 0.008));
  stand = min(stand, limb(l, base + vec2(0.0, 0.04), base + vec2(0.1, 0.0), 0.008, 0.008));
  stand = min(stand, limb(l, mic + vec2(0.04, -0.03), mic, 0.02, 0.016));
  vec2 grip = mix(base + vec2(0.0, 0.04), mic, 0.72);
  d = min(d, arm(l, chest + vec2(0.1, 0.03), grip, -0.06));
  d = min(d, arm(l, chest + vec2(-0.1, 0.03), chest + vec2(-0.2, 0.34 - 0.12 * kick), 0.05));
  d = min(d, stand) * scale;
  return mix(col, vec3(0.004) + a * 0.5 * light * smoothstep(-0.02, 0.0, d), smoothstep(px, -px, d));
}"#,
    },
    Effect {
        // A guitar neck, close up: the strings shaking with the sound itself.
        id: "strings",
        name: "Strings",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  vec2 bq = p * 2.0 + vec2(phase * 0.04, 0.0);
  vec2 bc = floor(bq);
  float bs = hash(bc + 0.9);
  vec2 bo = bc + 0.5 + 0.2 * vec2(sin(bs * 20.0 + phase * 0.1), cos(bs * 13.0 + phase * 0.08));
  float br = 0.14 + 0.14 * bs;
  vec3 col = a * 0.05 + mix(a, b, fract(bs * 5.0)) * 0.2 * smoothstep(br, br - 0.05, length(bq - bo)) * step(0.45, bs) * light;
  vec2 q = turn(-0.25 + 0.04 * sin(phase * 0.05)) * p;
  float halfW = 0.36;
  if (abs(q.y) < halfW + 0.025) {
    vec3 wood = vec3(0.07, 0.035, 0.02) * (0.75 + 0.25 * noise(vec2(q.x * 3.0, q.y * 40.0)));
    float fx = q.x + 2.2;
    float index = -12.0 * log2(max(1.0 - fx / 5.4, 0.01));
    float n = floor(index + 0.5);
    float xf = 5.4 * (1.0 - pow(2.0, -n / 12.0));
    float space = ceil(index);
    float xm = 5.4 * (1.0 - pow(2.0, -(space - 0.5) / 12.0));
    float m = mod(space, 12.0);
    float dots = (m == 3.0 || m == 5.0 || m == 7.0 || m == 9.0) ? smoothstep(0.035, 0.03, length(vec2(fx - xm, q.y))) : 0.0;
    dots += m == 0.0 && space > 0.0 ? smoothstep(0.035, 0.03, length(vec2(fx - xm, abs(q.y) - 0.13))) : 0.0;
    wood = mix(wood, vec3(0.85, 0.82, 0.75) * 0.7, dots);
    wood = mix(wood, vec3(0.75) * (0.5 + 0.3 * light), smoothstep(0.011, 0.006, abs(fx - xf)));
    wood = mix(wood, vec3(0.8, 0.75, 0.6) * 0.6, smoothstep(halfW - 0.002, halfW + 0.002, abs(q.y)));
    col = wood;
  }
  float amp = 0.02 * (0.3 + mid + 0.5 * beat);
  for (int s = 0; s < 6; s++) {
    float fs = float(s);
    float y = (fs - 2.5) * 0.12 + amp * (1.0 - fs * 0.1) * wave(clamp(0.5 + q.x * 0.22 + fs * 0.01, 0.0, 1.0));
    float dist = abs(q.y - y);
    float thick = 0.004 + 0.0015 * (5.0 - fs);
    vec3 metal = mix(vec3(0.8, 0.65, 0.4), vec3(0.8), step(2.5, fs));
    col = mix(col, metal * (0.5 + 0.4 * light), smoothstep(thick + px, thick - px, dist));
    col += mix(a, b, fs / 5.0) * 0.004 / (dist + 0.004) * (0.2 + 0.5 * mid + 0.3 * beat) * 0.5;
  }
  return col;
}"#,
    },
    Effect {
        // A crowd throwing the horns at the stage.
        id: "horns-up",
        name: "Horns up",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p);
  vec3 col = a * (0.03 + 0.4 * exp(-length((p - vec2(0.0, 0.3)) * vec2(0.5, 1.4))) * light) * (0.6 + 0.6 * haze);
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    col += mix(a, b, mod(fi, 2.0)) * cone(p, vec2((fi - 1.5) * 0.7, 1.1), (fi - 1.5) * 0.25 + 0.3 * sin(phase * 0.17 + fi * 1.3), 0.07) * 0.6 * haze * light;
  }
  for (int row = 0; row < 2; row++) {
    float fr = float(row);
    float scale = mix(0.6, 1.0, fr);
    float headY = mix(-0.4, -0.68, fr);
    float w = 0.38 * scale;
    float cellX = floor(p.x / w);
    float d = p.y - (headY - 0.3 * scale);
    for (int k = -1; k <= 1; k++) {
      float c = cellX + float(k);
      float s = hash(vec2(c, fr + 71.0));
      vec2 head = vec2((c + 0.5 + 0.3 * (s - 0.5)) * w, headY + (0.03 * (s - 0.5) + 0.03 * kick * step(0.3, s)) * scale);
      float sw = 0.5 * swing * (fract(s * 9.1) < 0.5 ? 1.0 : -1.0);
      float up = 0.8 + 0.2 * kick;
      vec2 arms = vec2(step(0.45, fract(s * 3.7)), step(0.35, fract(s * 5.3))) * up;
      vec2 l = (p - head) / scale;
      float shape = person(l, arms, sw);
      for (int j = 0; j < 2; j++) {
        float side = j == 0 ? -1.0 : 1.0;
        float raised = j == 0 ? arms.x : arms.y;
        if (raised > 0.05) {
          float t = side * mix(2.8, 0.3, raised) + 0.25 * sw;
          vec2 e = vec2(0.14 * side, -0.22) + 0.25 * dir(t);
          float ft = t - side * 0.3 - 0.2 * sw;
          vec2 h = e + 0.23 * dir(ft);
          vec2 up2 = dir(ft);
          vec2 across = vec2(up2.y, -up2.x);
          shape = min(shape, limb(l, h + across * 0.024, h + across * 0.035 + up2 * 0.15, 0.017, 0.013));
          shape = min(shape, limb(l, h - across * 0.024, h - across * 0.035 + up2 * 0.12, 0.016, 0.012));
        }
      }
      d = min(d, shape * scale);
    }
    vec3 body = col * (0.3 - 0.27 * fr) + a * smoothstep(-0.015, 0.0, d) * 0.4 * light * (1.0 - 0.4 * fr);
    col = mix(col, body, smoothstep(px, -px, d));
  }
  return col;
}"#,
    },
    Effect {
        // A stadium at night: the stage far off, the stands lit up, a sea of heads.
        id: "stadium",
        name: "Stadium",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  vec3 col = mix(vec3(0.01, 0.01, 0.03), b * 0.1, smoothstep(1.0, -0.2, p.y));
  for (int i = 0; i < 6; i++) {
    float fi = float(i);
    vec2 from = vec2((fi - 2.5) * 0.15, 0.3);
    col += mix(a, b, mod(fi, 2.0)) * cone(p, from, 3.14159 + (fi - 2.5) * 0.25 + 0.3 * sin(phase * 0.15 + fi), 0.04) * 0.5 * light;
  }
  // The stands, curving round, full of little lights.
  float top = 0.32 + 0.1 * p.x * p.x;
  if (p.y < top && p.y > -0.08) {
    vec2 g = vec2(p.x * 110.0, p.y * 70.0);
    float h = hash(floor(g));
    float twinkle = 0.5 + 0.5 * sin(phase * 0.8 + h * 40.0);
    col = vec3(0.03, 0.03, 0.05) + b * 0.04 + vec3(1.0, 0.95, 0.85) * step(0.94, h) * twinkle * 0.5 * smoothstep(0.35, 0.15, length(fract(g) - 0.5));
    col *= 0.7 + 0.3 * step(0.5, fract(p.y * 18.0));
  }
  // The stage, its screens and its lit floor.
  float frame = rect(p, vec2(0.0, 0.08), vec2(0.42, 0.18), 0.0);
  vec3 backdrop = mix(a, b, smoothstep(-0.05, 0.25, p.y + 0.05 * sin(p.x * 9.0 + phase * 0.3))) * (0.3 + 0.3 * light);
  col = mix(col, vec3(0.02), smoothstep(px, -px, frame));
  col = mix(col, backdrop, smoothstep(px, -px, rect(p, vec2(0.0, 0.1), vec2(0.38, 0.13), 0.0)));
  float band = 9.0;
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    band = min(band, rocker((p - vec2((fi - 1.0) * 0.2, -0.03)) / 0.13, swing, kick, 0.5 * kick) * 0.13);
  }
  col = mix(col, vec3(0.01), smoothstep(px, -px, band));
  col = mix(col, a * (0.5 + 0.3 * light), smoothstep(px, -px, rect(p, vec2(0.0, -0.06), vec2(0.38, 0.03), 0.0)));
  col = mix(col, vec3(0.06), smoothstep(px, -px, abs(p.y - 0.25) - 0.008) * step(abs(p.x), 0.45));
  for (int i = 0; i < 2; i++) {
    float side = i == 0 ? -1.0 : 1.0;
    float screen = rect(p, vec2(0.66 * side, 0.12), vec2(0.16, 0.09), 0.0);
    vec3 shown = mix(b, a, smoothstep(-0.09, 0.09, p.y - 0.12)) * (0.4 + 0.3 * light) * (0.85 + 0.15 * sin(p.y * 300.0));
    col = mix(col, shown, smoothstep(px, -px, screen));
  }
  // The crowd stretching back to the stage.
  if (p.y < -0.09) {
    float depth = -0.07 - p.y;
    float z = 0.25 / depth;
    vec2 g = vec2(p.x * z * 5.0, z * 2.2);
    vec2 c = floor(g);
    float s = hash(c + 0.5);
    vec2 at = c + 0.5 + 0.25 * vec2(s - 0.5, fract(s * 7.0) - 0.5) + vec2(0.0, 0.15 * kick * step(0.5, s));
    float headD = length((g - at) * vec2(1.0, 1.4)) - 0.32;
    vec3 ground = a * 0.35 * exp(-length(vec2(p.x, p.y + 0.1)) * 2.0) * light + b * 0.03;
    float far = smoothstep(8.0, 3.0, z);
    col = mix(ground, ground * 0.25, smoothstep(0.05, -0.05, headD) * far + (1.0 - far) * 0.5);
  }
  return col;
}"#,
    },
    Effect {
        // The band on stage, spark fountains and flame columns going up in front of them.
        id: "pyro",
        name: "Pyro",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p);
  vec3 col = mix(vec3(0.01), a * 0.12, smoothstep(-0.6, 1.0, p.y)) * (0.6 + 0.6 * haze);
  float deck = -0.45;
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    float x = (fi - 1.0) * 0.85;
    col += mix(a, b, mod(fi, 2.0)) * 0.25 * exp(-length(p - vec2(x, deck + 0.4)) * 2.5) * light;
    float scale = 0.8;
    float side = i == 0 ? 1.0 : -1.0;
    vec2 l = (p - vec2(x, deck)) / scale;
    l.x *= side;
    float lean = swing * side;
    float d = rocker(l, lean, kick, 0.5 * kick);
    vec2 chest = chestOf(lean, kick, 0.5 * kick);
    if (i != 1) {
      vec2 body = vec2(0.03 * lean, 0.46 - 0.05 * kick) + vec2(0.03, 0.06);
      float t = -1.3 + 0.2 * sin(phase * 0.3 + fi);
      d = min(d, guitar(l, body, t));
      d = min(d, arm(l, chest + vec2(-0.1, 0.03), body + dir(t) * 0.3, -0.06));
      d = min(d, arm(l, chest + vec2(0.1, 0.03), body + vec2(0.03, 0.01 + 0.02 * kick), 0.07));
    } else {
      d = min(d, arm(l, chest + vec2(-0.1, 0.03), chest + vec2(-0.22, 0.32 - 0.1 * kick), 0.05));
      d = min(d, arm(l, chest + vec2(0.1, 0.03), chest + vec2(0.22, 0.3 - 0.1 * kick), -0.05));
    }
    d *= scale;
    col = mix(col, vec3(0.004) + a * 0.4 * light * smoothstep(-0.015, 0.0, d), smoothstep(px, -px, d));
  }
  if (p.y < deck) { col = vec3(0.012) + a * 0.06 * exp((p.y - deck) * 8.0); }
  float fire = smoothstep(0.4, 0.8, energy);
  for (int i = 0; i < 4; i++) {
    float fi = float(i);
    vec2 l = p - vec2((fi - 1.5) * 1.05, deck);
    float tall = 0.08 + 0.55 * kick * fire;
    float t = l.y / tall;
    float wobble = noise(vec2(l.x * 12.0, l.y * 7.0 - phase * 3.0));
    float flame = smoothstep(0.0, 0.05, l.y) * smoothstep(1.0, 0.6, t + 0.3 * wobble) * smoothstep(0.07 * (1.0 - t) + 0.012, 0.0, abs(l.x) - 0.02 * (wobble - 0.5));
    col += mix(vec3(1.0, 0.85, 0.45), vec3(1.0, 0.3, 0.02), clamp(t, 0.0, 1.0)) * flame * fire;
    col += vec3(1.0, 0.45, 0.1) * 0.2 * fire * kick * exp(-length(l - vec2(0.0, 0.15)) * 4.0);
  }
  for (int f = 0; f < 4; f++) {
    float ff = float(f);
    vec2 base = vec2((ff - 1.5) * 1.05 + 0.52, deck);
    col += vec3(1.0, 0.8, 0.5) * 0.1 * exp(-length(p - base - vec2(0.0, 0.2)) * 4.0) * light;
    for (int k = 0; k < 20; k++) {
      float fk = float(k);
      float h = hash(vec2(fk, ff + 3.0));
      float t = fract(phase * 0.25 + h);
      vec2 v = vec2((h - 0.5) * 0.5, 0.9 + 0.5 * fract(h * 7.0));
      vec2 at = base + v * t - vec2(0.0, 1.4 * t * t);
      col += vec3(1.0, 0.85, 0.55) * smoothstep(0.012, 0.0, length(p - at)) * (1.0 - t) * 1.2;
    }
  }
  return col;
}"#,
    },
    Effect {
        // A truss of moving lights over the band, switching formations with the music.
        id: "light-rig",
        name: "Light rig",
        batch: Batch::Rock,
        shader: r#"
float aimFor(float pattern, float fi) {
  float k = mod(pattern, 3.0);
  if (k < 0.5) { return 0.5 * sin(phase * 0.2); }
  if (k < 1.5) { return (fi - 4.0) * 0.14; }
  return (fi < 4.0 ? 1.0 : -1.0) * (0.35 + 0.05 * abs(fi - 4.0));
}
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p * 0.8);
  vec3 col = vec3(0.008) + a * 0.03 * (0.5 + haze);
  float trussY = 0.82;
  float mode = floor(phase * 0.08);
  float change = smoothstep(0.7, 1.0, fract(phase * 0.08));
  for (int i = 0; i < 9; i++) {
    float fi = float(i);
    vec2 at = vec2((fi - 4.0) * 0.42, trussY - 0.07);
    float aim = mix(aimFor(mode, fi), aimFor(mode + 1.0, fi), change) + 0.08 * swing;
    col += mix(a, b, mod(fi, 2.0)) * cone(p, at, aim, 0.035) * (0.4 + 0.9 * haze) * light;
    col = mix(col, vec3(0.08), smoothstep(px, -px, blob(p, at, vec2(0.05, 0.04))));
    col += vec3(1.0, 0.95, 0.85) * smoothstep(0.02, 0.01, length(p - at - 0.03 * dir(3.14159 + aim))) * light;
  }
  float truss = abs(p.y - trussY) - 0.035;
  float brace = abs(abs(fract(p.x * 8.0) - 0.5) * 0.125 - (p.y - trussY + 0.035) * 0.9) - 0.004;
  col = mix(col, vec3(0.06), smoothstep(px, -px, max(truss, min(brace, abs(abs(p.y - trussY) - 0.032) - 0.004))));
  float deck = -0.95;
  float riser = rect(p, vec2(0.0, deck + 0.06), vec2(0.35, 0.06), 0.0);
  float d = riser;
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    float side = i == 2 ? -1.0 : 1.0;
    vec2 l = (p - vec2((fi - 1.0) * 0.9, i == 1 ? deck + 0.12 : deck)) / 0.5;
    l.x *= side;
    float lean = swing * side;
    d = min(d, rocker(l, lean, kick, 0.5 * kick) * 0.5);
    vec2 chest = chestOf(lean, kick, 0.5 * kick);
    d = min(d, arm(l, chest + vec2(-0.1, 0.03), chest + vec2(-0.2, 0.3 - 0.12 * kick), 0.05) * 0.5);
  }
  return mix(col, vec3(0.004) + a * 0.4 * light * smoothstep(-0.012, 0.0, d), smoothstep(px, -px, d));
}"#,
    },
    Effect {
        // Someone crowd surfing, carried across on raised hands, a spotlight following.
        id: "crowd-surfer",
        name: "Crowd surfer",
        batch: Batch::Rock,
        shader: r#"
vec3 effect(vec2 p) {
  vec3 a = stage(0.0);
  vec3 b = stage(0.45);
  float px = 2.5 / min(size.x, size.y);
  float light = 0.55 + 0.3 * energy + 0.2 * beat;
  float haze = smoke(p);
  vec3 col = a * (0.03 + 0.35 * exp(-length((p - vec2(0.0, 0.45)) * vec2(0.5, 1.4))) * light) * (0.6 + 0.6 * haze);
  vec2 at = vec2(mod(phase * 0.05, 4.4) - 2.2, -0.12 + 0.03 * kick + 0.02 * sin(phase * 0.7));
  vec2 from = vec2(0.3 * at.x, 1.3);
  vec2 toward = at - from;
  col += vec3(1.0, 0.95, 0.85) * cone(p, from, atan(toward.x, -toward.y), 0.08) * 0.8 * (0.5 + 0.8 * haze) * light;
  for (int row = 0; row < 3; row++) {
    float fr = float(row);
    float scale = mix(0.55, 1.0, fr / 2.0);
    float headY = mix(-0.3, -0.75, fr / 2.0);
    float w = 0.36 * scale;
    float cellX = floor(p.x / w);
    float d = p.y - (headY - 0.3 * scale);
    for (int k = -1; k <= 1; k++) {
      float c = cellX + float(k);
      float s = hash(vec2(c, fr + 81.0));
      vec2 head = vec2((c + 0.5 + 0.3 * (s - 0.5)) * w, headY + (0.03 * (s - 0.5) + 0.03 * kick * step(0.3, s)) * scale);
      float near = smoothstep(0.6, 0.2, abs(head.x - at.x));
      vec2 arms = max(vec2(step(0.6, fract(s * 3.7)), step(0.55, fract(s * 5.3))) * 0.8, vec2(near));
      d = min(d, person((p - head) / scale, arms, 0.4 * swing) * scale);
    }
    vec3 body = col * (0.3 - 0.13 * fr) + a * smoothstep(-0.015, 0.0, d) * 0.35 * light;
    col = mix(col, body, smoothstep(px, -px, d));
    if (row == 1) {
      vec2 l = turn(1.57 + 0.15 * sin(phase * 0.3)) * (p - at) / 0.7 + vec2(0.0, 0.46);
      float lean = 0.3 * swing;
      float s2 = rocker(l, lean, 0.0, 0.0);
      vec2 chest = chestOf(lean, 0.0, 0.0);
      s2 = min(s2, arm(l, chest + vec2(-0.1, 0.03), chest + vec2(-0.15, 0.32), 0.04));
      s2 = min(s2, arm(l, chest + vec2(0.1, 0.03), chest + vec2(0.17, 0.3 - 0.06 * kick), -0.04));
      s2 *= 0.7;
      col = mix(col, vec3(0.004) + vec3(1.0, 0.95, 0.85) * 0.6 * light * smoothstep(-0.015, 0.0, s2), smoothstep(px, -px, s2));
    }
  }
  return col;
}"#,
    },
];
