//! Project save/load, as JSON. Source files are referenced by path, never copied.

use std::path::{Path, PathBuf};

use dj_core::{Project, Source};
use serde::{Deserialize, Serialize};

use crate::IoError;

/// File extension for project files.
pub const PROJECT_EXTENSION: &str = "djmix";
const FORMAT: &str = "dj-mix-project";
const VERSION: u32 = 1;
/// Largest project file opened. Real ones are well under this, even with plugin settings.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct SourceEntry {
    #[serde(flatten)]
    source: Source,
    /// Path relative to the project file, used if the absolute path no longer exists
    /// (e.g. the project and its music were moved together).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relative_path: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: String,
    version: u32,
    sources: Vec<SourceEntry>,
    project: Project,
}

/// Save to `path`, replacing it safely (written to a temporary file, then renamed).
pub fn save_project<'a>(
    path: &Path,
    project: &Project,
    sources: impl IntoIterator<Item = &'a Source>,
) -> Result<(), IoError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let file = ProjectFile {
        format: FORMAT.into(),
        version: VERSION,
        sources: sources
            .into_iter()
            .map(|s| SourceEntry {
                source: s.clone(),
                relative_path: relative_to(&s.path, dir),
            })
            .collect(),
        project: project.clone(),
    };
    let json = serde_json::to_vec_pretty(&file).map_err(|e| IoError(e.to_string()))?;
    let tmp = path.with_extension(format!("{PROJECT_EXTENSION}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Load a project. Source paths are made absolute; a source whose path doesn't exist but which
/// is found at the same place relative to the project file is pointed there instead.
pub fn load_project(path: &Path) -> Result<(Project, Vec<Source>), IoError> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(IoError("This project file is too large to open.".into()));
    }
    let bytes = std::fs::read(path)?;
    let file: ProjectFile = serde_json::from_slice(&bytes)
        .map_err(|e| IoError(format!("This isn't a readable project file ({e}).")))?;
    if file.format != FORMAT {
        return Err(IoError("This isn't a Mixtape project file.".into()));
    }
    if file.version > VERSION {
        return Err(IoError(
            "This project was saved by a newer version of the app.".into(),
        ));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let sources = file
        .sources
        .into_iter()
        .map(|e| {
            let mut s = e.source;
            if !s.path.exists()
                && let Some(rel) = e.relative_path
            {
                let p = dir.join(rel);
                if p.exists() {
                    s.path = p;
                }
            }
            s
        })
        .collect();
    let mut project = file.project;
    project
        .validate(&sources)
        .map_err(|e| IoError(format!("This project file can't be opened: {e}.")))?;
    project.normalise();
    Ok((project, sources))
}

/// `path` relative to `dir`, if `path` is inside `dir` or a folder near it.
fn relative_to(path: &Path, dir: &Path) -> Option<PathBuf> {
    let (p, d): (Vec<_>, Vec<_>) = (path.components().collect(), dir.components().collect());
    let common = p.iter().zip(&d).take_while(|(a, b)| a == b).count();
    if common == 0 || d.len() - common > 3 {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in common..d.len() {
        out.push("..");
    }
    for c in &p[common..] {
        out.push(c);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dj_core::{Editor, LaneRef};

    #[test]
    fn round_trips() {
        let dir = std::env::temp_dir().join(format!("dj-proj-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut e = Editor::new();
        let s = e.add_source(dir.join("music/a.flac"), 12.5, 44100, 2);
        e.set_detected_bpm(s, Some(124.0));
        let c = e.add_clip(1, s, 3.0).unwrap();
        e.set_bpm_override(c, Some(62.0)).unwrap();
        e.set_lane_point(LaneRef::Crossfader, 4.0, 0.25);
        e.set_lane_open(LaneRef::ColorFx, true);
        e.set_lane_height(LaneRef::ColorFx, 120.0);
        let path = dir.join("mix.djmix");
        save_project(&path, e.project(), e.sources().values()).unwrap();
        let (p, src) = load_project(&path).unwrap();
        assert_eq!(&p, e.project());
        assert_eq!(src, e.sources().values().cloned().collect::<Vec<_>>());
        assert_eq!(
            relative_to(&dir.join("music/a.flac"), &dir),
            Some(PathBuf::from("music/a.flac"))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A crafted or hand-edited project can't crash the app or reach playback with
    /// nonsense values.
    #[test]
    fn untrusted_values_are_refused_or_fixed() {
        let dir = std::env::temp_dir().join(format!("dj-proj-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut e = Editor::new();
        let s = e.add_source(dir.join("a.flac"), 60.0, 44100, 2);
        e.add_clip(0, s, 0.0).unwrap();
        let path = dir.join("mix.djmix");
        save_project(&path, e.project(), e.sources().values()).unwrap();
        let good: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let load = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut v = good.clone();
            edit(&mut v);
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
            load_project(&path)
        };
        // A lane range with min > max (which would make clamping panic) is replaced.
        let (p, _) = load(&|v| {
            v["project"]["crossfader"]["range"]["min"] = 5.0.into();
            v["project"]["crossfader"]["range"]["max"] = (-5.0).into();
        })
        .unwrap();
        assert_eq!(p.crossfader.range, dj_core::LaneRange::CROSSFADER);
        assert_eq!(p.crossfader.range.clamp(0.3), 0.3);
        // Out-of-range values are refused.
        fn clip(v: &mut serde_json::Value) -> &mut serde_json::Value {
            &mut v["project"]["tracks"][0]["clips"][0]
        }
        assert!(load(&|v| v["sources"][0]["sample_rate"] = 0.into()).is_err());
        assert!(load(&|v| clip(v)["target_bpm"] = 1e300.into()).is_err());
        assert!(load(&|v| clip(v)["source_end"] = (-1.0).into()).is_err());
        assert!(load(&|v| clip(v)["source"] = 999.into()).is_err());
        assert!(load(&|_| ()).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
