//! Which song is playing when, which effect (and look) each song gets, how one effect mixes
//! into the next, and when each song's caption shows (and its tracklist chapter starts).

use dj_core::mixer::{db_to_gain, fader_gain};
use dj_core::{CrossfaderCurve, Lane, LaneRange, Project, SourceId, TIME_EPSILON};

use crate::effects::EFFECTS;

/// Clips of the same file closer than this (seconds) are one song (e.g. the parts of a split).
const SAME_SONG_GAP: f64 = 0.5;
/// Songs that overlap less than this (seconds) change effect with a quick fade, not a mix.
const MIN_MIX: f64 = 1.0;
/// Length of the quick fade between songs that don't overlap (seconds).
const QUICK_FADE: f64 = 1.0;
/// How long a caption shows, and how long it takes to fade in or out (seconds).
pub const CAPTION_SECS: f64 = 8.0;
pub const CAPTION_FADE: f64 = 0.8;
/// How long the crossfader must favour a song before its caption shows (seconds).
pub const CAPTION_AFTER: f64 = 3.0;
/// A song's caption isn't shown again within this long of the last time it was (seconds).
pub const CAPTION_REPEAT: f64 = 180.0;
/// How finely the crossfader is followed when finding captions (seconds), and the most steps
/// taken (very long timelines are followed more coarsely).
const CUE_STEP: f64 = 0.01;
const MAX_CUE_STEPS: f64 = 2_000_000.0;
/// A channel quieter than this through its faders (linear gain, −60 dB) isn't heard.
const AUDIBLE: f64 = 0.001;
/// Channels within this of each other (dB) are as loud as each other.
const LEVEL_TIE_DB: f64 = 1.0;
/// Cuts come no faster than this (seconds), for the same reason as `MIN_BEAT_GAP`.
const MIN_CUT_GAP: f64 = 0.35;

/// One song in the mix: consecutive clips of the same file, on either track.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub source: SourceId,
    /// Timeline seconds.
    pub start: f64,
    pub end: f64,
    /// The tempo it plays at (after any tempo change), if known.
    pub bpm: Option<f64>,
    /// A timeline time on the song's beat grid (its first downbeat, or where it starts).
    pub beat_origin: f64,
    /// Where it plays: each clip's track (0 or 1), start and end (timeline seconds).
    pub parts: Vec<(usize, f64, f64)>,
}

impl Song {
    /// Seconds per beat, if the tempo is known.
    pub fn beat_len(&self) -> Option<f64> {
        self.bpm.filter(|b| *b > 0.0).map(|b| 60.0 / b)
    }
}

/// The songs in the project, in the order they start.
pub fn songs(project: &Project, sources: &dj_core::editor::Sources) -> Vec<Song> {
    let mut clips: Vec<_> = project
        .tracks
        .iter()
        .enumerate()
        .flat_map(|(k, t)| t.clips.iter().map(move |c| (k, c)))
        .filter_map(|(k, c)| sources.get(&c.source).map(|s| (c, s, k)))
        .collect();
    clips.sort_by(|a, b| a.0.timeline_start.total_cmp(&b.0.timeline_start));
    let mut songs: Vec<Song> = vec![];
    for (clip, source, track) in clips {
        let end = clip.timeline_end(source);
        let part = (track, clip.timeline_start, end);
        if let Some(last) = songs.last_mut()
            && last.source == clip.source
            && clip.timeline_start <= last.end + SAME_SONG_GAP
        {
            last.end = last.end.max(end);
            last.parts.push(part);
            continue;
        }
        let bpm = clip
            .base_bpm(source)
            .map(|b| clip.target_bpm.unwrap_or(b))
            .filter(|b| b.is_finite() && *b > 0.0);
        let speed = clip.speed(source);
        let beat_origin = source
            .downbeat
            .filter(|d| d.is_finite())
            .map_or(clip.timeline_start, |d| {
                clip.timeline_start + (d - clip.source_start) / speed
            });
        songs.push(Song {
            source: clip.source,
            start: clip.timeline_start,
            end,
            bpm,
            beat_origin,
            parts: vec![part],
        });
    }
    songs
}

