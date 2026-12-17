//! How the picture moves: this is where the energy comes from, rather than flashing. Ported
//! from the Playlists app (`motion.ts`), with a gentle tempo factor so faster songs move faster.
//! Bold patterns passing a point more than about three times a second flicker, so check any
//! faster movement by eye.

use crate::levels::Levels;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// A clock that barely ticks in quiet passages and races in lively ones, leaping on beats.
    pub phase: f32,
    /// A push towards the viewer on each beat, 0-1.
    pub kick: f32,
    /// A sway that goes the other way on each beat, about -1 to 1.
    pub swing: f32,
    /// How far out the last beat's shock wave has got (1 is the shorter edge), and how strong
    /// it still is, 0-1.
    pub ripple: f32,
    pub ripple_strength: f32,
}

pub struct MotionFollower {
    motion: Motion,
    last_beat: f32,
    swing_to: f32,
    side: f32,
}

impl Default for MotionFollower {
    fn default() -> Self {
        MotionFollower {
            // Starts partway in, where every effect has got going.
            motion: Motion {
                phase: 20.0,
                kick: 0.0,
                swing: 0.0,
                ripple: 0.0,
                ripple_strength: 0.0,
            },
            last_beat: 0.0,
            swing_to: 0.0,
            side: 1.0,
        }
    }
}

/// How much faster than at 120 BPM the picture drifts. Kept narrow: the flicker limits on
/// patterns assume the clock never runs much over 3 a second.
pub fn tempo_factor(bpm: Option<f64>) -> f32 {
    bpm.map_or(1.0, |b| (b as f32 / 120.0).clamp(0.85, 1.12))
}

impl MotionFollower {
    pub fn update(&mut self, levels: &Levels, seconds: f32, tempo: f32) -> Motion {
        let m = &mut self.motion;
        let beat = levels.beat;
        if beat > self.last_beat {
            self.side = -self.side;
            self.swing_to = self.side * beat;
            m.ripple = 0.0;
            m.ripple_strength = beat;
        }
        self.last_beat = beat;
        m.phase += seconds * (0.12 + 1.7 * tempo * levels.energy.powf(1.5) + 2.6 * beat);
        m.kick += (beat - m.kick) * (1.0 - (-seconds / 0.03).exp());
        // Without a beat to swing to, it comes back to rest.
        self.swing_to *= (-seconds / 1.5).exp();
        m.swing += (self.swing_to - m.swing) * (1.0 - (-seconds / 0.16).exp());
        m.ripple += seconds * 2.6;
        m.ripple_strength *= (-seconds / 0.3).exp();
        *m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(energy: f32, beat_every: Option<usize>) -> Motion {
        let mut f = MotionFollower::default();
        let mut m = None;
        for i in 0..120 {
            let beat = beat_every.map_or(0.0, |n| if i % n == 0 { 1.0 } else { 0.0 });
            let levels = Levels {
                energy,
                beat,
                ..Default::default()
            };
            m = Some(f.update(&levels, 1.0 / 30.0, 1.0));
        }
        m.unwrap()
    }

    #[test]
    fn lively_moves_faster_than_calm() {
        let calm = run(0.0, None);
        let lively = run(1.0, Some(15));
        assert!(lively.phase - 20.0 > 5.0 * (calm.phase - 20.0));
        // The clock stays near the speed the flicker limits assume (about 3 a second at most).
        assert!((lively.phase - 20.0) / 4.0 < 3.2);
    }

    #[test]
    fn tempo_factor_is_gentle() {
        assert_eq!(tempo_factor(None), 1.0);
        assert_eq!(tempo_factor(Some(240.0)), 1.12);
        assert_eq!(tempo_factor(Some(60.0)), 0.85);
    }
}
