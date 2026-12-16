//! Connects the engine to the io layer's decoder and to the plugin host.

use dj_core::Source;
use dj_engine::{AudioSource, MasterFx, SourceOpener};
use dj_io::StreamDecoder;
use dj_plugins::Chain;

/// The master plugins, as the engine's master effects.
pub struct ChainFx(pub Chain);

impl MasterFx for ChainFx {
    fn active(&self) -> bool {
        self.0.is_active()
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.0.process(l, r);
    }
    fn reset(&mut self) {
        self.0.reset();
    }
}

pub struct FileOpener;

struct Decoder(StreamDecoder);

impl AudioSource for Decoder {
    fn channels(&self) -> usize {
        self.0.channels()
    }
    fn seek(&mut self, frame: u64) -> bool {
        self.0.seek(frame)
    }
    fn read(&mut self, buf: &mut [f32]) -> usize {
        self.0.read(buf)
    }
}

impl SourceOpener for FileOpener {
    fn open(&self, source: &Source) -> Option<Box<dyn AudioSource>> {
        let d = StreamDecoder::open(&source.path).ok()?;
        Some(Box::new(Decoder(d)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use dj_core::{Editor, LaneRef};
    use dj_engine::{Renderer, Snapshot};
    use dj_io::{BitDepth, ExportFormat, ExportSettings};

    /// A 3-second test file whose left channel is a ramp, so any timing error shows.
    fn make_file(dir: &std::path::Path, format: ExportFormat) -> std::path::PathBuf {
        let path = dir.join(format!("ramp.{}", format.extension()));
        let total = 44100 * 3;
        let mut i = 0usize;
        let mut pull = |buf: &mut [f32]| -> Result<usize, String> {
            let n = (buf.len() / 2).min(total - i);
            for k in 0..n {
                let t = (i + k) as f32 / 44100.0;
                buf[2 * k] = (2.0 * std::f32::consts::PI * 220.0 * t).sin() * (0.2 + 0.2 * t);
                buf[2 * k + 1] = 0.0;
            }
            i += n;
            Ok(n)
        };
        let s = ExportSettings {
            format,
            sample_rate: 44100,
            bit_depth: BitDepth::I24,
            bitrate: 320,
        };
        let ff = dj_io::find_ffmpeg(None);
        dj_io::export(&path, &s, ff.as_ref(), &[], &mut pull).unwrap();
        path
    }

    /// Render 1 s from timeline 1.5 s of a clip placed at 0.5 s, and compare it with the file
    /// decoded straight through (file time 1.0 s).
    #[test]
    fn decoded_audio_lands_at_the_right_time() {
        let dir = std::env::temp_dir().join(format!("dj-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut formats = vec![ExportFormat::Wav, ExportFormat::Flac];
        if dj_io::find_ffmpeg(None).is_some_and(|f| f.mp3_encoder.is_some()) {
            formats.push(ExportFormat::Mp3);
        }
        for format in formats {
            let path = make_file(&dir, format);
            let info = dj_io::probe(&path).unwrap();
            let mut e = Editor::new();
            let s = e.add_source(path.clone(), info.duration, info.sample_rate, info.channels);
            e.add_clip(0, s, 0.5).unwrap();
            e.set_lane_point(LaneRef::Crossfader, 0.0, -1.0);
            let snap = Arc::new(Snapshot {
                project: e.project().clone(),
                sources: e.sources().clone(),
                eq: Default::default(),
            });
            let mut r = Renderer::new(snap, Arc::new(FileOpener), 44100);
            r.seek(1.5);
            let mut out = vec![0.0f32; 44100 * 2];
            r.render(&mut out);

            let mut d = StreamDecoder::open(&path).unwrap();
            let mut all = vec![0.0f32; 44100 * 3 * d.channels()];
            let n = d.read(&mut all);
            let ch = d.channels();
            let direct: Vec<f32> = (0..n).map(|f| all[f * ch]).collect();
            // Best alignment within ±50 samples should be zero offset.
            let err_at = |off: i64| -> f64 {
                (1000..43000)
                    .map(|k| {
                        let a = out[2 * k] as f64;
                        let b = direct[(44100 + k as i64 + off) as usize] as f64;
                        (a - b).powi(2)
                    })
                    .sum()
            };
            let best = (-50..=50)
                .min_by(|a, b| err_at(*a).total_cmp(&err_at(*b)))
                .unwrap();
            assert_eq!(best, 0, "{format:?}: audio is {best} samples off");
            assert!(
                err_at(0) / 42000.0 < 1e-4,
                "{format:?}: mismatch {}",
                err_at(0)
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
