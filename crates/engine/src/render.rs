//! Renders the mix: the same code drives real-time playback and offline export.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dj_core::mixer::{db_to_gain, fader_gain};
use dj_core::{
    Clip, ClipId, EqBand, EqSettings, LaneRange, LaneRef, Project, Source, SourceId, TrackParam,
};

use crate::dsp::color::TrackColor;
use crate::dsp::eq::TrackEq;
use crate::dsp::resample::Resampler;
use crate::dsp::stretch::Stretch;
use crate::dsp::vintage::{Crackle, TapeHiss};
use crate::master::{MAX_FX_BLOCK, MasterFx};
use crate::source::{Feed, Reader, SourceOpener};

/// What to render: a copy of the project and its sources at one moment.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub project: Project,
    pub sources: BTreeMap<SourceId, Source>,
    /// The app's EQ tuning (application-wide, so not part of the project).
    pub eq: EqSettings,
}

impl Snapshot {
    /// End of the last clip, in seconds.
    pub fn end(&self) -> f64 {
        self.project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter_map(|c| Some(c.timeline_end(self.sources.get(&c.source)?)))
            .fold(0.0, f64::max)
    }
}

/// Frames per automation step: gains ramp across a block; EQ updates once per block.
const BLOCK: usize = MAX_FX_BLOCK;

/// Plays one clip: source → (time-stretch) → resample to the output rate.
struct Voice {
    clip: Clip,
    source: Source,
    /// Output frame the voice will produce next.
    next: u64,
    feed: Box<dyn Feed>,
    rs: Resampler,
    crackle: Crackle,
}

impl Voice {
    fn new(clip: &Clip, source: &Source, opener: &dyn SourceOpener, rate: u32, at: u64) -> Voice {
        let sr = source.sample_rate as f64;
        let speed = clip.speed(source);
        let t = at as f64 / rate as f64;
        let s_frame = clip.source_time_at(source, t) * sr;
        let file = opener.open(source);
        let (feed, rs): (Box<dyn Feed>, Resampler) =
            if clip.preserve_key && (speed - 1.0).abs() > 1e-9 {
                let rs = Resampler::new(sr / rate as f64, clip.oversampling, 0.0);
                let s0 = s_frame - rs.history() as f64 * speed;
                (
                    Box::new(Stretch::new(file, source.sample_rate, s0, speed)),
                    rs,
                )
            } else {
                let step = speed * sr / rate as f64;
                let (base, frac) = if step == 1.0 {
                    (s_frame.round(), 0.0)
                } else {
                    (s_frame.floor(), s_frame - s_frame.floor())
                };
                let rs = Resampler::new(step, clip.oversampling, frac);
                let start = base as i64 - rs.history() as i64;
                (Box::new(Reader::new(file, start)), rs)
            };
        Voice {
            clip: clip.clone(),
            source: source.clone(),
            next: at,
            feed,
            rs,
            crackle: Crackle::new(clip.id.0),
        }
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.rs.process(self.feed.as_mut(), l, r);
        self.next += l.len() as u64;
    }
}

/// Whether a voice playing `a` can carry on playing `b` (settings that only add texture on top,
/// like vinyl crackle, can change without restarting it).
fn same_playback(a: &Clip, b: &Clip) -> bool {
    Clip {
        vinyl_crackle: b.vinyl_crackle,
        ..a.clone()
    } == *b
}

