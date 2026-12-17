//! Export encoding. WAV, AIFF and FLAC are encoded natively; MP3 and M4A go through FFmpeg.
//!
//! The mix is pulled from a callback as interleaved stereo f32 frames at the export rate.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::IoError;
use crate::ffmpeg::Ffmpeg;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Flac,
    Wav,
    Aiff,
    Mp3,
    M4a,
    /// A music video: the mix with visual effects (see `dj-video`), H.264 and AAC.
    Mp4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitDepth {
    I16,
    I24,
    I32,
    F32,
}

impl BitDepth {
    pub fn label(self) -> &'static str {
        match self {
            BitDepth::I16 => "16-bit",
            BitDepth::I24 => "24-bit",
            BitDepth::I32 => "32-bit",
            BitDepth::F32 => "32-bit float",
        }
    }

    fn bits(self) -> u16 {
        match self {
            BitDepth::I16 => 16,
            BitDepth::I24 => 24,
            BitDepth::I32 | BitDepth::F32 => 32,
        }
    }
}

const NATIVE_RATES: [u32; 11] = [
    8000, 11025, 16000, 22050, 32000, 44100, 48000, 88200, 96000, 176400, 192000,
];
const MP3_RATES: [u32; 9] = [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];
const AAC_RATES: [u32; 12] = [
    8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000,
];
const MP3_BITRATES: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const AAC_BITRATES: [u32; 9] = [64, 96, 128, 160, 192, 224, 256, 288, 320];

impl ExportFormat {
    pub const ALL: [ExportFormat; 6] = [
        ExportFormat::Flac,
        ExportFormat::Wav,
        ExportFormat::Aiff,
        ExportFormat::Mp3,
        ExportFormat::M4a,
        ExportFormat::Mp4,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Flac => "FLAC",
            ExportFormat::Wav => "WAV",
            ExportFormat::Aiff => "AIFF",
            ExportFormat::Mp3 => "MP3",
            ExportFormat::M4a => "M4A (AAC)",
            ExportFormat::Mp4 => "MP4 video",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Flac => "flac",
            ExportFormat::Wav => "wav",
            ExportFormat::Aiff => "aiff",
            ExportFormat::Mp3 => "mp3",
            ExportFormat::M4a => "m4a",
            ExportFormat::Mp4 => "mp4",
        }
    }

    pub fn needs_ffmpeg(self) -> bool {
        matches!(
            self,
            ExportFormat::Mp3 | ExportFormat::M4a | ExportFormat::Mp4
        )
    }

    /// A video: exported with [`crate::VideoEncoder`], not [`export`].
    pub fn is_video(self) -> bool {
        self == ExportFormat::Mp4
    }

    /// Whether this format can be exported with the FFmpeg found (if any).
    pub fn available(self, ffmpeg: Option<&Ffmpeg>) -> bool {
        match self {
            ExportFormat::Mp3 => ffmpeg.is_some_and(|f| f.mp3_encoder.is_some()),
            ExportFormat::M4a => ffmpeg.is_some_and(|f| f.aac_encoder.is_some()),
            ExportFormat::Mp4 => {
                ffmpeg.is_some_and(|f| f.aac_encoder.is_some() && f.h264_encoder.is_some())
            }
            _ => true,
        }
    }

    pub fn sample_rates(self) -> &'static [u32] {
        match self {
            ExportFormat::Mp3 => &MP3_RATES,
            ExportFormat::M4a | ExportFormat::Mp4 => &AAC_RATES,
            _ => &NATIVE_RATES,
        }
    }

    pub fn bit_depths(self) -> &'static [BitDepth] {
        match self {
            ExportFormat::Flac => &[BitDepth::I16, BitDepth::I24],
            ExportFormat::Wav => &[BitDepth::I16, BitDepth::I24, BitDepth::I32, BitDepth::F32],
            ExportFormat::Aiff => &[BitDepth::I16, BitDepth::I24, BitDepth::I32],
            ExportFormat::Mp3 | ExportFormat::M4a | ExportFormat::Mp4 => &[],
        }
    }

    /// Bitrates in kbit/s, for lossy formats at a given sample rate.
    pub fn bitrates(self, sample_rate: u32) -> &'static [u32] {
        match self {
            // MPEG-2/2.5 layer III (below 32 kHz) tops out at 160 kbit/s.
            ExportFormat::Mp3 if sample_rate < 32000 => &MP3_BITRATES[..10],
            ExportFormat::Mp3 => &MP3_BITRATES,
            ExportFormat::M4a | ExportFormat::Mp4 => &AAC_BITRATES,
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub sample_rate: u32,
    pub bit_depth: BitDepth,
    /// kbit/s, for MP3 and M4A.
    pub bitrate: u32,
}

