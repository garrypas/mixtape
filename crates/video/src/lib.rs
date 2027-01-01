//! Music video export: visual effects that move with the mix (like Windows Media Player's
//! visualisations), a different effect and look for each song, and a caption with the song's
//! title and artwork as it comes in. See the `visual-effects` skill.
//!
//! The caller feeds the rendered mix in, a frame's worth at a time, and gets RGBA frames back
//! to encode. Nothing here reads files or runs FFmpeg.

pub mod caption;
pub mod effects;
mod gpu;
pub mod levels;
pub mod motion;
pub mod plan;

use std::collections::VecDeque;

pub use caption::{Artwork, SongInfo};
pub use plan::{Faders, Song, chapter_times, cues, reigns, songs};

use gpu::{Draw, Gpu, Inputs, WAVE_SAMPLES};
use levels::{Analyser, FFT_SIZE, MusicFollower};
use motion::{MotionFollower, tempo_factor};
use plan::{CAPTION_SECS, Look};

/// Picture sizes offered for export: (width, height, label).
pub const RESOLUTIONS: [(u32, u32, &str); 3] = [
    (1280, 720, "720p (1280×720)"),
    (1920, 1080, "1080p (1920×1080)"),
    (3840, 2160, "4K (3840×2160)"),
];
/// Frame rates offered for export.
pub const FRAME_RATES: [u32; 4] = [24, 25, 30, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for VideoSettings {
    fn default() -> Self {
        VideoSettings {
            width: 1920,
            height: 1080,
            fps: 30,
        }
    }
}

/// What to draw: the songs (as [`songs`] gives them), what each caption says, and the range.
pub struct VideoPlan {
    pub songs: Vec<Song>,
    /// One per song.
    pub infos: Vec<SongInfo>,
    /// Picks each song's effect and look; a different seed gives a different video.
    pub seed: u64,
    /// The effects to use (indices into [`effects::EFFECTS`]); empty means all of them.
    pub effects: Vec<usize>,
    /// The crossfader and volume faders, which decide when each song's caption shows.
    pub faders: Faders,
    /// The exported range (timeline seconds).
    pub from: f64,
    pub to: f64,
    /// Fade the picture in and out over this many seconds (each at most half the range).
    pub fade: Option<f64>,
}

pub struct Visualiser {
    settings: VideoSettings,
    rate: u32,
    plan: VideoPlan,
    looks: Vec<Look>,
    reigns: Vec<plan::Reign>,
    /// Each caption shown: the song, and when it starts (timeline seconds).
    captions: Vec<(usize, f64)>,
    /// Which of `captions` is drawn into the caption picture.
    caption_shown: Option<usize>,
    fade_len: f64,
    frame: u64,
    /// The latest [`FFT_SIZE`] samples of the mix, mono.
    history: VecDeque<f32>,
    window: Vec<f32>,
    analyser: Analyser,
    follower: MusicFollower,
    motion: MotionFollower,
    /// Per song: how far (seconds) its beat grid has been nudged to line up with the beats heard.
    nudge: Vec<f64>,
    gpu: Gpu,
}

impl Visualiser {
    /// `rate` is the sample rate of the audio passed to [`Visualiser::next_frame`]. Fails if
    /// there's no graphics card to draw with.
    pub fn new(settings: VideoSettings, rate: u32, plan: VideoPlan) -> Result<Self, String> {
        let gpu = Gpu::new(settings.width, settings.height)?;
        let len = plan.to - plan.from;
        let fade_len = plan.fade.map_or(0.0, |f| f.min(len / 2.0).max(0.0));
        // The first caption waits until the picture has mostly faded in.
        let first = plan.from + if fade_len > 0.0 { fade_len * 0.5 } else { 2.0 };
        let reigns = plan::reigns(&plan.songs);
        let cues = plan::cues(&plan.songs, &plan.faders);
        let captions = plan::caption_times(&plan.songs, &cues, plan.to, first);
        Ok(Visualiser {
            reigns,
            looks: plan::looks(plan.songs.len(), plan.seed, &plan.effects),
            nudge: vec![0.0; plan.songs.len()],
            captions,
            caption_shown: None,
            fade_len,
            frame: 0,
            history: std::iter::repeat_n(0.0, FFT_SIZE).collect(),
            window: vec![0.0; FFT_SIZE],
            analyser: Analyser::default(),
            follower: MusicFollower::default(),
            motion: MotionFollower::default(),
            gpu,
            settings,
            rate,
            plan,
        })
    }

    /// Gives song `i` effect `effects[i]`, for looking at particular effects (the stills
    /// example).
    #[doc(hidden)]
    pub fn set_effects(&mut self, effects: &[usize]) {
        for (look, &e) in self.looks.iter_mut().zip(effects) {
            look.effect = e % effects::EFFECTS.len();
        }
    }

    pub fn frame_count(&self) -> u64 {
        ((self.plan.to - self.plan.from) * self.settings.fps as f64).round() as u64
    }

    fn sample_at(&self, frame: u64) -> u64 {
        (frame as f64 * self.rate as f64 / self.settings.fps as f64).round() as u64
    }

    /// How many (stereo) samples of the mix to pass with the next frame.
    pub fn samples_for_next(&self) -> usize {
        (self.sample_at(self.frame + 1) - self.sample_at(self.frame)) as usize
    }

    /// Draws the next frame into `out` (RGBA, top row first). `audio` is the mix (interleaved
    /// stereo) from this frame's time to the next's: [`Visualiser::samples_for_next`] samples.
    pub fn next_frame(&mut self, audio: &[f32], out: &mut Vec<u8>) -> Result<(), String> {
        for s in audio.as_chunks::<2>().0 {
            self.history.pop_front();
            self.history.push_back(0.5 * (s[0] + s[1]));
        }
        let dt = 1.0 / self.settings.fps as f64;
        let t = self.plan.from + self.frame as f64 * dt;
        self.frame += 1;

        let Some(scene) = plan::scene(&self.plan.songs, &self.reigns, t) else {
            out.clear();
            out.resize((self.settings.width * self.settings.height * 4) as usize, 0);
            return Ok(());
        };
        let song = &self.plan.songs[scene.song];

        // The song's beat grid, nudged towards the beats heard.
        let grid = song.beat_len().map(|len| {
            let origin = song.beat_origin + self.nudge[scene.song];
            let index = |x: f64| ((x - origin) / len).floor();
            (index(t + dt / 2.0) > index(t - dt / 2.0), origin, len)
        });

        for (w, h) in self.window.iter_mut().zip(&self.history) {
            *w = *h;
        }
        let spectrum = self.analyser.spectrum(&self.window);
        let bin_width = self.rate as f32 / FFT_SIZE as f32;
        let levels = self
            .follower
            .update(spectrum, bin_width, dt as f32, grid.map(|g| g.0));
        if let Some((_, origin, len)) = grid
            && self.follower.onset()
        {
            // How far the beat heard is from the grid's nearest beat.
            let off = ((t - origin) / len + 0.5).rem_euclid(1.0) - 0.5;
            if off.abs() < 0.25 {
                let n = &mut self.nudge[scene.song];
                *n = (*n + 0.15 * off * len).clamp(-len / 2.0, len / 2.0);
            }
        }
        let m = self
            .motion
            .update(&levels, dt as f32, tempo_factor(song.bpm));

        // No beat flashes while a mix cuts between effects on the beat: together they'd flash
        // too often.
        let cutting = scene.mix.is_some_and(|(_, _, m)| m.beats.is_some());
        let inputs = |look: &Look| Inputs {
            phase: m.phase + look.phase_offset,
            kick: m.kick,
            swing: m.swing,
            ripple: m.ripple,
            ripple_strength: m.ripple_strength,
            seconds: dt as f32,
            bass: levels.bass,
            mid: levels.mid,
            treble: levels.treble,
            energy: levels.energy,
            beat: if cutting { 0.0 } else { levels.beat },
            tint: look.tint,
            variant: look.variant,
            flip: look.flip,
            zoom: look.zoom,
        };
        let draw = |i: usize| Draw {
            song: i,
            effect: self.looks[i].effect,
            inputs: inputs(&self.looks[i]),
        };
        let current = draw(scene.song);
        let outgoing = scene.mix.map(|(i, share, _)| (draw(i), share as f32));

        // The sound wave: the latest 1024 samples, every 4th.
        let wave: Vec<f32> = self
            .history
            .iter()
            .skip(FFT_SIZE - WAVE_SAMPLES * 4)
            .step_by(4)
            .copied()
            .collect();

        let caption = self.caption_at(t);
        let fade = if self.fade_len > 0.0 {
            ((t - self.plan.from) / self.fade_len)
                .min((self.plan.to - t) / self.fade_len)
                .clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        match &outgoing {
            Some((old, share)) => {
                self.gpu
                    .draw(old, Some((&current, *share)), &wave, caption, fade, out)
            }
            None => self.gpu.draw(&current, None, &wave, caption, fade, out),
        }
    }

    /// The caption showing at `t` (drawn when it changes), and its opacity.
    fn caption_at(&mut self, t: f64) -> f32 {
        let showing = self
            .captions
            .iter()
            .enumerate()
            .rev()
            .find(|(_, (_, at))| t >= *at && t < at + CAPTION_SECS)
            .map(|(k, &(i, at))| (k, i, at));
        let Some((k, i, at)) = showing else {
            return 0.0;
        };
        if self.caption_shown != Some(k) {
            let rgba = caption::draw(
                &self.plan.infos[i],
                self.settings.width,
                self.settings.height,
            );
            self.gpu.set_caption(&rgba);
            self.caption_shown = Some(k);
        }
        let next = self.captions.get(k + 1).map(|c| c.1);
        let until = self.plan.songs[i].end.min(next.unwrap_or(f64::INFINITY));
        plan::caption_alpha(at, until, t)
    }
}