/// The faders that decide which song the listener is given: the crossfader (movements and
/// curve) and each channel's volume fader and gain (trim).
#[derive(Clone, Debug, PartialEq)]
pub struct Faders {
    pub crossfader: Lane,
    pub curve: CrossfaderCurve,
    /// Each channel's volume fader automation (0..=10).
    pub volume: [Lane; 2],
    /// Each channel's gain (trim) in dB.
    pub trim_db: [f64; 2],
}

impl Faders {
    pub fn of(project: &Project) -> Self {
        Faders {
            crossfader: project.crossfader.clone(),
            curve: project.crossfader_curve,
            volume: [
                project.tracks[0].fader.clone(),
                project.tracks[1].fader.clone(),
            ],
            trim_db: [project.tracks[0].gain_db, project.tracks[1].gain_db],
        }
    }

    /// Crossfader position (−1..=1) and each channel's level (linear gain) at `t`, as the
    /// renderer applies them.
    fn at(&self, t: f64) -> (f64, [f64; 2]) {
        let x = self.crossfader.value_at(t);
        let (x1, x2) = self.curve.gains(x);
        let level = |k: usize, xg: f64| {
            xg * fader_gain(self.volume[k].value_at(t))
                * db_to_gain(self.trim_db[k], LaneRange::VOLUME.min)
        };
        (x, [level(0, x1), level(1, x2)])
    }
}

impl Default for Faders {
    /// Crossfader in the centre, volume faders up, no trim.
    fn default() -> Self {
        Faders {
            crossfader: Lane::new(LaneRange::CROSSFADER),
            curve: CrossfaderCurve::default(),
            volume: [Lane::new(LaneRange::FADER), Lane::new(LaneRange::FADER)],
            trim_db: [0.0; 2],
        }
    }
}

/// The song the faders favour at `t`: of those playing and audible, the loudest through the
/// crossfader, volume fader and trim. Within [`LEVEL_TIE_DB`] of each other, the one on the side
/// the crossfader leans to; then the one that started last.
fn favoured(songs: &[Song], faders: &Faders, t: f64) -> Option<usize> {
    let (x, levels) = faders.at(t);
    // The best so far: song, level (dB) and crossfader lean towards it.
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, s) in songs.iter().enumerate() {
        if s.start > t + TIME_EPSILON {
            break; // sorted by start
        }
        let here = s
            .parts
            .iter()
            .filter(|(k, a, b)| {
                *a <= t + TIME_EPSILON && t < b - TIME_EPSILON && levels[*k] > AUDIBLE
            })
            .map(|&(k, ..)| (20.0 * levels[k].log10(), if k == 0 { -x } else { x }))
            .reduce(|a, b| if b.0 > a.0 { b } else { a });
        let Some((db, lean)) = here else { continue };
        let better = best.is_none_or(|(_, bdb, blean)| {
            if (db - bdb).abs() > LEVEL_TIE_DB {
                db > bdb
            } else {
                lean >= blean - 1e-9
            }
        });
        if better {
            best = Some((i, db, lean));
        }
    }
    best.map(|(i, ..)| i)
}

/// When each song's caption is due (timeline seconds), in order: once the faders have
/// favoured it for [`CAPTION_AFTER`] seconds. A song can be due more than once (the DJ went
/// back to it); [`caption_times`] decides which are shown.
pub fn cues(songs: &[Song], faders: &Faders) -> Vec<(usize, f64)> {
    let (Some(a), Some(b)) = (
        songs.iter().map(|s| s.start).reduce(f64::min),
        songs.iter().map(|s| s.end).reduce(f64::max),
    ) else {
        return vec![];
    };
    let step = CUE_STEP.max((b - a) / MAX_CUE_STEPS);
    let steps = ((b - a) / step).ceil().max(0.0) as usize;
    let mut out = vec![];
    // The song favoured, since when, and whether it's been cued.
    let mut run: Option<(usize, f64, bool)> = None;
    for k in 0..=steps {
        let t = a + k as f64 * step;
        let now = favoured(songs, faders, t);
        match (&mut run, now) {
            (Some((song, since, cued)), Some(n)) if *song == n => {
                if !*cued && t - *since >= CAPTION_AFTER - TIME_EPSILON {
                    out.push((n, *since + CAPTION_AFTER));
                    *cued = true;
                }
            }
            _ => run = now.map(|n| (n, t, false)),
        }
    }
    out
}

