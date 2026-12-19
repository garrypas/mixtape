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
//!
//! The effects come in batches, one file each: `rave` (abstract patterns) and `club` (scenes
//! from clubs and bars). An export uses one batch.

mod club;
mod nature;
mod rave;
mod rock;

use std::sync::LazyLock;

#[derive(Clone, Copy, Debug)]
pub struct Effect {
    /// Stable name, for tests and the stills example.
    pub id: &'static str,
    pub name: &'static str,
    pub batch: Batch,
    pub shader: &'static str,
}

/// The groups of effects offered on export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Batch {
    /// Abstract patterns, like Windows Media Player's visualisations.
    Rave,
    /// Scenes from clubs and bars: dancers, the bar, the dancefloor, lights.
    Club,
    /// Fields, oceans, space, deserts and the like, made trippy.
    Nature,
    /// A rock concert: the band, the gear, the crowd, the lights and the pyro.
    Rock,
}

impl Batch {
    pub const ALL: [Batch; 4] = [Batch::Rave, Batch::Club, Batch::Nature, Batch::Rock];

    pub fn label(self) -> &'static str {
        match self {
            Batch::Rave => "Rave Effects",
            Batch::Club => "Club Effects",
            Batch::Nature => "Nature Effects",
            Batch::Rock => "Rock Concert Effects",
        }
    }

    /// Stable name, for the app settings.
    pub fn id(self) -> &'static str {
        match self {
            Batch::Rave => "rave",
            Batch::Club => "club",
            Batch::Nature => "nature",
            Batch::Rock => "rock",
        }
    }

    pub fn from_id(id: &str) -> Option<Batch> {
        Batch::ALL.into_iter().find(|b| b.id() == id)
    }

    /// The batch's effects (indices into [`EFFECTS`]).
    pub fn effects(self) -> Vec<usize> {
        (0..EFFECTS.len())
            .filter(|&i| EFFECTS[i].batch == self)
            .collect()
    }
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

/// Shared by the scene batches (Club, Nature, Rock; added after [`PRELUDE`]): shapes as signed
/// distances (negative inside), colours, noise, spotlights and a crowd member.
pub const SCENES: &str = r#"
vec2 dir(float t) { return vec2(sin(t), cos(t)); }
float smin(float a, float b, float k) {
  float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
  return mix(b, a, h) - k * h * (1.0 - h);
}
float limb(vec2 p, vec2 a, vec2 b, float ra, float rb) {
  vec2 pa = p - a;
  vec2 ba = b - a;
  float h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
  return length(pa - ba * h) - mix(ra, rb, h);
}
float blob(vec2 p, vec2 c, vec2 r) { return (length((p - c) / r) - 1.0) * min(r.x, r.y); }
float rect(vec2 p, vec2 c, vec2 extent, float corner) {
  vec2 d = abs(p - c) - extent + corner;
  return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - corner;
}
// A saturated colour of hue h.
vec3 neon(float h) {
  vec3 c = hue(h, vec3(0.0, 0.33, 0.67));
  c *= c;
  return c / max(max(c.r, c.g), max(c.b, 0.15));
}
// A saturated lamp colour. x's whole part picks it; it changes over the last fifth of each
// step. Keep x at most 0.3 * phase, so it changes about once a second at the most. Lamps with
// the same x and different shifts (0.3-0.6 apart) light a scene in two colours.
vec3 lamp(float x, float shift) {
  float n = floor(x);
  return mix(neon(hash(vec2(n, 1.7)) + shift), neon(hash(vec2(n + 1.0, 1.7)) + shift), smoothstep(0.8, 1.0, fract(x)));
}
// Smooth value noise, 0-1 (smoke, water).
float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + 1.0), f.x), f.y);
}
// A spotlight at `from` shining at `angle` (0 straight down, positive to the right), through haze.
float cone(vec2 p, vec2 from, float angle, float spread) {
  vec2 q = p - from;
  float a = mod(atan(q.x, -q.y) - angle + 3.14159265, TAU) - 3.14159265;
  return exp(-a * a / (spread * spread)) / (1.0 + 0.8 * length(q));
}
// Someone in a crowd, head at the origin (0.2 across), body below. arms: how far each is
// raised, 0-1 (0 hides it).
float person(vec2 p, vec2 arms, float sway) {
  float d = blob(p, vec2(0.0), vec2(0.085, 0.1));
  d = smin(d, rect(p, vec2(0.0, -0.5), vec2(0.19, 0.34), 0.12), 0.07);
  for (int i = 0; i < 2; i++) {
    float side = i == 0 ? -1.0 : 1.0;
    float raised = i == 0 ? arms.x : arms.y;
    if (raised > 0.05) {
      vec2 sh = vec2(0.14 * side, -0.22);
      float t = side * mix(2.8, 0.3, raised) + 0.25 * sway;
      vec2 e = sh + 0.25 * dir(t);
      vec2 h = e + 0.23 * dir(t - side * 0.3 - 0.2 * sway);
      d = smin(d, limb(p, sh, e, 0.05, 0.04), 0.03);
      d = min(d, limb(p, e, h, 0.04, 0.03));
      d = min(d, blob(p, h, vec2(0.035, 0.045)));
    }
  }
  return d;
}
"#;

/// The full fragment shader for an effect.
pub fn source(effect: &Effect) -> String {
    let extra = match effect.batch {
        Batch::Rave => String::new(),
        Batch::Club => format!("{SCENES}{}", club::PRELUDE),
        Batch::Nature => format!("{SCENES}{}", nature::PRELUDE),
        Batch::Rock => format!("{SCENES}{}", rock::PRELUDE),
    };
    format!("{PRELUDE}{extra}{}{MAIN}", effect.shader)
}

/// Every effect: the Rave batch, then Club, Nature and Rock. An effect's index here is how songs,
/// looks and the renderer refer to it.
pub static EFFECTS: LazyLock<Vec<Effect>> =
    LazyLock::new(|| [rave::EFFECTS, club::EFFECTS, nature::EFFECTS, rock::EFFECTS].concat());

#[cfg(test)]
mod tests {
    use super::*;

    /// Every effect compiles and validates (without a graphics card, so this runs in CI).
    #[test]
    fn every_effect_compiles() {
        let mut ids = std::collections::HashSet::new();
        for e in EFFECTS.iter() {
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
