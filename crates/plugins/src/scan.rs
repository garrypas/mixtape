//! Finding installed effect plugins.
//!
//! VST3 bundles have to be loaded to see what's in them, and a broken plugin can crash while
//! loading, so each bundle is opened in a child process (the app run with `--scan-vst3`). The
//! results are cached by bundle and modification time, so only new or updated bundles are
//! opened again. Audio Units are listed by the system without loading them.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use dj_core::PluginRef;
use serde::{Deserialize, Serialize};

/// An installed effect plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub plugin: PluginRef,
    /// The VST3 bundle (empty for Audio Units, which the system finds).
    #[serde(default)]
    pub path: PathBuf,
    /// The plugin's own category, e.g. "Fx|Dynamics" (VST3); empty for Audio Units.
    #[serde(default)]
    pub category: String,
}

/// The argument that makes the app scan one VST3 bundle and exit.
pub const SCAN_ARG: &str = "--scan-vst3";
/// Marks the scan result line in the child's output (plugins may print their own lines).
const RESULT_PREFIX: &str = "MIXTAPE-SCAN ";
/// A bundle that takes longer than this to open is skipped.
const SCAN_TIMEOUT: Duration = Duration::from_secs(60);
const PARALLEL_SCANS: usize = 4;

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    bundles: Vec<CachedBundle>,
}

#[derive(Serialize, Deserialize)]
struct CachedBundle {
    path: PathBuf,
    modified: Option<SystemTime>,
    plugins: Vec<PluginInfo>,
}

fn cache_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Mixtape").join("plugins.json"))
}

fn read_cache() -> Cache {
    cache_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_cache(cache: &Cache) {
    let Some(path) = cache_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(cache) {
        let _ = std::fs::write(path, json);
    }
}

/// Plugins found by the last scan (VST3, from the cache) plus the system's Audio Units. Fast:
/// nothing is loaded.
pub fn cached_plugins() -> Vec<PluginInfo> {
    let mut all: Vec<PluginInfo> = read_cache()
        .bundles
        .into_iter()
        .filter(|b| b.path.exists())
        .flat_map(|b| b.plugins)
        .collect();
    all.extend(audio_units());
    sort(&mut all);
    all
}

fn sort(all: &mut [PluginInfo]) {
    all.sort_by_cached_key(|i| {
        (
            i.plugin.vendor.to_lowercase(),
            i.plugin.name.to_lowercase(),
            i.plugin.format.label(),
        )
    });
}

/// Folders VST3 plugins are installed in.
fn vst3_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/Library/Audio/Plug-Ins/VST3"));
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join("Library/Audio/Plug-Ins/VST3"));
        }
    }
    #[cfg(windows)]
    {
        let common = std::env::var_os("CommonProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Common Files"));
        dirs.push(common.join("VST3"));
        if let Some(local) = dirs::data_local_dir() {
            dirs.push(local.join("Programs").join("Common").join("VST3"));
        }
    }
    dirs
}

/// Every `.vst3` bundle (or, on Windows, single-file plugin) under the VST3 folders.
fn vst3_bundles() -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            let is_vst3 = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("vst3"));
            if is_vst3 {
                out.push(path);
            } else if depth < 4 && path.is_dir() {
                walk(&path, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in vst3_dirs() {
        walk(&d, 0, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Look for installed effect plugins (slow: run it on a background thread). `scanner` is the
/// app's own executable, which opens each new or changed VST3 bundle (every bundle with
/// `all`, to retry ones that failed) in a child process. `progress` is told which bundle is
/// being opened. Updates the cache.
pub fn scan(scanner: &Path, all: bool, progress: &(dyn Fn(&str) + Sync)) -> Vec<PluginInfo> {
    let old = if all { Cache::default() } else { read_cache() };
    let bundles = vst3_bundles();
    let results = Mutex::new(Vec::new());
    let todo = Mutex::new(Vec::new());
    for path in bundles {
        let m = modified(&path);
        match old
            .bundles
            .iter()
            .find(|b| b.path == path && b.modified == m)
        {
            Some(b) => results.lock().unwrap().push(CachedBundle {
                path,
                modified: m,
                plugins: b.plugins.clone(),
            }),
            None => todo.lock().unwrap().push((path, m)),
        }
    }
    std::thread::scope(|s| {
        for _ in 0..PARALLEL_SCANS {
            s.spawn(|| {
                loop {
                    let Some((path, m)) = todo.lock().unwrap().pop() else {
                        break;
                    };
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    progress(&name);
                    let plugins = scan_in_child(scanner, &path).unwrap_or_else(|e| {
                        eprintln!("Skipping {}: {e}", path.display());
                        Vec::new()
                    });
                    results.lock().unwrap().push(CachedBundle {
                        path,
                        modified: m,
                        plugins,
                    });
                }
            });
        }
    });
    let mut cache = Cache {
        bundles: results.into_inner().unwrap(),
    };
    cache.bundles.sort_by(|a, b| a.path.cmp(&b.path));
    write_cache(&cache);
    let mut all: Vec<PluginInfo> = cache.bundles.into_iter().flat_map(|b| b.plugins).collect();
    all.extend(audio_units());
    sort(&mut all);
    all
}

fn scan_in_child(scanner: &Path, bundle: &Path) -> Result<Vec<PluginInfo>, String> {
    let mut child = Command::new(scanner)
        .arg(SCAN_ARG)
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > SCAN_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let text = reader.join().unwrap_or_default();
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix(RESULT_PREFIX))
        .ok_or("crashed or isn't a VST3 plugin")?;
    serde_json::from_str(line).map_err(|e| e.to_string())
}

/// In the child process: open one VST3 bundle, print its effect plugins and return. Call it
/// first thing in `main` when the arguments are [`SCAN_ARG`] and a path.
pub fn scan_child_main(args: &[std::ffi::OsString]) -> bool {
    let [flag, path] = args else { return false };
    if flag != SCAN_ARG {
        return false;
    }
    let path = Path::new(path);
    let found = crate::vst3::scan_bundle(path).unwrap_or_default();
    if let Ok(json) = serde_json::to_string(&found) {
        println!("{RESULT_PREFIX}{json}");
    }
    true
}

#[cfg(target_os = "macos")]
fn audio_units() -> Vec<PluginInfo> {
    crate::au::list()
}

#[cfg(not(target_os = "macos"))]
fn audio_units() -> Vec<PluginInfo> {
    Vec::new()
}