pub struct Renderer {
    snap: Arc<Snapshot>,
    opener: Arc<dyn SourceOpener>,
    rate: u32,
    /// Next frame of the mix (before the master plugins), counted from timeline zero.
    pos: u64,
    /// Timeline frame of the next frame [`Renderer::render`] outputs. Behind `pos` by the
    /// master plugins' latency.
    out_pos: u64,
    voices: HashMap<ClipId, Voice>,
    eq: [TrackEq; 2],
    color: [TrackColor; 2],
    hiss: TapeHiss,
    bufs: [[Vec<f32>; 2]; 2],
    fx: Option<Box<dyn MasterFx>>,
    /// Latency of the master plugins already compensated for (0 when they're inactive).
    fx_latency: usize,
    /// Plugin output frames still to drop (latency compensation), or silent frames to insert
    /// (the latency went down).
    fx_skip: usize,
    fx_pad: usize,
    /// One block of the mix after the master plugins, before the master volume, and how much
    /// of it has been used.
    post: [Vec<f32>; 2],
    post_len: usize,
    post_read: usize,
    /// Export fades: (range start, range end, fade length), in frames.
    fades: Option<(u64, u64, u64)>,
}

/// Gain at `x` (0 to 1) of the way through a fade-in. Squared, so the level rises evenly
/// to the ear rather than jumping up at the start, as a linear fade does.
fn fade_curve(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x
}

impl Renderer {
    pub fn new(snap: Arc<Snapshot>, opener: Arc<dyn SourceOpener>, rate: u32) -> Self {
        Renderer {
            snap,
            opener,
            rate,
            pos: 0,
            voices: HashMap::new(),
            eq: Default::default(),
            color: Default::default(),
            hiss: TapeHiss::default(),
            bufs: std::array::from_fn(|_| [vec![0.0; BLOCK], vec![0.0; BLOCK]]),
            out_pos: 0,
            fx: None,
            fx_latency: 0,
            fx_skip: 0,
            fx_pad: 0,
            post: [vec![0.0; BLOCK], vec![0.0; BLOCK]],
            post_len: 0,
            post_read: 0,
            fades: None,
        }
    }

    /// Fade the output in over the first `secs` after `from` and out over the last `secs`
    /// before `to` (timeline seconds; each fade at most half the range). For exports.
    pub fn set_fades(&mut self, from: f64, to: f64, secs: f64) {
        let rate = self.rate as f64;
        let (a, b) = ((from * rate).round() as u64, (to * rate).round() as u64);
        let len = ((secs * rate).round() as u64).min((b.saturating_sub(a)) / 2);
        self.fades = (len > 0).then_some((a, b, len));
    }

    /// Run the mix through master effects (the master channel's plugins), before the master
    /// volume. Takes effect from the next seek.
    pub fn set_master_fx(&mut self, fx: Option<Box<dyn MasterFx>>) {
        self.fx = fx;
    }

    /// Hand back the master effects (so they can be released where they were made).
    pub fn take_master_fx(&mut self) -> Option<Box<dyn MasterFx>> {
        self.fx.take()
    }

