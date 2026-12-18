//! Encoding a music video with FFmpeg: RGBA frames piped in, the mix's audio from a file,
//! H.264 and AAC out, in an MP4.

use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::JoinHandle;

use crate::IoError;
use crate::export::{ffmpeg_output, refuse_sources};
use crate::ffmpeg::Ffmpeg;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Of the audio file, and the AAC encoded from it (kbit/s).
    pub sample_rate: u32,
    pub audio_bitrate: u32,
    /// Encode on the hardware ([`Ffmpeg::h264_hardware`]) if there is one, which keeps the
    /// CPU (and fans) quiet; else with [`Ffmpeg::h264_encoder`].
    pub hardware: bool,
}

/// Writes to a temporary file, renamed into place by [`VideoEncoder::finish`]; dropped without
/// finishing (cancelled or failed), it stops FFmpeg and leaves nothing behind.
pub struct VideoEncoder {
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    errors: Option<JoinHandle<String>>,
    tmp: PathBuf,
    path: PathBuf,
    frame_len: usize,
    done: bool,
}

impl VideoEncoder {
    /// Starts FFmpeg writing `path` from frames still to come and the audio in `audio` (a
    /// file this app wrote). Refuses to write over any of `protected` (the source files).
    pub fn start(
        path: &Path,
        format: &VideoFormat,
        audio: &Path,
        ff: &Ffmpeg,
        protected: &[PathBuf],
    ) -> Result<Self, IoError> {
        refuse_sources(path, protected)?;
        let hardware = ff.h264_hardware.as_deref().filter(|_| format.hardware);
        let video = hardware
            .or(ff.h264_encoder.as_deref())
            .ok_or_else(|| IoError("This FFmpeg has no H.264 encoder.".into()))?;
        let aac = ff.aac_encoder.as_deref().unwrap_or("aac");
        let tmp = path.with_extension("mp4.part");
        let (w, h, fps) = (format.width, format.height, format.fps);
        // For the encoders that take a bitrate: about 0.12 bits a pixel, or 0.2 for hardware
        // encoders, which need more for the same picture (the effects are full of detail).
        let per_pixel = if hardware.is_some() { 20 } else { 12 };
        let bitrate = format!(
            "{}k",
            (w as u64 * h as u64 * fps as u64 * per_pixel / 100_000).max(2000)
        );
        let quality: Vec<&str> = match video {
            "libx264" => vec!["-preset", "fast", "-crf", "19"],
            _ => vec!["-b:v", &bitrate],
        };
        // NV12 is the layout every hardware encoder takes (Quick Sync takes no other).
        let pixels = if video == "libx264" {
            "yuv420p"
        } else {
            "nv12"
        };
        let mut cmd = Command::new(&ff.path);
        cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
            .arg(format!("{w}x{h}"))
            .arg("-framerate")
            .arg(fps.to_string())
            .args(["-i", "pipe:0", "-i"])
            .arg(ffmpeg_output(audio))
            .args(["-map", "0:v", "-map", "1:a", "-c:v", video])
            .args(&quality)
            .args(hardware.map_or(&[][..], crate::ffmpeg::hardware_only))
            .arg("-vf")
            .arg(format!(
                "scale=out_color_matrix=bt709:out_range=tv,format={pixels}"
            ))
            .args([
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-c:a",
                aac,
                "-b:a",
            ])
            .arg(format!("{}k", format.audio_bitrate))
            .arg("-ar")
            .arg(format.sample_rate.to_string())
            .args(["-movflags", "+faststart", "-f", "mp4"])
            // "file:" so FFmpeg never reads the name as an option or another protocol.
            .arg(ffmpeg_output(&tmp))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| IoError(format!("Couldn't start FFmpeg: {e}")))?;
        let mut stderr = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        let stdin = BufWriter::with_capacity(1 << 20, child.stdin.take().unwrap());
        Ok(VideoEncoder {
            child,
            stdin: Some(stdin),
            errors: Some(errors),
            tmp,
            path: path.to_path_buf(),
            frame_len: (w * h * 4) as usize,
            done: false,
        })
    }

    /// One frame: RGBA, top row first.
    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<(), IoError> {
        if rgba.len() != self.frame_len {
            return Err(IoError("A video frame was the wrong size.".into()));
        }
        let stdin = self.stdin.as_mut().expect("not finished");
        if stdin.write_all(rgba).is_err() {
            let msg = self.stop();
            return Err(IoError(format!("FFmpeg stopped unexpectedly: {msg}")));
        }
        Ok(())
    }

    /// Waits for FFmpeg; returns what it reported.
    fn stop(&mut self) -> String {
        if let Some(mut s) = self.stdin.take() {
            let _ = s.flush();
        }
        let _ = self.child.wait();
        self.errors
            .take()
            .and_then(|e| e.join().ok())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// Finishes the file and moves it into place.
    pub fn finish(mut self) -> Result<(), IoError> {
        let flushed = self.stdin.as_mut().map(|s| s.flush());
        drop(self.stdin.take());
        let status = self.child.wait()?;
        let msg = self.stop();
        if !status.success() || flushed.is_some_and(|f| f.is_err()) {
            return Err(IoError(format!("FFmpeg failed: {msg}")));
        }
        std::fs::rename(&self.tmp, &self.path)?;
        self.done = true;
        Ok(())
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        if !self.done {
            drop(self.stdin.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_frames_and_audio_when_ffmpeg_is_available() {
        let Some(ff) = crate::find_ffmpeg(None).filter(|f| f.h264_encoder.is_some()) else {
            eprintln!("FFmpeg with H.264 not found; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("dj-video-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One second of 440 Hz.
        let wav = dir.join("audio.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        for i in 0..48000 {
            let v = ((i as f32 * 440.0 / 48000.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
        let out = dir.join("video.mp4");
        let format = VideoFormat {
            width: 320,
            height: 180,
            fps: 25,
            sample_rate: 48000,
            audio_bitrate: 128,
            hardware: false,
        };
        let mut e =
            VideoEncoder::start(&out, &format, &wav, &ff, std::slice::from_ref(&wav)).unwrap();
        for i in 0..25u32 {
            let frame: Vec<u8> = (0..320 * 180)
                .flat_map(|p| [(p % 320) as u8, (i * 10) as u8, 128, 255])
                .collect();
            e.write_frame(&frame).unwrap();
        }
        assert!(e.write_frame(&[0; 4]).is_err());
        e.finish().unwrap();
        let len = std::fs::metadata(&out).unwrap().len();
        assert!(len > 1000, "{len} bytes");
        assert!(!dir.join("video.mp4.part").exists());

        // On the hardware encoder too, if this machine has one.
        if let Some(hw) = &ff.h264_hardware {
            let out = dir.join("hardware.mp4");
            let format = VideoFormat {
                hardware: true,
                ..format
            };
            let mut e =
                VideoEncoder::start(&out, &format, &wav, &ff, std::slice::from_ref(&wav)).unwrap();
            for i in 0..25u32 {
                let frame: Vec<u8> = (0..320 * 180)
                    .flat_map(|p| [(p % 320) as u8, (i * 10) as u8, 128, 255])
                    .collect();
                e.write_frame(&frame).unwrap();
            }
            e.finish().unwrap_or_else(|err| panic!("{hw}: {}", err.0));
            assert!(std::fs::metadata(&out).unwrap().len() > 1000);
        } else {
            eprintln!("No hardware H.264 encoder; skipped that part");
        }

        // Cancelled (dropped): nothing is left behind.
        let out2 = dir.join("cancelled.mp4");
        let e = VideoEncoder::start(&out2, &format, &wav, &ff, &[]).unwrap();
        drop(e);
        assert!(!out2.exists() && !dir.join("cancelled.mp4.part").exists());

        // Never over a source file.
        assert!(VideoEncoder::start(&wav, &format, &wav, &ff, std::slice::from_ref(&wav)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