/// How a song's effect is varied, so no two songs look the same. Chosen at random.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub effect: usize,
    /// Added to every colour's hue, 0-1.
    pub tint: f32,
    /// Each effect's own variation (number of mirrors, petals, arms...), 0-1.
    pub variant: f32,
    /// 1 or -1: mirrored left to right.
    pub flip: f32,
    /// 0.85-1.2: how close the picture is.
    pub zoom: f32,
    /// Added to the motion clock, so the effect starts at a different point.
    pub phase_offset: f32,
}

/// A small, seeded random number generator (xorshift64*), so a plan can be repeated.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// 0 (inclusive) to 1 (exclusive).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// A look for each song. Effects (indices into [`EFFECTS`]; empty means all) are dealt like
/// cards: every one is used once before any repeats, and a song never gets the same effect as
/// the one before (unless there's only one).
pub fn looks(count: usize, seed: u64, effects: &[usize]) -> Vec<Look> {
    let pool: Vec<usize> = effects
        .iter()
        .copied()
        .filter(|&e| e < EFFECTS.len())
        .collect();
    let pool = if pool.is_empty() {
        (0..EFFECTS.len()).collect()
    } else {
        pool
    };
    let mut rng = Rng::new(seed);
    let mut deck: Vec<usize> = vec![];
    let mut out: Vec<Look> = vec![];
    for _ in 0..count {
        if deck.is_empty() {
            deck = pool.clone();
        }
        let prev = out.last().map(|l| l.effect);
        let mut pick = rng.below(deck.len());
        if Some(deck[pick]) == prev && deck.len() > 1 {
            pick = (pick + 1 + rng.below(deck.len() - 1)) % deck.len();
        }
        let effect = deck.swap_remove(pick);
        out.push(Look {
            effect,
            tint: rng.unit(),
            variant: rng.unit(),
            flip: if rng.unit() < 0.5 { 1.0 } else { -1.0 },
            zoom: 0.85 + 0.35 * rng.unit(),
            phase_offset: 40.0 * rng.unit(),
        });
    }
    out
}

/// Where a change from one song's effect to the next has got to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixMoment {
    /// 0 when the mix starts, 1 when it's over.
    pub progress: f64,
    /// Beats since it started (on the incoming song's grid) and how long each lasts; `None`
    /// when there's no beat to count, which just fades.
    pub beats: Option<(i64, f64)>,
}