    fn active_fx_latency(&self) -> usize {
        self.fx
            .as_ref()
            .filter(|f| f.active())
            .map_or(0, |f| f.latency())
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Timeline position of the next frame output, in seconds.
    pub fn position(&self) -> f64 {
        self.out_pos as f64 / self.rate as f64
    }

    pub fn seek(&mut self, t: f64) {
        self.pos = (t.max(0.0) * self.rate as f64).round() as u64;
        self.out_pos = self.pos;
        if let Some(fx) = &mut self.fx {
            fx.reset();
        }
        // The mix runs ahead of the output by the plugins' latency: their first output frames
        // are dropped.
        self.fx_latency = self.active_fx_latency();
        self.fx_skip = self.fx_latency;
        self.fx_pad = 0;
        self.post_len = 0;
        self.post_read = 0;
        self.voices.clear();
        for e in &mut self.eq {
            e.reset();
        }
        for c in &mut self.color {
            c.reset();
        }
        self.hiss.reset();
    }

    /// Switch to an edited project. Clips that didn't change keep playing seamlessly.
    pub fn set_snapshot(&mut self, snap: Arc<Snapshot>) {
        self.snap = snap;
    }

    /// Render interleaved stereo frames into `out` and advance.
    pub fn render(&mut self, out: &mut [f32]) {
        let mut used = HashSet::new();
        let mut done = 0;
        let frames = out.len() / 2;
        while done < frames {
            if self.post_read == self.post_len {
                self.next_post_block(&mut used);
            }
            let n = (self.post_len - self.post_read).min(frames - done);
            self.master_out(&mut out[done * 2..(done + n) * 2]);
            done += n;
        }
        self.voices.retain(|id, _| used.contains(id));
    }

    /// Fill `post` with the next block of the mix after the master plugins.
    fn next_post_block(&mut self, used: &mut HashSet<ClipId>) {
        let latency = self.active_fx_latency();
        if latency != self.fx_latency {
            // A plugin was added, removed, bypassed or changed its latency while playing.
            if latency > self.fx_latency {
                self.fx_skip += latency - self.fx_latency;
            } else {
                let less = self.fx_latency - latency;
                let skipped = less.min(self.fx_skip);
                self.fx_skip -= skipped;
                self.fx_pad += less - skipped;
            }
            self.fx_latency = latency;
        }
        let [l, r] = &mut self.post;
        if self.fx_pad > 0 {
            // The latency went down: fill the gap with silence to stay in line.
            let n = self.fx_pad.min(BLOCK);
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            self.fx_pad -= n;
            self.post_len = n;
            self.post_read = 0;
            return;
        }
        let mut l = std::mem::take(l);
        let mut r = std::mem::take(r);
        self.render_block(&mut l, &mut r, used);
        if let Some(fx) = self.fx.as_mut().filter(|f| f.active()) {
            fx.process(&mut l, &mut r);
        }
        let start = self.fx_skip.min(BLOCK);
        self.fx_skip -= start;
        self.post = [l, r];
        self.post_read = start;
        self.post_len = BLOCK;
    }

    /// Take frames from `post`, apply the master volume and tape hiss, and write them to `out`.
    fn master_out(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        let rate = self.rate as f64;
        let (f0, f1) = (self.out_pos, self.out_pos + n as u64);
        let p = &self.snap.project;
        let master = |f: u64| {
            db_to_gain(
                p.master_volume.value_at(f as f64 / rate),
                LaneRange::VOLUME.min,
            ) as f32
        };
        let (m0, m1) = (master(f0), master(f1));
        let [l, r] = &self.post;
        let i0 = self.post_read;
        for i in 0..n {
            let g = m0 + (m1 - m0) * (i as f32 / n as f32);
            out[2 * i] = l[i0 + i] * g;
            out[2 * i + 1] = r[i0 + i] * g;
        }
        self.post_read += n;
        // The finished mix recorded to tape: hiss after the master volume.
        if p.tape_hiss > 0 {
            let [l, r] = &mut self.bufs[0];
            let (l, r) = (&mut l[..n], &mut r[..n]);
            l.fill(0.0);
            r.fill(0.0);
            self.hiss.process(p.tape_hiss, rate, l, r);
            for i in 0..n {
                out[2 * i] += l[i];
                out[2 * i + 1] += r[i];
            }
        }
        // Export fades, on everything (hiss included), so the file starts and ends silent.
        if let Some((a, b, len)) = self.fades {
            let touches = f0 < a + len || f1 > b - len;
            if touches {
                for i in 0..n {
                    let f = f0 + i as u64;
                    let into = f.saturating_sub(a) as f64 / len as f64;
                    let left = b.saturating_sub(f) as f64 / len as f64;
                    let g = (fade_curve(into) * fade_curve(left)) as f32;
                    out[2 * i] *= g;
                    out[2 * i + 1] *= g;
                }
            }
        }
        self.out_pos = f1;
    }

    /// Mix the next [`BLOCK`] frames of both channels into `out_l` and `out_r` (before the
    /// master plugins and volume).
    fn render_block(&mut self, out_l: &mut [f32], out_r: &mut [f32], used: &mut HashSet<ClipId>) {
        let n = out_l.len();
        let rate = self.rate as f64;
        let (f0, f1) = (self.pos, self.pos + n as u64);
        let (t0, t1) = (f0 as f64 / rate, f1 as f64 / rate);
        let tm = (t0 + t1) / 2.0;
        let snap = self.snap.clone();
        let p = &snap.project;
        let silence = LaneRange::VOLUME.min;

        let gains_at = |t: f64| {
            let (x1, x2) = p.crossfader_curve.gains(p.crossfader.value_at(t));
            // Channel gain (trim), then the channel's volume fader.
            let v = |ti: usize| {
                db_to_gain(p.tracks[ti].gain_db, silence)
                    * fader_gain(p.lane_value(LaneRef::Track(ti, TrackParam::Volume), &snap.eq, t))
            };
            [(x1 * v(0)) as f32, (x2 * v(1)) as f32]
        };
        let (g0, g1) = (gains_at(t0), gains_at(t1));

        for (ti, track) in p.tracks.iter().enumerate() {
            let [l, r] = &mut self.bufs[ti];
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            // Tempo of the clip playing mid-block (Dub Echo's timing).
            let mut bpm = None;
            for clip in &track.clips {
                let Some(src) = snap.sources.get(&clip.source) else {
                    continue;
                };
                if clip.timeline_start <= tm && tm < clip.timeline_end(src) {
                    bpm = clip.target_bpm.or(clip.base_bpm(src));
                }
                let cs = (clip.timeline_start * rate).round() as u64;
                let ce = (clip.timeline_end(src) * rate).round() as u64;
                let (a, b) = (cs.max(f0), ce.min(f1));
                if a >= b {
                    continue;
                }
                let stale = self.voices.get(&clip.id).is_none_or(|v| {
                    v.next != a || !same_playback(&v.clip, clip) || v.source != *src
                });
                if stale {
                    let v = Voice::new(clip, src, self.opener.as_ref(), self.rate, a);
                    self.voices.insert(clip.id, v);
                }
                let v = self.voices.get_mut(&clip.id).unwrap();
                let (i0, i1) = ((a - f0) as usize, (b - f0) as usize);
                v.render(&mut l[i0..i1], &mut r[i0..i1]);
                // Transparent loudness matching. Clips on a track don't overlap, so only
                // this clip's samples are in the slice.
                let g = db_to_gain(clip.gain_db(src), f64::NEG_INFINITY) as f32;
                if g != 1.0 {
                    l[i0..i1]
                        .iter_mut()
                        .chain(&mut r[i0..i1])
                        .for_each(|x| *x *= g);
                }
                // On the record, so it goes through the channel like the music.
                v.crackle
                    .process(clip.vinyl_crackle, rate, &mut l[i0..i1], &mut r[i0..i1]);
                used.insert(clip.id);
            }
            let eq = &self.snap.eq;
            let eq_gains =
                EqBand::ALL.map(|b| p.lane_value(LaneRef::Track(ti, TrackParam::Eq(b)), eq, tm));
            let filters = EqBand::ALL.map(|b| eq.filter(p.eq_mode, b));
            self.eq[ti].process(filters, eq_gains, rate, &mut l[..n], &mut r[..n]);
            let knob = |t| p.lane(LaneRef::Track(ti, TrackParam::Filter)).value_at(t);
            self.color[ti].process(
                p.color_fx_at(tm),
                knob(t0),
                knob(t1),
                bpm,
                rate,
                &mut l[..n],
                &mut r[..n],
            );
        }

        let [a, b] = &self.bufs;
        for i in 0..n {
            let f = i as f32 / n as f32;
            let ga = g0[0] + (g1[0] - g0[0]) * f;
            let gb = g0[1] + (g1[1] - g0[1]) * f;
            out_l[i] = a[0][i] * ga + b[0][i] * gb;
            out_r[i] = a[1][i] * ga + b[1][i] * gb;
        }
        self.pos = f1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AudioSource;
    use dj_core::Editor;

    /// Every source is a constant 0.5 (left) / -0.25 (right) signal, 10 s at 44.1 kHz.
    struct Dc;
    struct DcSource(u64);

    impl AudioSource for DcSource {
        fn channels(&self) -> usize {
            2
        }
        fn seek(&mut self, f: u64) -> bool {
            self.0 = f;
            true
        }
        fn read(&mut self, buf: &mut [f32]) -> usize {
            let left = (441_000u64.saturating_sub(self.0) as usize).min(buf.len() / 2);
            for f in buf[..left * 2].as_chunks_mut::<2>().0 {
                f[0] = 0.5;
                f[1] = -0.25;
            }
            self.0 += left as u64;
            left
        }
    }

    impl SourceOpener for Dc {
        fn open(&self, _: &Source) -> Option<Box<dyn AudioSource>> {
            Some(Box::new(DcSource(0)))
        }
    }

    fn render(e: &Editor, rate: u32, from: f64, frames: usize) -> Vec<f32> {
        let snap = Arc::new(Snapshot {
            project: e.project().clone(),
            sources: e.sources().clone(),
            eq: Default::default(),
        });
        let mut r = Renderer::new(snap, Arc::new(Dc), rate);
        r.seek(from);
        let mut out = vec![0.0; frames * 2];
        r.render(&mut out);
        out
    }

    #[test]
    fn plays_clip_where_it_is_with_crossfader() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 1.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0); // track 1 only
        let out = render(&e, 44100, 0.0, 44100 * 2);
        assert_eq!(out[2 * 44000], 0.0); // before the clip
        assert_eq!(out[2 * 44200], 0.5); // bit-exact at the same rate
        assert_eq!(out[2 * 44200 + 1], -0.25);
        // The clip ends at 11 s.
        let out = render(&e, 44100, 10.9, 44100 / 5);
        assert_eq!(out[2 * 100], 0.5);
        assert_eq!(out[2 * (44100 / 5 - 10)], 0.0);
    }

