//! The "Export tracklist" option: a text file beside the export listing when each song comes
//! in, for a YouTube description.

use std::path::{Path, PathBuf};

use dj_core::Source;
use dj_io::Tags;

use crate::App;

/// A song's artist and title: its tags, else its file name ("Artist - Title" is split).
pub(crate) fn song_names(source: &Source, tags: &Tags) -> (Option<String>, String) {
    let (mut artist, mut title) = (tags.artist.clone(), tags.title.clone());
    if title.is_none() {
        match source.name.split_once(" - ") {
            Some((a, t)) if artist.is_none() && !a.trim().is_empty() && !t.trim().is_empty() => {
                artist = Some(a.trim().to_string());
                title = Some(t.trim().to_string());
            }
            _ => title = Some(source.name.clone()),
        }
    }
    (artist, title.unwrap_or_default())
}

/// A tracklist to write once the export is done (reading tags is left to the export thread).
pub struct Tracklist {
    pub path: PathBuf,
    /// When each song comes in (seconds into the export), and its file.
    songs: Vec<(f64, Source)>,
    length: f64,
}

impl Tracklist {
    pub fn write(&self, protected: &[PathBuf]) -> Result<(), String> {
        let entries: Vec<(f64, String)> = self
            .songs
            .iter()
            .map(|(at, source)| {
                let (artist, title) = song_names(source, &dj_io::read_tags(&source.path));
                (*at, dj_io::track_name(artist.as_deref(), &title))
            })
            .collect();
        let text = dj_io::format_tracklist(&entries, self.length);
        dj_io::write_tracklist(&self.path, &text, protected).map_err(|e| {
            format!(
                "the mix was exported, but its tracklist couldn't be written: {}",
                e.0
            )
        })
    }
}

impl App {
    /// The tracklist for an export to `export` of `from`..`to` (timeline seconds).
    pub(crate) fn tracklist(&self, export: &Path, from: f64, to: f64) -> Tracklist {
        let sources = self.editor.sources();
        let songs = dj_video::songs(self.editor.project(), sources);
        let cues = dj_video::cues(&songs, &dj_video::Faders::of(self.editor.project()));
        Tracklist {
            path: dj_io::tracklist_path(export),
            songs: dj_video::chapter_times(&songs, &cues, from, to)
                .into_iter()
                .map(|(i, at)| (at, sources[&songs[i].source].clone()))
                .collect(),
            length: to - from,
        }
    }
}
