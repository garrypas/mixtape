//! File I/O: probing and decoding audio, tags and cover art, waveform summaries, BPM detection,
//! export encoding (audio and video), tracklists, project files and settings.
//!
//! Source audio files are only ever opened for reading.

mod bpm;
mod decode;
pub mod export;
mod ffmpeg;
mod project_file;
mod settings;
mod stream;
mod tags;
mod tracklist;
mod video;
mod waveform;

pub use decode::{Analysis, ProbeInfo, analyse, probe};
pub use export::{BitDepth, ExportFormat, ExportSettings, export};
pub use ffmpeg::{Ffmpeg, INSTALL_HELP as FFMPEG_INSTALL_HELP, find_ffmpeg};
pub use project_file::{PROJECT_EXTENSION, load_project, save_project};
pub use settings::{Settings, VideoPrefs};
pub use stream::StreamDecoder;
pub use tags::{Picture, Tags, read_tags};
pub use tracklist::{format_tracklist, track_name, tracklist_path, write_tracklist};
pub use video::{VideoEncoder, VideoFormat};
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
