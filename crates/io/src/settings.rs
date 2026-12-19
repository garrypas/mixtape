//! App preferences, stored as JSON in the user's config folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use dj_core::EqSettings;

use crate::export::ExportSettings;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// FFmpeg to use instead of searching the PATH.
    pub ffmpeg_path: Option<PathBuf>,
    pub export: ExportSettings,
    /// Picture size and frame rate for MP4 (music video) export.
    pub video: VideoPrefs,
    /// EQ tuning for both EQ modes (application-wide, not saved in projects).
    pub eq: EqSettings,
    /// Projects opened or saved most recently, newest first (File → Open Recent).
    pub recent: Vec<PathBuf>,
}

/// How many projects File → Open Recent remembers.
pub const MAX_RECENT: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPrefs {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Use the hardware H.264 encoder, if there is one (quieter); else libx264 (best quality).
    pub hardware: bool,
    /// Which batch of visual effects to use ("rave", "club", "nature" or "rock").
    pub effects: String,
}

impl Default for VideoPrefs {
    fn default() -> Self {
        VideoPrefs {
            width: 1920,
            height: 1080,
            fps: 30,
            hardware: true,
            effects: "rave".into(),
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Mixtape").join("settings.json"))
}

/// Where settings lived before the app was renamed from "DJ Mix"; read if there are none yet.
fn old_settings_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("DJ Mix").join("settings.json"))
}

impl Settings {
    pub fn load() -> Settings {
        settings_path()
            .and_then(|p| std::fs::read(p).ok())
            .or_else(|| old_settings_path().and_then(|p| std::fs::read(p).ok()))
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .map(|mut s| {
                s.eq = s.eq.normalised();
                s.recent.truncate(MAX_RECENT);
                s
            })
            .unwrap_or_default()
    }

    /// Put `path` at the top of the recent projects.
    pub fn add_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(MAX_RECENT);
    }

    /// Forget `path` (e.g. it can no longer be opened).
    pub fn remove_recent(&mut self, path: &std::path::Path) {
        self.recent.retain(|p| p != path);
    }

    pub fn save(&self) {
        let Some(p) = settings_path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(p, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_projects_newest_first_without_duplicates() {
        let mut s = Settings::default();
        for i in 0..(MAX_RECENT + 3) {
            s.add_recent(PathBuf::from(format!("/p/{i}.djmix")));
        }
        assert_eq!(s.recent.len(), MAX_RECENT);
        s.add_recent(PathBuf::from("/p/5.djmix"));
        assert_eq!(s.recent[0], PathBuf::from("/p/5.djmix"));
        assert_eq!(
            s.recent.iter().filter(|p| p.ends_with("5.djmix")).count(),
            1
        );
        s.remove_recent(std::path::Path::new("/p/5.djmix"));
        assert!(!s.recent.iter().any(|p| p.ends_with("5.djmix")));
    }
}
