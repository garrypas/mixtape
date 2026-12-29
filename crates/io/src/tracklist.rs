//! The tracklist written beside an export: one line per song, "MM:SS - Artist - Title", ready
//! to paste into a YouTube description (which turns the times into chapters).

use std::path::{Path, PathBuf};

use crate::IoError;
use crate::export::refuse_sources;

/// Longest name written on one line (characters).
const MAX_NAME_CHARS: usize = 300;

/// Where the tracklist for an export at `export` goes: beside it, "<name> tracklist.txt".
pub fn tracklist_path(export: &Path) -> PathBuf {
    let stem = export
        .file_stem()
        .map_or_else(|| "mix".into(), |s| s.to_string_lossy().into_owned());
    export.with_file_name(format!("{stem} tracklist.txt"))
}

/// "Artist - Title", or the title alone.
pub fn track_name(artist: Option<&str>, title: &str) -> String {
    match artist.filter(|a| !a.trim().is_empty()) {
        Some(a) => format!("{} - {}", a.trim(), title.trim()),
        None => title.trim().to_string(),
    }
}

/// A time for the tracklist: "MM:SS", or "H:MM:SS" in a mix an hour or longer (`long`).
fn timestamp(secs: f64, long: bool) -> String {
    let s = secs.max(0.0).floor() as u64;
    if long {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// The tracklist's text: each entry is seconds from the start of the export and a name.
/// `length` is the export's length, which decides the time format.
pub fn format_tracklist(entries: &[(f64, String)], length: f64) -> String {
    let long = length >= 3600.0;
    let mut out = String::new();
    for (at, name) in entries {
        // One line each, whatever the name holds (file names can hold newlines).
        let name: String = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_NAME_CHARS)
            .collect();
        out.push_str(&timestamp(*at, long));
        out.push_str(" - ");
        out.push_str(name.trim());
        out.push('\n');
    }
    out
}

/// Writes `text` to `path` (through a temporary file, so it's never half written). Refuses to
/// write over any of `protected` (the project's source files).
pub fn write_tracklist(path: &Path, text: &str, protected: &[PathBuf]) -> Result<(), IoError> {
    refuse_sources(path, protected)?;
    let tmp = path.with_extension("txt.part");
    let result = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_lines_for_youtube() {
        let entries = vec![
            (0.0, track_name(Some("Timo Maas & Gary D."), "Die Herdplatte 100°")),
            (355.4, track_name(Some("Indris"), "People Of The World")),
            (530.0, track_name(None, "Believer")),
        ];
        assert_eq!(
            format_tracklist(&entries, 900.0),
            "00:00 - Timo Maas & Gary D. - Die Herdplatte 100°\n\
             05:55 - Indris - People Of The World\n\
             08:50 - Believer\n"
        );
    }

    #[test]
    fn long_mixes_show_hours_and_names_stay_on_one_line() {
        let entries = vec![(0.0, "A".into()), (3725.0, "B\nC\r\n".into())];
        assert_eq!(
            format_tracklist(&entries, 4000.0),
            "0:00:00 - A\n1:02:05 - B C\n"
        );
    }

    #[test]
    fn path_is_beside_the_export() {
        assert_eq!(
            tracklist_path(Path::new("/x/My Mix.mp4")),
            Path::new("/x/My Mix tracklist.txt")
        );
    }

    #[test]
    fn writes_and_refuses_sources() {
        let dir = std::env::temp_dir().join(format!("mixtape-tl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.txt");
        write_tracklist(&path, "00:00 - A\n", &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "00:00 - A\n");
        assert!(write_tracklist(&path, "x", std::slice::from_ref(&path)).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "00:00 - A\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
