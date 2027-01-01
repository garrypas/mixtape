//! Renders every effect with a made-up 120 BPM song and saves pictures of each, so they can be
//! looked at. Prints each effect's speed and two seconds of brightness (there should be about
//! one peak per beat, so four).
//!
//!     cargo run -p dj-video --release --example stills -- <folder> [effect id...]

use std::f32::consts::TAU;
use std::time::Instant;

use dj_core::SourceId;
use dj_video::effects::EFFECTS;
use dj_video::{Artwork, Song, SongInfo, VideoPlan, VideoSettings, Visualiser};

const RATE: u32 = 48000;

/// Kick on every beat, a hi-hat on the off-beats, a bass line and a chord pad.
fn music(t: f32) -> [f32; 2] {
    let beat = 0.5;
    let since = t % beat;
    let kick = (TAU * (50.0 + 80.0 * (-since * 30.0).exp()) * since).sin() * (-since * 12.0).exp();
    let off = (t + beat / 2.0) % beat;
    let hat = (((t * 91_237.0).sin() * 43_758.5).fract() - 0.5) * (-off * 60.0).exp();
    let bar = (t / 2.0).floor() as usize % 4;
    let root = [55.0, 65.4, 49.0, 73.4][bar];
    let bass = (TAU * root * t).sin() * 0.5;
    let pad: f32 = [1.0, 1.26, 1.5]
        .iter()
        .map(|r| (TAU * root * 4.0 * r * t).sin())
        .sum();
    let swell = 0.5 + 0.5 * (TAU * t / 8.0).sin();
    let m = 0.45 * kick + 0.12 * hat + 0.15 * bass + 0.03 * pad * swell;
    [m, m]
}

fn artwork() -> Artwork {
    let (w, h) = (300u32, 300u32);
    let mut rgba = vec![];
    for y in 0..h {
        for x in 0..w {
            let r = ((x as f32 / w as f32) * 255.0) as u8;
            let g = ((y as f32 / h as f32) * 200.0) as u8;
            let ring = (((x as f32 - 150.0).hypot(y as f32 - 150.0) / 12.0).sin() > 0.0) as u8;
            rgba.extend_from_slice(&[r, g, 120 + 100 * ring, 255]);
        }
    }
    Artwork {
        width: w,
        height: h,
        rgba,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().cloned().unwrap_or_else(|| "stills".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let only: Vec<&String> = args.iter().skip(1).collect();
    let settings = VideoSettings {
        width: 1280,
        height: 720,
        fps: 30,
    };
    for (index, effect) in EFFECTS.iter().enumerate() {
        if !only.is_empty() && !only.iter().any(|o| *o == effect.id) {
            continue;
        }
        // Two songs: this effect for 7 s, then a 4 s mix into the next effect.
        let songs = vec![
            Song {
                source: SourceId(1),
                start: 0.0,
                end: 11.0,
                bpm: Some(120.0),
                beat_origin: 0.0,
                parts: vec![(0, 0.0, 11.0)],
            },
            Song {
                source: SourceId(2),
                start: 7.0,
                end: 20.0,
                bpm: Some(120.0),
                beat_origin: 7.0,
                parts: vec![(1, 7.0, 20.0)],
            },
        ];
        let infos = vec![
            SongInfo {
                title: effect.name.into(),
                artist: Some("The Test Signals".into()),
                artwork: Some(artwork()),
            },
            SongInfo {
                title: "Next".into(),
                ..Default::default()
            },
        ];
        let plan = VideoPlan {
            songs,
            infos,
            seed: index as u64,
            effects: vec![],
            faders: Default::default(),
            from: 0.0,
            to: 11.0,
            fade: None,
        };
        let mut v = match Visualiser::new(settings, RATE, plan) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        v.set_effects(&[index, (index + 1) % EFFECTS.len()]);
        let mut frame = vec![];
        let mut sample = 0u64;
        let mut brightness = vec![];
        let started = Instant::now();
        for i in 0..v.frame_count() {
            let n = v.samples_for_next();
            let audio: Vec<f32> = (0..n)
                .flat_map(|k| music((sample + k as u64) as f32 / RATE as f32))
                .collect();
            sample += n as u64;
            v.next_frame(&audio, &mut frame).unwrap();
            let t = i as f32 / 30.0;
            if (4.0..6.0).contains(&t) {
                // Luma of every 97th pixel.
                let px: Vec<f32> = frame
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .step_by(97)
                    .map(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32)
                    .collect();
                brightness.push(px.iter().sum::<f32>() / px.len() as f32);
            }
            for (at, name) in [(90, "a"), (165, "b"), (270, "mix")] {
                if i == at {
                    let path = dir.join(format!("{}-{name}.png", effect.id));
                    image::save_buffer(&path, &frame, 1280, 720, image::ExtendedColorType::Rgba8)
                        .unwrap();
                }
            }
        }
        let fps = v.frame_count() as f64 / started.elapsed().as_secs_f64();
        let peaks = brightness
            .windows(3)
            .filter(|w| w[1] > w[0] && w[1] >= w[2] && w[1] > 1.0)
            .count();
        let (lo, hi) = brightness
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
        println!(
            "{:<14} {:>6.0} fps  brightness {:>5.1}-{:<5.1} peaks {peaks}",
            effect.id, fps, lo, hi
        );
    }
}
