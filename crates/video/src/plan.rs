//! Which song is playing when, which effect (and look) each song gets, how one effect mixes
//! into the next, and when each song's caption shows.

use dj_core::{Project, SourceId, TIME_EPSILON};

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
        .flat_map(|t| &t.clips)
        .filter_map(|c| sources.get(&c.source).map(|s| (c, s)))
        .collect();
    clips.sort_by(|a, b| a.0.timeline_start.total_cmp(&b.0.timeline_start));
    let mut songs: Vec<Song> = vec![];
    for (clip, source) in clips {
        let end = clip.timeline_end(source);
        if let Some(last) = songs.last_mut()
            && last.source == clip.source
            && clip.timeline_start <= last.end + SAME_SONG_GAP
        {
            last.end = last.end.max(end);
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
        });
    }
    songs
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

/// When each song's caption starts (timeline seconds), or `None` if it isn't shown in the
/// exported range. It shows as the song first takes over: halfway through the mix into it, or
/// a few seconds in, but never before `first` (the earliest a caption may show in the export).
pub fn caption_times(
    songs: &[Song],
    reigns: &[Reign],
    from: f64,
    to: f64,
    first: f64,
) -> Vec<Option<f64>> {
    let starts: Vec<Option<f64>> = (0..songs.len())
        .map(|i| {
            let r = reigns.iter().find(|r| r.song == i)?;
            Some(match r.takeover {
                Some((_, end, true)) => r.from + 0.5 * (end - r.from),
                _ => r.from + 3.0,
            })
        })
        .collect();
    (0..songs.len())
        .map(|i| {
            let at = starts[i]?.max(first);
            let next = starts
                .iter()
                .flatten()
                .copied()
                .filter(|s| *s > at)
                .fold(f64::INFINITY, f64::min);
            let ends = songs[i].end.min(next);
            // Shown only if there's time for most of it, and the song is in the range.
            (songs[i].end > from && at < to && ends - at >= CAPTION_SECS * 0.5).then_some(at)
        })
        .collect()
}

/// YouTube needs chapters at least this long (seconds).
pub const MIN_CHAPTER_SECS: f64 = 10.0;

/// A tracklist for the exported range `from`..`to`: each song (index into `songs`) and when it
/// comes in, in seconds from the start of the export. A song comes in as it first takes over
/// (halfway through the mix into it, else as it starts). The first is at 0, songs are listed
/// once each, and one that would come in less than [`MIN_CHAPTER_SECS`] after the last listed
/// (or before the end) is left out, as YouTube ignores chapters that short.
pub fn chapter_times(songs: &[Song], reigns: &[Reign], from: f64, to: f64) -> Vec<(usize, f64)> {
    let mut firsts: Vec<(usize, f64)> = vec![];
    for r in reigns {
        if firsts.iter().any(|(s, _)| *s == r.song) {
            continue;
        }
        let at = match r.takeover {
            Some((_, end, true)) => r.from + 0.5 * (end - r.from),
            _ => r.from,
        };
        firsts.push((r.song, at));
    }
    firsts.sort_by(|a, b| a.1.total_cmp(&b.1));
    let length = to - from;
    let mut out: Vec<(usize, f64)> = vec![];
    for (song, at) in firsts {
        if songs[song].end <= from + TIME_EPSILON || at >= to {
            continue;
        }
        let t = (at - from).max(0.0).floor();
        if t > length - MIN_CHAPTER_SECS {
            continue;
        }
        match out.last_mut() {
            // A later song already playing at the start takes the first line.
            Some(last) if t == 0.0 => *last = (song, 0.0),
            Some(last) if t - last.1 < MIN_CHAPTER_SECS => {}
            _ => out.push((song, t)),
        }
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
        }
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
        let c = caption_times(&songs, &r, 0.0, 300.0, 2.0);
        assert_eq!(c, [Some(3.0), Some(110.0)]);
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
    fn captions_show_as_each_song_takes_over() {
        let songs = [
            song(1, 0.0, 100.0, None),
            song(2, 80.0, 200.0, None),
            song(3, 300.0, 302.0, None),
        ];
        let r = reigns(&songs);
        let c = caption_times(&songs, &r, 0.0, 302.0, 2.0);
        assert_eq!(c[0], Some(3.0));
        assert_eq!(c[1], Some(90.0)); // halfway through the mix
        assert_eq!(c[2], None); // too short to read
        // A range that starts mid-song shows that song's caption soon after the start.
        let c = caption_times(&songs, &r, 120.0, 302.0, 122.0);
        assert_eq!(c[0], None);
        assert_eq!(c[1], Some(122.0));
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
        let r = reigns(&songs);
        assert_eq!(
            chapter_times(&songs, &r, 0.0, 900.0),
            vec![(0, 0.0), (1, 290.0), (2, 610.0)]
        );
        // From part-way through A: times are from the start of the range.
        assert_eq!(
            chapter_times(&songs, &r, 100.0, 900.0),
            vec![(0, 0.0), (1, 190.0), (2, 510.0)]
        );
        // From inside B: A is left out, B is first at 0, C runs off the end but is listed.
        assert_eq!(
            chapter_times(&songs, &r, 400.0, 700.0),
            vec![(1, 0.0), (2, 210.0)]
        );
        // A song coming in within the last few seconds isn't listed.
        assert_eq!(
            chapter_times(&songs, &r, 0.0, 615.0),
            vec![(0, 0.0), (1, 290.0)]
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
        let r = reigns(&songs);
        assert_eq!(
            chapter_times(&songs, &r, 120.0, 850.0),
            vec![(0, 0.0), (1, 360.0)]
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
        let r = reigns(&songs);
        let c = chapter_times(&songs, &r, 0.0, 600.0);
        assert_eq!(c.first(), Some(&(0, 0.0)));
        assert_eq!(c.iter().filter(|(s, _)| *s == 0).count(), 1);
        assert!(c.windows(2).all(|w| w[1].1 - w[0].1 >= MIN_CHAPTER_SECS));
        assert_eq!(c.last().map(|c| c.0), Some(2));
    }
}
