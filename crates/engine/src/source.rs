//! How the engine reads audio files. The engine doesn't decode files itself (that's the `io`
//! layer's job); the app hands it a [`SourceOpener`] that does.

use dj_core::Source;

/// A decoded audio stream, read sequentially, with seeking.
pub trait AudioSource: Send {
    /// Channels in the interleaved samples [`AudioSource::read`] returns.
    fn channels(&self) -> usize;
    /// Move to `frame` (at the file's own sample rate). Returns false if seeking failed.
    fn seek(&mut self, frame: u64) -> bool;
    /// Fill `buf` with interleaved frames. Returns the number of frames written; 0 means the end.
    fn read(&mut self, buf: &mut [f32]) -> usize;
}

/// Opens sources for playback and rendering. Called from the render thread.
pub trait SourceOpener: Send + Sync {
    /// `None` if the file is missing or unreadable: its clips play as silence.
    fn open(&self, source: &Source) -> Option<Box<dyn AudioSource>>;
}

/// Something that produces stereo frames at a fixed rate, from a fixed start point onwards.
pub(crate) trait Feed: Send {
    /// Append exactly `n` frames to `l` and `r` (silence once the source runs out).
    fn pull(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, n: usize);
}

/// Reads a source as stereo frames from `start` (which may be negative: silence comes first).
pub(crate) struct Reader {
    src: Option<Box<dyn AudioSource>>,
    channels: usize,
    zeros: u64,
    buf: Vec<f32>,
    /// Frames of `buf` already handed out, and frames it holds.
    used: usize,
    held: usize,
}

const READ_FRAMES: usize = 4096;

impl Reader {
    pub fn new(mut src: Option<Box<dyn AudioSource>>, start: i64) -> Self {
        if let Some(s) = &mut src
            && !s.seek(start.max(0) as u64)
        {
            src = None;
        }
        let channels = src.as_ref().map_or(2, |s| s.channels().max(1));
        Reader {
            src,
            channels,
            zeros: (-start).max(0) as u64,
            buf: vec![0.0; READ_FRAMES * channels],
            used: 0,
            held: 0,
        }
    }
}

impl Feed for Reader {
    fn pull(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, mut n: usize) {
        let z = (self.zeros.min(n as u64)) as usize;
        l.extend(std::iter::repeat_n(0.0, z));
        r.extend(std::iter::repeat_n(0.0, z));
        self.zeros -= z as u64;
        n -= z;
        while n > 0 {
            if self.used == self.held {
                let Some(src) = &mut self.src else { break };
                self.held = src.read(&mut self.buf);
                self.used = 0;
                if self.held == 0 {
                    self.src = None;
                    break;
                }
            }
            let take = n.min(self.held - self.used);
            let ch = self.channels;
            for f in self.buf[self.used * ch..(self.used + take) * ch].chunks_exact(ch) {
                let (a, b) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
                l.push(a);
                r.push(b);
            }
            self.used += take;
            n -= take;
        }
        l.extend(std::iter::repeat_n(0.0, n));
        r.extend(std::iter::repeat_n(0.0, n));
    }
}
