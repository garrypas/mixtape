//! MP4 (music video) export: renders the mix to a temporary WAV, then draws the video from it
//! (`dj-video`) and encodes both with FFmpeg (`dj-io`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

use dj_core::{EXPORT_FADE_SECS, Source};
use dj_engine::Renderer;
use dj_io::{BitDepth, ExportFormat, ExportSettings, StreamDecoder, VideoFormat, VideoPrefs};
use dj_video::{Artwork, SongInfo, VideoPlan, VideoSettings, Visualiser};

use crate::App;
use crate::files::{CANCELLED, ExportJob, effect_batch};

/// Drawing a frame counts this many times as much as rendering its audio, for the progress bar.
const VIDEO_WEIGHT: u64 = 9;

/// Deletes the temporary audio file however the export ends.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The caption for a song: its tags, else its file name ("Artist - Title" is split).
fn song_info(source: &Source) -> SongInfo {
    let tags = dj_io::read_tags(&source.path);
    let (mut artist, mut title) = (tags.artist, tags.title);
    if title.is_none() {
        match source.name.split_once(" - ") {
            Some((a, t)) if artist.is_none() && !a.trim().is_empty() && !t.trim().is_empty() => {
                artist = Some(a.trim().to_string());
                title = Some(t.trim().to_string());
            }
            _ => title = Some(source.name.clone()),
        }
    }
    SongInfo {
        title: title.unwrap_or_default(),
        artist,
        artwork: tags.artwork.map(|p| Artwork {
            width: p.width,
            height: p.height,
            rgba: p.rgba,
        }),
    }
}

fn temp_audio() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("mixtape-video-{}-{nanos}.wav", std::process::id()))
}

impl App {
    pub(crate) fn start_video_export(
        &mut self,
        path: PathBuf,
        settings: ExportSettings,
        video: VideoPrefs,
        from: f64,
        to: f64,
    ) {
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            self.alert = Some(dj_io::FFMPEG_INSTALL_HELP.into());
            return;
        };
        let rate = settings.sample_rate;
        let fps = video.fps.max(1);
        let effects = effect_batch(&video).effects();
        let audio_frames = ((to - from) * rate as f64).round() as u64;
        let video_frames = ((to - from) * fps as f64).round() as u64;
        let per_frame = (rate / fps) as u64 * VIDEO_WEIGHT;
        let total = audio_frames + video_frames * per_frame;
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(AtomicU8::new(0));
        let (tx, rx) = mpsc::channel();

        let fx = self.export_fx(rate);
        let mut renderer = Renderer::new(self.snapshot(), self.opener.clone(), rate);
        renderer.set_master_fx(fx);
        let fades = self.editor.project().export_fades;
        if fades {
            renderer.set_fades(from, to, EXPORT_FADE_SECS);
        }
        renderer.seek(from);
        let sources = self.editor.sources().clone();
        let songs = dj_video::songs(self.editor.project(), &sources);
        let protected: Vec<PathBuf> = sources.values().map(|s| s.path.clone()).collect();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        let (job_done, job_cancel, job_stage, job_path) =
            (done.clone(), cancel.clone(), stage.clone(), path.clone());

        std::thread::spawn(move || {
            let wav = TempFile(temp_audio());
            // 1. The mix's audio, as playback renders it.
            let mut left = audio_frames;
            let mut pull = |buf: &mut [f32]| -> Result<usize, String> {
                if job_cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
                let n = ((buf.len() / 2) as u64).min(left) as usize;
                renderer.render(&mut buf[..n * 2]);
                left -= n as u64;
                job_done.fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            };
            let audio = ExportSettings {
                format: ExportFormat::Wav,
                sample_rate: rate,
                bit_depth: BitDepth::I24,
                bitrate: settings.bitrate,
            };
            let result = dj_io::export(&wav.0, &audio, None, &protected, &mut pull)
                .map_err(|e| e.0)
                .and_then(|()| {
                    job_stage.store(1, Ordering::Relaxed);
                    let infos = songs
                        .iter()
                        .map(|s| song_info(&sources[&s.source]))
                        .collect();
                    let plan = VideoPlan {
                        songs,
                        infos,
                        seed,
                        effects,
                        from,
                        to,
                        fade: fades.then_some(EXPORT_FADE_SECS),
                    };
                    let format = VideoFormat {
                        width: video.width,
                        height: video.height,
                        fps,
                        sample_rate: rate,
                        audio_bitrate: settings.bitrate,
                        hardware: video.hardware,
                    };
                    let progress = |frames: u64| {
                        job_done.store(audio_frames + frames * per_frame, Ordering::Relaxed)
                    };
                    draw_video(
                        &job_path,
                        &wav.0,
                        plan,
                        format,
                        &ffmpeg,
                        &protected,
                        &job_cancel,
                        progress,
                    )
                });
            drop(wav);
            let _ = tx.send((result, renderer.take_master_fx()));
        });
        self.export_job = Some(ExportJob {
            path,
            done,
            total,
            cancel,
            stage: Some(stage),
            result: rx,
        });
    }
}

/// Draws the video for the mix in `wav` and encodes it, with the audio, to `path`.
#[allow(clippy::too_many_arguments)]
fn draw_video(
    path: &Path,
    wav: &Path,
    plan: VideoPlan,
    format: VideoFormat,
    ffmpeg: &dj_io::Ffmpeg,
    protected: &[PathBuf],
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let settings = VideoSettings {
        width: format.width,
        height: format.height,
        fps: format.fps,
    };
    let mut vis = Visualiser::new(settings, format.sample_rate, plan)?;
    let mut audio = StreamDecoder::open(wav).map_err(|e| e.0)?;
    let mut encoder =
        dj_io::VideoEncoder::start(path, &format, wav, ffmpeg, protected).map_err(|e| e.0)?;
    let mut buf = vec![];
    let mut frame = vec![];
    for i in 0..vis.frame_count() {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        buf.clear();
        buf.resize(vis.samples_for_next() * 2, 0.0);
        let mut got = 0;
        while got < buf.len() {
            let n = audio.read(&mut buf[got..]);
            if n == 0 {
                break; // past the end: silence
            }
            got += n * 2;
        }
        vis.next_frame(&buf, &mut frame)?;
        encoder.write_frame(&frame).map_err(|e| e.0)?;
        progress(i + 1);
    }
    encoder.finish().map_err(|e| e.0)
}