    #[test]
    fn tempo_change_and_rate_conversion_keep_level() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.set_detected_bpm(s, Some(120.0));
        let c = e.add_clip(1, s, 0.0).unwrap();
        e.set_target_bpm(c, Some(126.0)).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, 1.0);
        for preserve in [false, true] {
            e.set_preserve_key(c, preserve).unwrap();
            let out = render(&e, 48000, 2.0, 4800);
            let v = out[2 * 2400];
            assert!((v - 0.5).abs() < 0.01, "preserve {preserve}: {v}");
        }
    }

    #[test]
    fn volume_automation_applies() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        e.set_lane_point(LaneRef::Track(0, TrackParam::Volume), 0.0, 5.0);
        let out = render(&e, 44100, 1.0, 100);
        assert!((out[10] - 0.5 * 0.25).abs() < 1e-5); // fader at 5: a quarter of the level
        e.set_gain(0, -6.0);
        let out = render(&e, 44100, 1.0, 100);
        assert!((out[10] - 0.5 * 0.25 * 10f32.powf(-6.0 / 20.0)).abs() < 1e-5);
        e.set_lane_point(LaneRef::MasterVolume, 0.0, LaneRange::VOLUME.min);
        let out = render(&e, 44100, 1.0, 100);
        assert_eq!(out[10], 0.0); // master at −∞
    }

    #[test]
    fn color_fx_automation_switches_the_effect() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        e.set_lane_point(LaneRef::Track(0, TrackParam::Filter), 0.0, -100.0);
        // Filter (a low-pass, which passes the DC source) until 1 s, then Noise.
        e.set_lane_point(LaneRef::ColorFx, 0.0, 3.0);
        e.set_lane_point(LaneRef::ColorFx, 1.0, 2.0);
        let out = render(&e, 44100, 0.0, 88200);
        let left = |a: usize, b: usize| -> Vec<f32> { (a..b).map(|i| out[2 * i]).collect() };
        let spread = |v: Vec<f32>| {
            let (lo, hi) = v
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
            hi - lo
        };
        assert!(spread(left(30_000, 40_000)) < 1e-3); // steady DC through the low-pass
        assert!(spread(left(60_000, 80_000)) > 1e-3); // noise mixed in
    }

    #[test]
    fn loudness_gain_applies() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        let c = e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        e.set_rms(s, Some(-10.0));
        e.set_loudness(c, -16.0).unwrap(); // −6 dB
        let out = render(&e, 44100, 1.0, 100);
        assert!((out[10] - 0.5 * 10f32.powf(-6.0 / 20.0)).abs() < 1e-5);
    }

    #[test]
    fn crackle_and_hiss_are_added_only_when_on() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        let c = e.add_clip(0, s, 1.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        let spread = |v: &[f32], a: usize, b: usize| {
            let it = (a..b).map(|i| v[2 * i]);
            it.clone().fold(f32::MIN, f32::max) - it.fold(f32::MAX, f32::min)
        };
        let out = render(&e, 44100, 0.0, 88200);
        assert_eq!(spread(&out, 0, 40_000), 0.0);
        assert_eq!(spread(&out, 50_000, 88_000), 0.0);
        // Crackle only where the clip plays.
        e.set_vinyl_crackle(c, 3).unwrap();
        let out = render(&e, 44100, 0.0, 88200);
        assert_eq!(spread(&out, 0, 40_000), 0.0);
        assert!(spread(&out, 50_000, 88_000) > 0.0);
        // Hiss everywhere.
        e.set_vinyl_crackle(c, 0).unwrap();
        e.set_tape_hiss(2);
        let out = render(&e, 44100, 0.0, 88200);
        assert!(spread(&out, 0, 40_000) > 0.0);
    }

    /// Clicks every 0.5 s of source time (from 0.25 s), 10 s at 44.1 kHz.
    struct Clicks;
    struct ClickSource(u64);

    impl AudioSource for ClickSource {
        fn channels(&self) -> usize {
            2
        }
        fn seek(&mut self, f: u64) -> bool {
            self.0 = f;
            true
        }
        fn read(&mut self, buf: &mut [f32]) -> usize {
            let left = (441_000u64.saturating_sub(self.0) as usize).min(buf.len() / 2);
            for f in buf[..left * 2].as_chunks_mut::<2>().0 {
                let on = self.0 >= 11025 && (self.0 - 11025) % 22050 < 64;
                *f = if on { [1.0, 1.0] } else { [0.0, 0.0] };
                self.0 += 1;
            }
            left
        }
    }

    impl SourceOpener for Clicks {
        fn open(&self, _: &Source) -> Option<Box<dyn AudioSource>> {
            Some(Box::new(ClickSource(0)))
        }
    }

    /// A click in the source plays at the timeline time the clip's mapping says (which is
    /// where the waveform and beat grid are drawn), at changed tempo, both ways.
    #[test]
    fn tempo_change_keeps_timing() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.set_detected_bpm(s, Some(120.0));
        let c = e.add_clip(0, s, 1.0).unwrap();
        e.trim_clip(c, 2.0, 10.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        for (target, preserve) in [(126.0, false), (126.0, true), (110.0, false), (110.0, true)] {
            e.set_target_bpm(c, Some(target)).unwrap();
            e.set_preserve_key(c, preserve).unwrap();
            let clip = e.project().clip(c).unwrap().clone();
            let src = e.source(s).unwrap().clone();
            // The click at source 4.25 s.
            let want = clip.timeline_start + (4.25 - clip.source_start) / clip.speed(&src);
            let snap = Arc::new(Snapshot {
                project: e.project().clone(),
                sources: e.sources().clone(),
                eq: Default::default(),
            });
            for from in [0.0, want - 0.3] {
                let mut r = Renderer::new(snap.clone(), Arc::new(Clicks), 48000);
                r.seek(from);
                let mut out = vec![0.0; 48000 * 6 * 2];
                r.render(&mut out);
                // Onset: first frame near `want` that rises above half the click's peak.
                let w0 = ((want - 0.2 - from) * 48000.0) as usize;
                let w1 = ((want + 0.2 - from) * 48000.0) as usize;
                let peak = out[2 * w0..2 * w1].iter().fold(0f32, |m, x| m.max(x.abs()));
                let i = (w0..w1).find(|&i| out[2 * i].abs() > peak * 0.5).unwrap();
                let got = from + i as f64 / 48000.0;
                let err_ms = (got - want) * 1000.0;
                eprintln!("target {target} preserve {preserve} from {from:.2}: {err_ms:+.2} ms");
                assert!(
                    err_ms.abs() < 5.0,
                    "{target} {preserve} from {from}: {err_ms} ms"
                );
            }
        }
    }

    #[test]
    fn export_fades_in_and_out_over_the_range() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        e.set_tape_hiss(3);
        let snap = Arc::new(Snapshot {
            project: e.project().clone(),
            sources: e.sources().clone(),
            eq: Default::default(),
        });
        // Range 1 s to 9 s, 2 s fades.
        let mut r = Renderer::new(snap, Arc::new(Dc), 1000);
        r.set_fades(1.0, 9.0, 2.0);
        r.seek(1.0);
        let mut out = vec![0.0; 2 * 8000];
        r.render(&mut out);
        let left = |t: f64| out[2 * (((t - 1.0) * 1000.0) as usize)];
        assert_eq!(left(1.0), 0.0); // silent at the start, hiss too
        assert!((left(2.0) - 0.5 * 0.25).abs() < 0.01); // halfway in: (1/2)² of the level
        assert!((left(5.0) - 0.5).abs() < 0.01);
        assert!((left(8.0) - 0.5 * 0.25).abs() < 0.01);
        assert!(left(8.999).abs() < 0.001);
        // A range shorter than two fades: each takes half of it.
        let mut r2 = Renderer::new(r.snap.clone(), Arc::new(Dc), 1000);
        r2.set_fades(1.0, 2.0, 15.0);
        r2.seek(1.0);
        let mut out = vec![0.0; 2 * 1000];
        r2.render(&mut out);
        assert!((out[2 * 500] - 0.5).abs() < 0.01);
    }

    /// A limiter with look-ahead, as a stand-in for a plugin: delays by `latency` frames and
    /// clamps to ±`ceiling`.
    struct Limiter {
        on: Arc<std::sync::atomic::AtomicBool>,
        latency: Arc<std::sync::atomic::AtomicUsize>,
        ceiling: f32,
        delay: std::collections::VecDeque<[f32; 2]>,
    }

    impl MasterFx for Limiter {
        fn active(&self) -> bool {
            self.on.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn latency(&self) -> usize {
            self.latency.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
            assert!(l.len() <= MAX_FX_BLOCK);
            // A latency change takes effect at once: held audio is dropped, or silence added.
            let lat = self.latency();
            while self.delay.len() > lat {
                self.delay.pop_front();
            }
            while self.delay.len() < lat {
                self.delay.push_front([0.0, 0.0]);
            }
            for i in 0..l.len() {
                self.delay.push_back([l[i], r[i]]);
                let [a, b] = self.delay.pop_front().unwrap();
                l[i] = a.clamp(-self.ceiling, self.ceiling);
                r[i] = b.clamp(-self.ceiling, self.ceiling);
            }
        }
        fn reset(&mut self) {
            self.delay.clear();
        }
    }

    type Limiter3 = (
        Box<Limiter>,
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
    );

    fn limiter(latency: usize) -> Limiter3 {
        let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let lat = Arc::new(std::sync::atomic::AtomicUsize::new(latency));
        let fx = Box::new(Limiter {
            on: on.clone(),
            latency: lat.clone(),
            ceiling: 0.25,
            delay: Default::default(),
        });
        (fx, on, lat)
    }

    #[test]
    fn master_fx_runs_before_the_master_volume() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        e.set_lane_point(LaneRef::MasterVolume, 0.0, -6.0);
        let snap = Arc::new(Snapshot {
            project: e.project().clone(),
            sources: e.sources().clone(),
            eq: Default::default(),
        });
        let (fx, on, _) = limiter(0);
        let mut r = Renderer::new(snap, Arc::new(Dc), 44100);
        r.set_master_fx(Some(fx));
        r.seek(1.0);
        let mut out = vec![0.0; 200];
        r.render(&mut out);
        let half = 10f32.powf(-6.0 / 20.0);
        // Limited to 0.25, then the master volume: pre-fader, like Logic's inserts.
        assert!((out[10] - 0.25 * half).abs() < 1e-6, "{}", out[10]);
        // Bypassed (or no plugins): straight through, from the next block.
        on.store(false, std::sync::atomic::Ordering::Relaxed);
        let mut out = vec![0.0; 2 * 1000];
        r.render(&mut out);
        assert!((out[2 * 900] - 0.5 * half).abs() < 1e-6, "{}", out[2 * 900]);
    }

    /// The plugins' latency is compensated: a click comes out when it would without them,
    /// from any start point, in odd-sized render calls, and after the latency changes.
    #[test]
    fn master_fx_latency_is_compensated() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
        let snap = Arc::new(Snapshot {
            project: e.project().clone(),
            sources: e.sources().clone(),
            eq: Default::default(),
        });
        let onset = |out: &[f32]| (0..out.len() / 2).find(|&i| out[2 * i] > 0.1);
        for latency in [0, 1, 127, 128, 300, 4410] {
            let (fx, _, lat) = limiter(latency);
            let mut r = Renderer::new(snap.clone(), Arc::new(Clicks), 44100);
            r.set_master_fx(Some(fx));
            r.seek(0.2); // first click at 0.25 s
            let mut out = vec![0.0; 2 * 44100];
            for chunk in out.chunks_mut(2 * 77) {
                r.render(chunk);
            }
            assert_eq!(onset(&out), Some(2205), "latency {latency}");
            // Latency goes up then down mid-play: still in line afterwards.
            lat.store(latency + 1000, std::sync::atomic::Ordering::Relaxed);
            r.render(&mut out[..2 * 1000]);
            lat.store(latency / 2, std::sync::atomic::Ordering::Relaxed);
            let t = r.position();
            let mut out = vec![0.0; 2 * 44100];
            r.render(&mut out);
            // Clicks are at 0.25 + 0.5k s. The drop leaves a silent gap, which may hide the
            // next one: check the one after.
            let next = ((0.75 + 0.5 * ((t - 0.25) / 0.5).ceil()) - t) * 44100.0;
            let from = next as usize - 100;
            let got = (from + onset(&out[2 * from..]).unwrap()) as f64;
            assert!(
                (got - next).abs() <= 1.0,
                "latency {latency}: {got} vs {next}"
            );
        }
    }

    /// `cargo test -p dj-engine --release -- --ignored --nocapture render_speed`
    #[test]
    #[ignore]
    fn render_speed() {
        let mut e = Editor::new();
        let s = e.add_source("a.wav".into(), 10.0, 44100, 2);
        e.set_detected_bpm(s, Some(120.0));
        let a = e.add_clip(0, s, 0.0).unwrap();
        let b = e.add_clip(1, s, 0.0).unwrap();
        for c in [a, b] {
            e.set_target_bpm(c, Some(126.0)).unwrap();
            e.set_oversampling(c, dj_core::Oversampling::X4).unwrap();
        }
        e.set_preserve_key(b, true).unwrap();
        e.set_lane_point(LaneRef::Track(0, TrackParam::Eq(EqBand::Low)), 0.0, -10.0);
        e.set_lane_point(LaneRef::Track(1, TrackParam::Eq(EqBand::High)), 0.0, 5.0);
        let start = std::time::Instant::now();
        let secs = 9;
        render(&e, 48000, 0.0, 48000 * secs);
        let took = start.elapsed().as_secs_f64();
        eprintln!(
            "{secs} s of audio in {took:.3} s: {:.0}x real time",
            secs as f64 / took
        );
    }
}
