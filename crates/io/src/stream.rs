//! Sequential decoding with sample-accurate seeking, for playback and export.

use std::path::Path;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::IoError;
use crate::decode::open;

/// Reads a file as interleaved f32 frames. The file is only opened for reading.
pub struct StreamDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    sample_rate: u32,
    channels: usize,
    buf: Vec<f32>,
    tmp: Vec<f32>,
    /// Frames of `buf` already read.
    used: usize,
    /// Frame the caller wants next, if the next decoded packet starts before it.
    target: Option<u64>,
    done: bool,
}

impl StreamDecoder {
    pub fn open(path: &Path) -> Result<Self, IoError> {
        let format = open(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| IoError("No audio track found.".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|c| c.audio())
            .ok_or_else(|| IoError("Unsupported audio codec.".into()))?;
        let sample_rate = params
            .sample_rate
            .ok_or_else(|| IoError("Unknown sample rate.".into()))?;
        let channels = params.channels.as_ref().map_or(2, |c| c.count()).max(1);
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())?;
        let (track_id, time_base) = (track.id, track.time_base);
        Ok(StreamDecoder {
            format,
            decoder,
            track_id,
            time_base,
            sample_rate,
            channels,
            buf: Vec::new(),
            tmp: Vec::new(),
            used: 0,
            target: None,
            done: false,
        })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn ts_to_frame(&self, ts: Timestamp) -> i64 {
        match self.time_base {
            Some(tb) => {
                (tb.calc_time_saturating(ts).as_secs_f64() * self.sample_rate as f64).round() as i64
            }
            None => ts.get(),
        }
    }

    /// Move to `frame`. Returns false if the position is past the end or the file can't seek.
    pub fn seek(&mut self, frame: u64) -> bool {
        self.buf.clear();
        self.used = 0;
        self.done = false;
        let secs = frame as f64 / self.sample_rate as f64;
        let Some(time) = Time::try_from_secs_f64(secs) else {
            return false;
        };
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        };
        match self.format.seek(SeekMode::Accurate, to) {
            Ok(_) => {
                self.decoder.reset();
                self.target = Some(frame);
                true
            }
            Err(_) => {
                self.done = true;
                false
            }
        }
    }

    /// Decode the next packet into `buf`. Returns false at the end.
    fn decode_next(&mut self) -> bool {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) | Err(_) => return false,
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let start = self.ts_to_frame(packet.pts);
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(Error::DecodeError(_)) => continue,
                Err(_) => return false,
            };
            decoded.copy_to_vec_interleaved(&mut self.tmp);
            let planes = decoded.num_planes().max(1);
            self.buf.clear();
            if planes == self.channels {
                std::mem::swap(&mut self.buf, &mut self.tmp);
            } else {
                for f in self.tmp.chunks_exact(planes) {
                    for c in 0..self.channels {
                        self.buf.push(f[c.min(planes - 1)]);
                    }
                }
            }
            self.used = 0;
            if let Some(target) = self.target {
                let frames = self.buf.len() / self.channels;
                let skip = target as i64 - start;
                if skip >= frames as i64 {
                    continue; // packet ends before the target
                }
                self.used = skip.max(0) as usize;
                self.target = None;
            }
            return true;
        }
    }

    /// Fill `out` with interleaved frames. Returns frames written; 0 at the end of the file.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let ch = self.channels;
        let want = out.len() / ch;
        let mut got = 0;
        while got < want && !self.done {
            let held = self.buf.len() / ch;
            if self.used >= held {
                if !self.decode_next() {
                    self.done = true;
                }
                continue;
            }
            let n = (want - got).min(held - self.used);
            out[got * ch..(got + n) * ch]
                .copy_from_slice(&self.buf[self.used * ch..(self.used + n) * ch]);
            self.used += n;
            got += n;
        }
        got
    }
}
