//! Reading audio files: probing, decoding, waveform summaries and BPM detection.
//!
//! Files are only ever opened for reading.

mod bpm;
mod decode;
mod waveform;

pub use decode::{Analysis, ProbeInfo, analyse, probe};
pub use waveform::{Bin, Waveform};

/// File extensions accepted for import.
pub const INPUT_EXTENSIONS: [&str; 6] = ["mp3", "flac", "wav", "aif", "aiff", "m4a"];

pub fn is_supported(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| INPUT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Debug)]
pub struct IoError(pub String);

impl std::fmt::Display for IoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IoError {}

impl From<std::io::Error> for IoError {
    fn from(e: std::io::Error) -> Self {
        IoError(e.to_string())
    }
}

impl From<symphonia::core::errors::Error> for IoError {
    fn from(e: symphonia::core::errors::Error) -> Self {
        IoError(e.to_string())
    }
}
