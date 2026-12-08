//! Decoding with Symphonia.

use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::IoError;
use crate::bpm::BpmDetector;
use crate::waveform::{Waveform, WaveformBuilder};

/// Basic facts about a file, read from its header.
#[derive(Clone, Copy, Debug)]
pub struct ProbeInfo {
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u16,
}

pub struct Analysis {
    pub waveform: Waveform,
    pub bpm: Option<f64>,
    /// Time (seconds) of the first bar start, approximate. See [`crate::bpm::Tempo`].
    pub downbeat: Option<f64>,
    /// RMS level of the whole file (all channels) in dBFS. `None` if it's silent.
    pub rms_db: Option<f64>,
}

pub(crate) fn open(path: &Path) -> Result<Box<dyn FormatReader>, IoError> {
    let file = File::open(path)?; // read-only
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    Ok(symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?)
}

/// Read duration, sample rate and channels. Fast when the header has a frame count;
/// otherwise falls back to decoding the whole file.
pub fn probe(path: &Path) -> Result<ProbeInfo, IoError> {
    let format = open(path)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| IoError("No audio track found.".into()))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|c| c.audio())
        .ok_or_else(|| IoError("Unsupported audio codec.".into()))?;
    let sample_rate = params
        .sample_rate
        .ok_or_else(|| IoError("Unknown sample rate.".into()))?;
    let channels = params.channels.as_ref().map_or(2, |c| c.count()) as u16;
    match track.num_frames {
        Some(n) => Ok(ProbeInfo {
            duration: n as f64 / sample_rate as f64,
            sample_rate,
            channels,
        }),
        None => {
            let a = analyse(path)?;
            Ok(ProbeInfo {
                duration: a.waveform.duration(),
                sample_rate,
                channels,
            })
        }
    }
}

/// Decode the whole file to build its waveform and estimate its tempo.
pub fn analyse(path: &Path) -> Result<Analysis, IoError> {
    let mut format = open(path)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| IoError("No audio track found.".into()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|c| c.audio())
        .ok_or_else(|| IoError("Unsupported audio codec.".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())?;

    let mut wave: Option<WaveformBuilder> = None;
    let mut bpm: Option<BpmDetector> = None;
    let mut channels = 0;
    let mut buf: Vec<f32> = Vec::new();
    let mut stereo: Vec<f32> = Vec::new();
    let (mut sum_sq, mut samples) = (0f64, 0u64);

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::ResetRequired) => break,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        if wave.is_none() {
            let sr = decoded.spec().rate();
            channels = decoded.num_planes().max(1);
            // Display and meter at most 2 channels (left/right).
            wave = Some(WaveformBuilder::new(sr, channels.min(2)));
            bpm = Some(BpmDetector::new(sr));
        }
        decoded.copy_to_vec_interleaved(&mut buf);
        sum_sq += buf.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>();
        samples += buf.len() as u64;
        let frames: &[f32] = if channels > 2 {
            stereo.clear();
            stereo.extend(buf.chunks_exact(channels).flat_map(|f| [f[0], f[1]]));
            &stereo
        } else {
            &buf
        };
        let ch = channels.min(2);
        wave.as_mut().unwrap().push(frames);
        bpm.as_mut().unwrap().push(frames, ch);
    }

    let wave = wave.ok_or_else(|| IoError("The file contains no audio.".into()))?;
    let tempo = bpm.and_then(BpmDetector::finish);
    Ok(Analysis {
        waveform: wave.finish(),
        bpm: tempo.map(|t| t.bpm),
        downbeat: tempo.map(|t| t.downbeat),
        rms_db: rms_db(sum_sq, samples),
    })
}

fn rms_db(sum_sq: f64, samples: u64) -> Option<f64> {
    let ms = sum_sq / samples.max(1) as f64;
    (ms > 1e-12).then(|| 10.0 * ms.log10())
}