fn smooth(from: f64, to: f64, v: f64) -> f64 {
    let x = ((v - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How much of the incoming effect to show (0-1) during a mix: a fade from one to the other,
/// with cuts back and forth on the beat through the middle (more of them as the mix goes on).
/// The first eighth only fades. Ported from Playlists (`blend.ts`).
pub fn mix_share(m: MixMoment) -> f64 {
    const CUTS: [(f64, &[i64]); 3] = [(0.4, &[3]), (0.65, &[1, 3]), (1.0, &[1, 2, 3])];
    let fade = smooth(0.0, 1.0, m.progress);
    let Some((count, secs)) = m.beats else {
        return fade;
    };
    if count <= 0 {
        return fade;
    }
    let length = if secs < MIN_CUT_GAP { 2 } else { 1 };
    let step = count / length;
    // Decided by where the mix was when this beat began, so the pattern only changes on a beat.
    let begun = m.progress * ((step * length) as f64 / count as f64);
    if begun < 0.125 {
        return fade;
    }
    let show = CUTS
        .iter()
        .find(|(until, _)| begun <= *until)
        .is_none_or(|(_, beats)| beats.contains(&(step % 4)));
    if show {
        fade + (1.0 - fade) * 0.85
    } else {
        fade * (0.15 + 0.85 * smooth(0.8, 0.95, m.progress))
    }
}

/// What to draw at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    /// The song in charge: its tempo drives the beats and movement.
    pub song: usize,
    /// While changing effect: the outgoing song, the incoming share (0-1) and the moment.
    pub mix: Option<(usize, f64, MixMoment)>,
}

/// A song in charge of the picture from `from` (timeline seconds) until the next reign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reign {
    pub song: usize,
    pub from: f64,
    /// How it took over: from which song, until when (timeline seconds), and whether that
    /// was a mix to cut on the beat (or just a quick fade). `None` for the first.
    pub takeover: Option<(usize, f64, bool)>,
}

/// Who's in charge when. The song in charge is the latest to start of those playing (in a gap,
/// the last one to play), so a mix hands over as the new song comes in, and if a later song
/// ends while an earlier one plays on, the earlier one takes back over.
pub fn reigns(songs: &[Song]) -> Vec<Reign> {
    let Some(first) = songs.first() else {
        return vec![];
    };
    let mut times: Vec<f64> = songs.iter().flat_map(|s| [s.start, s.end]).collect();
    times.sort_by(f64::total_cmp);
    let mut out = vec![Reign {
        song: 0,
        from: first.start,
        takeover: None,
    }];
    for t in times {
        let current = out.last().unwrap().song;
        let playing = songs
            .iter()
            .enumerate()
            .rev()
            .find(|(_, s)| s.start <= t + TIME_EPSILON && t < s.end - TIME_EPSILON)
            .map(|(i, _)| i);
        let Some(song) = playing.filter(|&i| i != current) else {
            continue;
        };
        let (prev, new) = (&songs[current], &songs[song]);
        // A song played inside a longer one (an overlay, not a hand-over) mixes in over at
        // most half its length.
        let mix_end = if prev.end > new.end {
            t + (new.end - new.start) / 2.0
        } else {
            prev.end
        };
        let takeover = if (new.start - t).abs() < TIME_EPSILON && mix_end - t >= MIN_MIX {
            (current, mix_end, true)
        } else {
            (current, t + QUICK_FADE, false)
        };
        out.push(Reign {
            song,
            from: t,
            takeover: Some(takeover),
        });
    }
    out
}

/// The scene at timeline time `t`, given the [`reigns`] of `songs`.
pub fn scene(songs: &[Song], reigns: &[Reign], t: f64) -> Option<Scene> {
    let i = reigns
        .partition_point(|r| r.from <= t + TIME_EPSILON)
        .saturating_sub(1);
    let reign = reigns.get(i)?;
    let mix = reign.takeover.and_then(|(prev, end, beats)| {
        (t < end).then(|| {
            let a = reign.from;
            let progress = ((t - a) / (end - a)).clamp(0.0, 1.0);
            let s = &songs[reign.song];
            let beats = beats.then(|| s.beat_len()).flatten().map(|len| {
                let index = |x: f64| ((x - s.beat_origin) / len).floor() as i64;
                (index(t) - index(a), len)
            });
            let m = MixMoment { progress, beats };
            (prev, mix_share(m), m)
        })
    });
    Some(Scene {
        song: reign.song,
        mix,
    })
}

/// The captions to show, from the [`cues`]: each song and when its caption starts (timeline
/// seconds), in order, none before `first` (the earliest a caption may show in the export) or
/// from `to` on. A song playing at `first` whose cue came earlier shows at `first`. A caption
/// isn't shown again within [`CAPTION_REPEAT`] of the same file's last one, nor unless most of
/// it fits before the song ends or the next caption starts.
pub fn caption_times(
    songs: &[Song],
    cues: &[(usize, f64)],
    to: f64,
    first: f64,
) -> Vec<(usize, f64)> {
    let early = cues
        .iter()
        .rfind(|c| c.1 < first)
        .filter(|c| songs[c.0].end > first + TIME_EPSILON)
        .map(|c| (c.0, first));
    let candidates: Vec<(usize, f64)> = early
        .into_iter()
        .chain(cues.iter().copied().filter(|c| c.1 >= first && c.1 < to))
        .collect();
    let mut shown: Vec<(usize, f64)> = vec![];
    let recent = |shown: &[(usize, f64)], song: usize, at: f64| {
        shown
            .iter()
            .any(|&(s, t)| songs[s].source == songs[song].source && at - t < CAPTION_REPEAT)
    };
    for (k, &(song, at)) in candidates.iter().enumerate() {
        if recent(&shown, song, at) {
            continue;
        }
        let next = candidates[k + 1..]
            .iter()
            .find(|&&(s, t)| songs[s].source != songs[song].source && !recent(&shown, s, t))
            .map_or(f64::INFINITY, |c| c.1);
        if songs[song].end.min(next) - at >= CAPTION_SECS * 0.5 {
            shown.push((song, at));
        }
    }
    shown
}

/// YouTube needs chapters at least this long (seconds).
pub const MIN_CHAPTER_SECS: f64 = 10.0;

/// A tracklist for the exported range `from`..`to`: each song (index into `songs`) and when it
/// comes in, in seconds from the start of the export. Songs come in when their captions show
/// (see [`caption_times`]), so the two agree. The first is at 0, and one that would come in
/// less than [`MIN_CHAPTER_SECS`] after the last listed (or before the end) is left out, as
/// YouTube ignores chapters that short.
pub fn chapter_times(
    songs: &[Song],
    cues: &[(usize, f64)],
    from: f64,
    to: f64,
) -> Vec<(usize, f64)> {
    let length = to - from;
    let mut out: Vec<(usize, f64)> = vec![];
    for (song, at) in caption_times(songs, cues, to, from) {
        let t = (at - from).max(0.0).floor();
        if t > length - MIN_CHAPTER_SECS {
            continue;
        }
        match out.last_mut() {
            Some(last) if t - last.1 < MIN_CHAPTER_SECS => {}
            _ => out.push((song, t)),
        }
    }
    // YouTube needs the first chapter at 0:00.
    if let Some(first) = out.first_mut() {
        first.1 = 0.0;
    }
    out
}

/// How visible a caption that starts at `at` is at time `t` (0-1).
pub fn caption_alpha(at: f64, until: f64, t: f64) -> f32 {
    let end = (at + CAPTION_SECS).min(until);
    let into = (t - at) / CAPTION_FADE;
    let left = (end - t) / CAPTION_FADE;
    smooth(0.0, 1.0, into.min(left)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(source: u64, start: f64, end: f64, bpm: Option<f64>) -> Song {
        Song {
            source: SourceId(source),
            start,
            end,
            bpm,
            beat_origin: start,
            // Odd sources on track 1, even ones on track 2.
            parts: vec![((source as usize + 1) % 2, start, end)],
        }
    }

    /// A crossfader moving through `points` (time, position −1..=1).
    fn fader(points: &[(f64, f64)]) -> Faders {
        let mut f = Faders::default();
        f.crossfader.points = points
            .iter()
            .map(|&(time, value)| dj_core::AutoPoint { time, value })
            .collect();
        f
    }

    fn close(cues: &[(usize, f64)], want: &[(usize, f64)]) -> bool {
        cues.len() == want.len()
            && cues
                .iter()
                .zip(want)
                .all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 0.03)
    }

    #[test]
    fn looks_deal_every_effect_before_repeating() {
        let n = EFFECTS.len();
        let l = looks(n * 2 + 3, 7, &[]);
        let first: std::collections::HashSet<_> = l[..n].iter().map(|l| l.effect).collect();
        assert_eq!(first.len(), n);
        assert!(l.windows(2).all(|w| w[0].effect != w[1].effect));
        // Different seeds give different plans.
        assert_ne!(looks(8, 1, &[]), looks(8, 2, &[]));
        assert_eq!(looks(8, 3, &[]), looks(8, 3, &[]));
    }

    #[test]
    fn looks_use_only_the_chosen_effects() {
        let chosen = [2, 5, 9];
        let l = looks(10, 4, &chosen);
        assert!(l.iter().all(|l| chosen.contains(&l.effect)));
        assert!(l.windows(2).all(|w| w[0].effect != w[1].effect));
        // One effect: every song gets it.
        assert!(looks(4, 4, &[3]).iter().all(|l| l.effect == 3));
        // Nothing usable chosen: all of them.
        assert_eq!(looks(5, 4, &[usize::MAX]), looks(5, 4, &[]));
    }

    #[test]
    fn batches_split_the_effects() {
        use crate::effects::Batch;
        let mut all = vec![];
        for b in Batch::ALL {
            let e = b.effects();
            assert!(e.len() >= 5);
            assert!(e.iter().all(|&i| EFFECTS[i].batch == b));
            assert_eq!(Batch::from_id(b.id()), Some(b));
            all.extend(e);
        }
        all.sort();
        assert_eq!(all, (0..EFFECTS.len()).collect::<Vec<_>>());
        assert_eq!(Batch::from_id("nonsense"), None);
    }

    #[test]
    fn scenes_follow_the_songs_and_their_mixes() {
        let songs = [
            song(1, 0.0, 100.0, Some(120.0)),
            song(2, 80.0, 200.0, Some(120.0)),
            song(3, 205.0, 300.0, None),
        ];
        let r = reigns(&songs);
        assert_eq!(r.len(), 3);
        assert_eq!(
            scene(&songs, &r, 10.0).unwrap(),
            Scene { song: 0, mix: None }
        );
        // Halfway through the 20 s mix.
        let s = scene(&songs, &r, 90.0).unwrap();
        assert_eq!(s.song, 1);
        let (out, _, m) = s.mix.unwrap();
        assert_eq!(out, 0);
        assert!((m.progress - 0.5).abs() < 1e-9);
        assert_eq!(m.beats, Some((20, 0.5)));
        assert_eq!(scene(&songs, &r, 150.0).unwrap().mix, None);
        // No overlap: a quick fade with no beats; in the gap, the last song stays.
        assert_eq!(scene(&songs, &r, 202.0).unwrap().song, 1);
        let s = scene(&songs, &r, 205.5).unwrap();
        assert_eq!(s.song, 2);
        assert_eq!(s.mix.unwrap().2.beats, None);
    }

    #[test]
    fn an_earlier_song_takes_back_over_when_a_later_one_ends() {
        // A short song over a long one.
        let songs = [song(1, 0.0, 300.0, None), song(2, 100.0, 140.0, None)];
        let r = reigns(&songs);
        assert_eq!(
            r.iter().map(|r| (r.song, r.from)).collect::<Vec<_>>(),
            [(0, 0.0), (1, 100.0), (0, 140.0)]
        );
        let s = scene(&songs, &r, 140.5).unwrap();
        assert_eq!(s.song, 0);
        assert_eq!(s.mix.unwrap().0, 1);
        // Its caption isn't shown again.
        let c = caption_times(&songs, &cues(&songs, &Faders::default()), 300.0, 2.0);
        assert!(close(&c, &[(0, 3.0), (1, 103.0)]), "{c:?}");
    }

    #[test]
    fn mix_cuts_on_the_beat_and_ends_on_the_new_effect() {
        let at = |progress: f64, count: i64| {
            mix_share(MixMoment {
                progress,
                beats: Some((count, 0.5)),
            })
        };
        assert!(at(0.05, 2) < 0.1); // the first eighth only fades
        // Through the middle, some beats show the incoming effect and some the outgoing.
        let middle: Vec<f64> = (40..48).map(|c| at(c as f64 / 80.0, c)).collect();
        assert!(middle.iter().any(|s| *s > 0.8) && middle.iter().any(|s| *s < 0.5));
        assert!(at(1.0, 80) > 0.99);
        assert_eq!(
            mix_share(MixMoment {
                progress: 1.0,
                beats: None
            }),
            1.0
        );
    }

    #[test]
    fn captions_wait_for_the_crossfader() {
        // A on track 1, B on track 2 from 200 s; the crossfader stays on A until 250 s, then
        // moves across to B by 260 s (past the centre at 255 s).
        let songs = [song(1, 0.0, 300.0, None), song(2, 200.0, 500.0, None)];
        let f = fader(&[(250.0, -1.0), (260.0, 1.0)]);
        let c = cues(&songs, &f);
        assert!(close(&c, &[(0, 3.0), (1, 258.0)]), "{c:?}");
        // Moving into B for less than 3 s and back doesn't count.
        let songs = [song(1, 0.0, 300.0, None), song(2, 100.0, 500.0, None)];
        let f = fader(&[
            (150.0, -1.0),
            (151.0, 1.0),
            (152.0, 1.0),
            (153.0, -1.0),
            (290.0, -1.0),
            (291.0, 1.0),
        ]);
        let c = cues(&songs, &f);
        assert!(close(&c, &[(0, 3.0), (0, 155.5), (1, 293.5)]), "{c:?}");
        // A coming back is due again, but not shown: it was shown 3 minutes ago at most.
        let shown = caption_times(&songs, &c, 500.0, 2.0);
        assert!(close(&shown, &[(0, 3.0), (1, 293.5)]), "{shown:?}");
        // With the crossfader left in the centre, the new song is favoured as it starts.
        let songs = [song(1, 0.0, 300.0, None), song(2, 200.0, 500.0, None)];
        let c = cues(&songs, &Faders::default());
        assert!(close(&c, &[(0, 3.0), (1, 203.0)]), "{c:?}");
        // A song the crossfader silences all along is never due.
        let f = fader(&[(0.0, -1.0)]);
        assert!(close(&cues(&songs, &f), &[(0, 3.0)]));
    }

    #[test]
    fn captions_follow_the_volume_faders() {
        // Crossfader in the centre. A on track 1; B on track 2 from 200 s, its fader down until
        // 220 s, then up to full by 240 s. B is as loud as A (within 1 dB) at about 238.9 s.
        let songs = [song(1, 0.0, 300.0, None), song(2, 200.0, 500.0, None)];
        let lane = |points: &[(f64, f64)]| {
            let mut l = Lane::new(LaneRange::FADER);
            l.points = points
                .iter()
                .map(|&(time, value)| dj_core::AutoPoint { time, value })
                .collect();
            l
        };
        let mut f = Faders::default();
        f.volume[1] = lane(&[(220.0, 0.0), (240.0, 10.0)]);
        let c = cues(&songs, &f);
        assert!(close(&c, &[(0, 3.0), (1, 241.88)]), "{c:?}");
        // B only brought halfway up (−12 dB) stays quieter: it's in once A ends.
        f.volume[1] = lane(&[(220.0, 0.0), (240.0, 5.0)]);
        let c = cues(&songs, &f);
        assert!(close(&c, &[(0, 3.0), (1, 303.0)]), "{c:?}");
        // B's channel gain turned right down: silent, never in.
        f.volume[1] = Lane::new(LaneRange::FADER);
        f.trim_db[1] = f64::NEG_INFINITY;
        assert!(close(&cues(&songs, &f), &[(0, 3.0)]));
    }

    #[test]
    fn captions_not_repeated_within_three_minutes() {
        // A on track 1 all along, B on track 2 from 100 to 400 s. The crossfader goes to B at
        // 100 s, back to A at 150 s, to B at 250 s, then back to A at 350 s.
        let songs = [song(1, 0.0, 600.0, None), song(2, 100.0, 400.0, None)];
        let f = fader(&[
            (100.0, -1.0),
            (101.0, 1.0),
            (150.0, 1.0),
            (151.0, -1.0),
            (250.0, -1.0),
            (251.0, 1.0),
            (350.0, 1.0),
            (351.0, -1.0),
        ]);
        let c = cues(&songs, &f);
        assert!(
            close(
                &c,
                &[(0, 3.0), (1, 103.5), (0, 153.5), (1, 253.5), (0, 353.5)]
            ),
            "{c:?}"
        );
        // A at 153.5 and B at 253.5 come within 3 minutes of their last captions; A at 353.5
        // doesn't.
        let shown = caption_times(&songs, &c, 600.0, 2.0);
        assert!(
            close(&shown, &[(0, 3.0), (1, 103.5), (0, 353.5)]),
            "{shown:?}"
        );
        // The tracklist agrees with the captions.
        let chapters = chapter_times(&songs, &c, 0.0, 600.0);
        assert_eq!(chapters, vec![(0, 0.0), (1, 103.0), (0, 353.0)]);
    }

    #[test]
    fn captions_fit_the_range() {
        let songs = [
            song(1, 0.0, 100.0, None),
            song(2, 80.0, 200.0, None),
            song(3, 300.0, 302.0, None),
        ];
        let c = cues(&songs, &Faders::default());
        // Not before the first moment allowed; too short to read isn't shown.
        let shown = caption_times(&songs, &c, 302.0, 5.0);
        assert!(close(&shown, &[(0, 5.0), (1, 83.0)]), "{shown:?}");
        // A range that starts mid-song shows that song's caption soon after the start.
        let shown = caption_times(&songs, &c, 302.0, 122.0);
        assert!(close(&shown, &[(1, 122.0)]), "{shown:?}");
        assert!(caption_alpha(90.0, 200.0, 90.0) == 0.0);
        assert!(caption_alpha(90.0, 200.0, 94.0) == 1.0);
        assert!(caption_alpha(90.0, 200.0, 98.5) < 0.5);
    }

    #[test]
    fn chapters_start_at_zero_and_follow_the_mixes() {
        // A: 0-300, B mixed in 280-600 (mix 280-300, so in at 290), C after a gap at 610.
        let songs = vec![
            song(1, 0.0, 300.0, None),
            song(2, 280.0, 600.0, None),
            song(3, 610.0, 900.0, None),
        ];
        // Crossfader in the centre: each song is in as it starts, captioned 3 s later.
        let r = cues(&songs, &Faders::default());
        assert_eq!(
            chapter_times(&songs, &r, 0.0, 900.0),
            vec![(0, 0.0), (1, 283.0), (2, 613.0)]
        );
        // From part-way through A: times are from the start of the range.
        assert_eq!(
            chapter_times(&songs, &r, 100.0, 900.0),
            vec![(0, 0.0), (1, 183.0), (2, 513.0)]
        );
        // From inside B: A is left out, B is first at 0, C runs off the end but is listed.
        assert_eq!(
            chapter_times(&songs, &r, 400.0, 700.0),
            vec![(1, 0.0), (2, 213.0)]
        );
        // A song coming in within the last few seconds isn't listed.
        assert_eq!(
            chapter_times(&songs, &r, 0.0, 620.0),
            vec![(0, 0.0), (1, 283.0)]
        );
    }

    #[test]
    fn chapters_follow_the_export_range() {
        // A song at 8:00 in the mix is at 6:00 when the first 2 minutes aren't exported, and
        // songs after the end of the range aren't listed.
        let songs = vec![
            song(1, 0.0, 480.0, None),
            song(2, 480.0, 900.0, None),
            song(3, 900.0, 1200.0, None),
        ];
        let r = cues(&songs, &Faders::default());
        assert_eq!(
            chapter_times(&songs, &r, 120.0, 850.0),
            vec![(0, 0.0), (1, 363.0)]
        );
    }

    #[test]
    fn chapters_skip_short_ones_and_list_songs_once() {
        // B plays for 5 s inside A; A takes back over and isn't listed again.
        let songs = vec![
            song(1, 0.0, 300.0, None),
            song(2, 100.0, 105.0, None),
            song(3, 300.0, 600.0, None),
        ];
        let r = cues(&songs, &Faders::default());
        let c = chapter_times(&songs, &r, 0.0, 600.0);
        assert_eq!(c.first(), Some(&(0, 0.0)));
        assert_eq!(c.iter().filter(|(s, _)| *s == 0).count(), 1);
        assert!(c.windows(2).all(|w| w[1].1 - w[0].1 >= MIN_CHAPTER_SECS));
        assert_eq!(c.last().map(|c| c.0), Some(2));
    }
}
