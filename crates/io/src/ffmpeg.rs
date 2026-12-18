//! Finding FFmpeg (optional) and the MP3/AAC/H.264 encoders it offers.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub struct Ffmpeg {
    pub path: PathBuf,
    pub version: String,
    pub mp3_encoder: Option<String>,
    pub aac_encoder: Option<String>,
    /// For MP4 video: the best-quality H.264 encoder (libx264 if there is one).
    pub h264_encoder: Option<String>,
    /// A hardware H.264 encoder that was tried and works on this machine (the Mac's media
    /// engine, or the graphics card's on Windows): far lighter on the CPU than libx264.
    pub h264_hardware: Option<String>,
}

/// Hardware H.264 encoders to try, best first.
const HARDWARE_H264: &[&str] = if cfg!(target_os = "macos") {
    &["h264_videotoolbox"]
} else if cfg!(windows) {
    &["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"]
} else {
    &[]
};

/// Options that make `encoder` run on the hardware, or fail if it can't.
pub(crate) fn hardware_only(encoder: &str) -> &'static [&'static str] {
    match encoder {
        "h264_videotoolbox" => &["-allow_sw", "0"],
        "h264_mf" => &["-hw_encoding", "1"],
        _ => &[],
    }
}

/// How to get FFmpeg, shown when it's missing.
pub const INSTALL_HELP: &str = if cfg!(target_os = "macos") {
    "MP3, M4A and MP4 export need FFmpeg. Install it with Homebrew (brew install ffmpeg), or download it from ffmpeg.org, then restart the app or set its location in Settings."
} else {
    "MP3, M4A and MP4 export need FFmpeg. Install it with winget (winget install ffmpeg) or download it from ffmpeg.org, then restart the app or set its location in Settings."
};

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Use `configured` if set, else look on the PATH (and the usual install folders, which
/// apps started from the Finder don't have on their PATH).
pub fn find_ffmpeg(configured: Option<&Path>) -> Option<Ffmpeg> {
    if let Some(p) = configured {
        return check(p);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
    }
    // Only absolute folders: a relative PATH entry (e.g. ".") would run whatever "ffmpeg" is
    // in the current folder.
    dirs.iter()
        .filter(|d| d.is_absolute())
        .map(|d| d.join(exe_name()))
        .filter(|p| p.is_file())
        .find_map(|p| check(&p))
}

fn run(path: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(path);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn check(path: &Path) -> Option<Ffmpeg> {
    let version = run(path, &["-hide_banner", "-version"])?;
    let version = version.lines().next().unwrap_or("ffmpeg").to_string();
    let encoders = run(path, &["-hide_banner", "-encoders"]).unwrap_or_default();
    let has = |name: &str| {
        encoders
            .lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name))
    };
    let mp3_encoder = ["libmp3lame", "libshine"]
        .into_iter()
        .find(|e| has(e))
        .map(String::from);
    let aac_encoder = ["libfdk_aac", "aac_at", "aac"]
        .into_iter()
        .find(|e| has(e))
        .map(String::from);
    // libx264 makes the best pictures; otherwise the system's own encoder.
    let h264_encoder = ["libx264", "h264_videotoolbox", "h264_mf"]
        .into_iter()
        .find(|e| has(e))
        .map(String::from);
    let h264_hardware = hardware_h264(path, &has);
    Some(Ffmpeg {
        path: path.to_path_buf(),
        version,
        mp3_encoder,
        aac_encoder,
        h264_encoder,
        h264_hardware,
    })
}

/// The first hardware H.264 encoder that can encode a test picture. An encoder being listed
/// doesn't mean it works (e.g. NVENC without an NVIDIA card), so each is tried, all at once.
fn hardware_h264(path: &Path, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let tries: Vec<_> = HARDWARE_H264
        .iter()
        .copied()
        .filter(|e| has(e))
        .map(|e| {
            let path = path.to_path_buf();
            let handle = std::thread::spawn(move || {
                let mut args = vec![
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=black:s=640x360:r=30",
                    "-frames:v",
                    "3",
                    "-pix_fmt",
                    "nv12",
                    "-c:v",
                    e,
                ];
                args.extend_from_slice(hardware_only(e));
                args.extend_from_slice(&["-f", "null", "-"]);
                run(&path, &args).is_some()
            });
            (e, handle)
        })
        .collect();
    tries
        .into_iter()
        .map(|(e, h)| (e, h.join().unwrap_or(false)))
        .collect::<Vec<_>>()
        .into_iter()
        .find(|&(_, ok)| ok)
        .map(|(e, _)| e.to_string())
}