impl Default for ExportSettings {
    fn default() -> Self {
        ExportSettings {
            format: ExportFormat::Flac,
            sample_rate: 44100,
            bit_depth: BitDepth::I24,
            bitrate: 320,
        }
    }
}

impl ExportSettings {
    /// Make every field valid for the chosen format.
    pub fn normalise(&mut self) {
        let rates = self.format.sample_rates();
        if !rates.contains(&self.sample_rate) {
            self.sample_rate = if rates.contains(&44100) {
                44100
            } else {
                rates[rates.len() - 1]
            };
        }
        let depths = self.format.bit_depths();
        if !depths.is_empty() && !depths.contains(&self.bit_depth) {
            self.bit_depth = depths[depths.len() - 1];
        }
        let rates = self.format.bitrates(self.sample_rate);
        if !rates.is_empty() && !rates.contains(&self.bitrate) {
            self.bitrate = rates[rates.len() - 1];
        }
    }
}

/// Pulls interleaved stereo frames into the buffer. Returns frames written (0 = finished),
/// or `Err` to cancel.
pub type Pull<'a> = dyn FnMut(&mut [f32]) -> Result<usize, String> + 'a;

const CHUNK: usize = 4096;

/// Encode the mix to `path`. Writes to a temporary file first, so a cancelled or failed export
/// leaves nothing behind. Refuses to write over any of `protected` (the project's source files).
pub fn export(
    path: &Path,
    settings: &ExportSettings,
    ffmpeg: Option<&Ffmpeg>,
    protected: &[PathBuf],
    pull: &mut Pull,
) -> Result<(), IoError> {
    refuse_sources(path, protected)?;
    let tmp = path.with_extension(format!("{}.part", settings.format.extension()));
    let result = match settings.format {
        ExportFormat::Wav => write_wav(&tmp, settings, pull),
        ExportFormat::Aiff => write_aiff(&tmp, settings, pull),
        ExportFormat::Flac => write_flac(&tmp, settings, pull),
        ExportFormat::Mp3 | ExportFormat::M4a => {
            let f = ffmpeg.ok_or_else(|| IoError("FFmpeg isn't available.".into()))?;
            write_ffmpeg(&tmp, settings, f, pull)
        }
        ExportFormat::Mp4 => Err(IoError("Videos are exported with VideoEncoder.".into())),
    };
    match result {
        Ok(()) => {
            std::fs::rename(&tmp, path)?;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Refuses to write over any of `protected` (the project's source files).
pub(crate) fn refuse_sources(path: &Path, protected: &[PathBuf]) -> Result<(), IoError> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let target = canon(path);
    if protected.iter().any(|p| canon(p) == target) {
        return Err(IoError(
            "That file is one of the mix's source files. Source files are never overwritten: choose another name.".into(),
        ));
    }
    Ok(())
}

/// Converts float samples to integers with TPDF dither.
struct Quantiser {
    scale: f64,
    max: i64,
    rng: u64,
}

impl Quantiser {
    fn new(bits: u16) -> Self {
        Quantiser {
            scale: (1i64 << (bits - 1)) as f64,
            max: (1i64 << (bits - 1)) - 1,
            rng: 0x2545_F491_4F6C_DD1D,
        }
    }

    fn rand(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn q(&mut self, x: f32) -> i32 {
        let dither = self.rand() - self.rand();
        let v = (x as f64 * self.scale + dither).round() as i64;
        v.clamp(-self.max - 1, self.max) as i32
    }
}

fn pull_all(
    pull: &mut Pull,
    mut each: impl FnMut(&[f32]) -> Result<(), IoError>,
) -> Result<(), IoError> {
    let mut buf = vec![0.0f32; CHUNK * 2];
    loop {
        let n = pull(&mut buf).map_err(IoError)?;
        if n == 0 {
            return Ok(());
        }
        each(&buf[..n * 2])?;
    }
}

fn write_wav(path: &Path, s: &ExportSettings, pull: &mut Pull) -> Result<(), IoError> {
    let float = s.bit_depth == BitDepth::F32;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: s.sample_rate,
        bits_per_sample: s.bit_depth.bits(),
        sample_format: if float {
            hound::SampleFormat::Float
        } else {
            hound::SampleFormat::Int
        },
    };
    let err = |e: hound::Error| IoError(e.to_string());
    let mut w = hound::WavWriter::create(path, spec).map_err(err)?;
    let mut q = Quantiser::new(s.bit_depth.bits());
    pull_all(pull, |samples| {
        for &x in samples {
            if float {
                w.write_sample(x).map_err(err)?;
            } else {
                w.write_sample(q.q(x)).map_err(err)?;
            }
        }
        Ok(())
    })?;
    w.finalize().map_err(err)
}

/// 80-bit IEEE extended, as AIFF stores the sample rate.
fn extended(v: u32) -> [u8; 10] {
    let mut out = [0u8; 10];
    if v == 0 {
        return out;
    }
    let mut m = v as u64;
    let mut exp: u16 = 16383 + 63;
    while m & (1 << 63) == 0 {
        m <<= 1;
        exp -= 1;
    }
    out[..2].copy_from_slice(&exp.to_be_bytes());
    out[2..].copy_from_slice(&m.to_be_bytes());
    out
}

fn write_aiff(path: &Path, s: &ExportSettings, pull: &mut Pull) -> Result<(), IoError> {
    let bits = s.bit_depth.bits();
    let bytes = (bits / 8) as usize;
    let mut f = BufWriter::new(File::create(path)?);
    // Header with sizes patched at the end.
    f.write_all(b"FORM\0\0\0\0AIFFCOMM")?;
    f.write_all(&18u32.to_be_bytes())?;
    f.write_all(&2u16.to_be_bytes())?;
    f.write_all(&0u32.to_be_bytes())?; // frames, patched
    f.write_all(&bits.to_be_bytes())?;
    f.write_all(&extended(s.sample_rate))?;
    f.write_all(b"SSND\0\0\0\0")?;
    f.write_all(&[0u8; 8])?; // offset, block size
    let mut q = Quantiser::new(bits);
    let mut frames: u64 = 0;
    pull_all(pull, |samples| {
        for &x in samples {
            let v = q.q(x).to_be_bytes();
            f.write_all(&v[4 - bytes..])?;
        }
        frames += samples.len() as u64 / 2;
        Ok(())
    })?;
    let data = frames * 2 * bytes as u64;
    if data > u32::MAX as u64 - 64 {
        return Err(IoError(
            "The mix is too long for an AIFF file. Use FLAC instead.".into(),
        ));
    }
    let mut f = f.into_inner().map_err(|e| IoError(e.to_string()))?;
    if data % 2 == 1 {
        f.write_all(&[0])?;
    }
    // Everything after the FORM chunk header: "AIFF", COMM (8 + 18), SSND (8 + 8 + data).
    let form = 4 + (8 + 18) + (8 + 8 + data) + data % 2;
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&(form as u32).to_be_bytes())?;
    f.seek(SeekFrom::Start(22))?;
    f.write_all(&(frames as u32).to_be_bytes())?;
    f.seek(SeekFrom::Start(42))?;
    f.write_all(&((data + 8) as u32).to_be_bytes())?;
    f.sync_all()?;
    Ok(())
}

/// Feeds the encoder from the pull callback.
struct FlacSource<'a, 'b> {
    pull: &'a mut Pull<'b>,
    bits: u16,
    rate: u32,
    q: Quantiser,
    buf: Vec<f32>,
    ints: Vec<i32>,
    error: Option<String>,
}

impl flacenc::source::Source for FlacSource<'_, '_> {
    fn channels(&self) -> usize {
        2
    }
    fn bits_per_sample(&self) -> usize {
        self.bits as usize
    }
    fn sample_rate(&self) -> usize {
        self.rate as usize
    }
    fn read_samples<F: flacenc::source::Fill>(
        &mut self,
        block_size: usize,
        dest: &mut F,
    ) -> Result<usize, flacenc::error::SourceError> {
        self.buf.resize(block_size * 2, 0.0);
        let mut got = 0;
        while got < block_size {
            match (self.pull)(&mut self.buf[got * 2..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => {
                    self.error = Some(e);
                    return Err(flacenc::error::SourceError::from_unknown());
                }
            }
        }
        self.ints.clear();
        for &x in &self.buf[..got * 2] {
            let v = self.q.q(x);
            self.ints.push(v);
        }
        dest.fill_interleaved(&self.ints)?;
        Ok(got)
    }
}

fn write_flac(path: &Path, s: &ExportSettings, pull: &mut Pull) -> Result<(), IoError> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let bits = s.bit_depth.bits();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| IoError(format!("{e:?}")))?;
    let mut src = FlacSource {
        pull,
        bits,
        rate: s.sample_rate,
        q: Quantiser::new(bits),
        buf: Vec::new(),
        ints: Vec::new(),
        error: None,
    };
    let stream = flacenc::encode_with_fixed_block_size(&config, &mut src, 4096);
    if let Some(e) = src.error.take() {
        return Err(IoError(e));
    }
    let stream = stream.map_err(|e| IoError(format!("FLAC encoding failed: {e}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| IoError(format!("FLAC encoding failed: {e:?}")))?;
    let mut bytes = sink.into_inner();
    // STREAMINFO's minimum block size must exclude the last block (FLAC spec); flacenc counts
    // it, which some decoders reject. All other blocks are full, so min = max.
    if bytes.len() >= 12 && &bytes[..4] == b"fLaC" {
        let max = [bytes[10], bytes[11]];
        bytes[8..10].copy_from_slice(&max);
    }
    let mut f = File::create(path)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    Ok(())
}

/// The output path as an FFmpeg URL, so a name starting with "-" or containing ":" (which
/// FFmpeg would otherwise take as a protocol, e.g. "http:") is always a local file.
pub(crate) fn ffmpeg_output(path: &Path) -> std::ffi::OsString {
    let mut s = std::ffi::OsString::from("file:");
    s.push(path);
    s
}

fn write_ffmpeg(
    path: &Path,
    s: &ExportSettings,
    ff: &Ffmpeg,
    pull: &mut Pull,
) -> Result<(), IoError> {
    let (encoder, extra): (&str, &[&str]) = match s.format {
        ExportFormat::Mp3 => (
            ff.mp3_encoder.as_deref().unwrap_or("libmp3lame"),
            &["-f", "mp3"],
        ),
        _ => (
            ff.aac_encoder.as_deref().unwrap_or("aac"),
            &["-f", "ipod", "-movflags", "+faststart"],
        ),
    };
    let mut child = Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "f32le",
            "-ar",
        ])
        .arg(s.sample_rate.to_string())
        .args(["-ac", "2", "-i", "pipe:0", "-vn", "-c:a", encoder, "-b:a"])
        .arg(format!("{}k", s.bitrate))
        .arg("-ar")
        .arg(s.sample_rate.to_string())
        .args(extra)
        // "file:" so FFmpeg never reads the name as an option or another protocol.
        .arg(ffmpeg_output(path))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| IoError(format!("Couldn't start FFmpeg: {e}")))?;
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let mut stdin = BufWriter::new(child.stdin.take().unwrap());
    let mut bytes = Vec::with_capacity(CHUNK * 8);
    let r = pull_all(pull, |samples| {
        bytes.clear();
        for x in samples {
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        stdin
            .write_all(&bytes)
            .map_err(|_| IoError("FFmpeg stopped unexpectedly.".into()))
    });
    let flushed = stdin.flush();
    drop(stdin);
    if r.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let msg = errors.join().unwrap_or_default();
    r?;
    if !status.success() || flushed.is_err() {
        return Err(IoError(format!("FFmpeg failed: {}", msg.trim())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_pull(frames: usize) -> impl FnMut(&mut [f32]) -> Result<usize, String> {
        let mut i = 0;
        move |buf: &mut [f32]| {
            let n = (buf.len() / 2).min(frames - i);
            for k in 0..n {
                let v = (2.0 * std::f32::consts::PI * 440.0 * (i + k) as f32 / 44100.0).sin() * 0.5;
                buf[2 * k] = v;
                buf[2 * k + 1] = -v;
            }
            i += n;
            Ok(n)
        }
    }

    #[test]
    fn native_formats_decode_back() {
        let dir = std::env::temp_dir().join(format!("dj-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for format in [ExportFormat::Wav, ExportFormat::Aiff, ExportFormat::Flac] {
            for &bit_depth in format.bit_depths() {
                let s = ExportSettings {
                    format,
                    sample_rate: 44100,
                    bit_depth,
                    bitrate: 0,
                };
                let path = dir.join(format!("out-{:?}.{}", bit_depth, format.extension()));
                export(&path, &s, None, &[], &mut sine_pull(44100)).unwrap();
                let info =
                    crate::probe(&path).unwrap_or_else(|e| panic!("{format:?} {bit_depth:?}: {e}"));
                assert_eq!(info.sample_rate, 44100, "{format:?} {bit_depth:?}");
                assert_eq!(info.channels, 2);
                assert!(
                    (info.duration - 1.0).abs() < 1e-3,
                    "{format:?}: {}",
                    info.duration
                );
                let mut d = crate::StreamDecoder::open(&path).unwrap();
                let mut buf = vec![0.0f32; 2000];
                d.seek(500);
                d.read(&mut buf);
                let ideal = (2.0 * std::f32::consts::PI * 440.0 * 500.0 / 44100.0).sin() * 0.5;
                assert!(
                    (buf[0] - ideal).abs() < 1e-3,
                    "{format:?} {bit_depth:?}: {} vs {ideal}",
                    buf[0]
                );
                assert!((buf[1] + ideal).abs() < 1e-3);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Runs only where FFmpeg is installed.
    #[test]
    fn ffmpeg_formats_when_available() {
        let Some(ff) = crate::find_ffmpeg(None) else {
            eprintln!("FFmpeg not found: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("dj-ffmpeg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for format in [ExportFormat::Mp3, ExportFormat::M4a] {
            if !format.available(Some(&ff)) {
                continue;
            }
            let s = ExportSettings {
                format,
                sample_rate: 44100,
                bit_depth: BitDepth::I16,
                bitrate: 192,
            };
            let path = dir.join(format!("out.{}", format.extension()));
            export(&path, &s, Some(&ff), &[], &mut sine_pull(44100 * 2)).unwrap();
            let info = crate::probe(&path).unwrap();
            assert!(
                (info.duration - 2.0).abs() < 0.1,
                "{format:?}: {}",
                info.duration
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_to_overwrite_sources() {
        let p = std::env::temp_dir().join("dj-source-guard.wav");
        let r = export(
            &p,
            &ExportSettings::default(),
            None,
            std::slice::from_ref(&p),
            &mut sine_pull(10),
        );
        assert!(r.is_err());
    }

    #[test]
    fn extended_encodes_44100() {
        assert_eq!(extended(44100), [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
    }
}
