//! Real-time playback: a render thread fills a ring buffer that the audio callback drains.
//! The callback never blocks, locks or allocates.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use crate::master::MasterFx;
use crate::meter::MeterTap;
use crate::render::{Renderer, Snapshot};
use crate::source::SourceOpener;

/// Audio rendered ahead of the callback.
const BUFFER_SECS: f64 = 0.2;
const RENDER_FRAMES: usize = 512;

struct Shared {
    stop: AtomicBool,
    /// Frames the device has played.
    played: AtomicU64,
    /// A newer snapshot for the render thread to pick up.
    pending: Mutex<Option<Arc<Snapshot>>>,
}

struct Active {
    _stream: cpal::Stream,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    levels: rtrb::Consumer<MeterTap>,
    start: f64,
    rate: u32,
}

/// Sample rate playback will run at (the default output device's), so plugins can be prepared
/// for it before [`Player::play`].
pub fn output_rate() -> Option<u32> {
    let device = cpal::default_host().default_output_device()?;
    Some(device.default_output_config().ok()?.sample_rate())
}

#[derive(Default)]
pub struct Player {
    active: Option<Active>,
}

impl Player {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_playing(&self) -> bool {
        self.active.is_some()
    }

    /// Start playing `snap` from timeline time `from` on the default output device, through
    /// the master effects `fx` (prepared for [`output_rate`]).
    pub fn play(
        &mut self,
        snap: Arc<Snapshot>,
        opener: Arc<dyn SourceOpener>,
        fx: Option<Box<dyn MasterFx>>,
        from: f64,
    ) -> Result<(), String> {
        self.stop();
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("No audio output device found.")?;
        let config = device
            .default_output_config()
            .map_err(|e| format!("Couldn't open the audio output: {e}"))?;
        let rate = config.sample_rate();
        let channels = config.channels() as usize;

        let cap = (rate as f64 * BUFFER_SECS) as usize * 2;
        let (mut prod, cons) = rtrb::RingBuffer::<f32>::new(cap);
        let (lprod, lcons) = rtrb::RingBuffer::<MeterTap>::new(512);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            played: AtomicU64::new(0),
            pending: Mutex::new(None),
        });

        let thread = {
            let shared = shared.clone();
            let mut r = Renderer::new(snap, opener, rate);
            r.set_master_fx(fx);
            r.seek(from);
            std::thread::Builder::new()
                .name("dj-render".into())
                .spawn(move || {
                    let mut buf = vec![0.0f32; RENDER_FRAMES * 2];
                    while !shared.stop.load(Ordering::Relaxed) {
                        if let Some(s) = shared.pending.lock().unwrap().take() {
                            r.set_snapshot(s);
                        }
                        if prod.slots() < buf.len() {
                            std::thread::sleep(Duration::from_millis(3));
                            continue;
                        }
                        r.render(&mut buf);
                        if let Ok(chunk) = prod.write_chunk_uninit(buf.len()) {
                            chunk.fill_from_iter(buf.iter().copied());
                        }
                    }
                })
                .map_err(|e| e.to_string())?
        };

        let cb = Callback {
            cons,
            levels: lprod,
            tap: MeterTap::default(),
            channels,
            shared: shared.clone(),
        };
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, config.config(), cb),
            cpal::SampleFormat::I16 => build::<i16>(&device, config.config(), cb),
            cpal::SampleFormat::I32 => build::<i32>(&device, config.config(), cb),
            cpal::SampleFormat::U16 => build::<u16>(&device, config.config(), cb),
            cpal::SampleFormat::F64 => build::<f64>(&device, config.config(), cb),
            f => Err(format!("Unsupported output sample format {f}.")),
        };
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                shared.stop.store(true, Ordering::Relaxed);
                let _ = thread.join();
                return Err(e);
            }
        };
        self.active = Some(Active {
            _stream: stream,
            shared,
            thread: Some(thread),
            levels: lcons,
            start: from,
            rate,
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut a) = self.active.take() {
            a.shared.stop.store(true, Ordering::Relaxed);
            if let Some(t) = a.thread.take() {
                let _ = t.join();
            }
        }
    }

    /// Hand an edited project to the playing mix.
    pub fn update(&self, snap: Arc<Snapshot>) {
        if let Some(a) = &self.active {
            *a.shared.pending.lock().unwrap() = Some(snap);
        }
    }

    /// Timeline time of the audio being heard now.
    pub fn position(&self) -> Option<f64> {
        let a = self.active.as_ref()?;
        Some(a.start + a.shared.played.load(Ordering::Relaxed) as f64 / a.rate as f64)
    }

    /// Meter readings since the last call, or `None` if nothing has played since.
    pub fn take_levels(&mut self) -> Option<MeterTap> {
        let a = self.active.as_mut()?;
        let mut total = MeterTap::default();
        while let Ok(t) = a.levels.pop() {
            total.merge(&t);
        }
        (!total.is_empty()).then_some(total)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Callback {
    cons: rtrb::Consumer<f32>,
    levels: rtrb::Producer<MeterTap>,
    tap: MeterTap,
    channels: usize,
    shared: Arc<Shared>,
}

impl Callback {
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T]) {
        let mut played = 0;
        for frame in data.chunks_mut(self.channels) {
            let (l, r) = if self.cons.slots() >= 2 {
                played += 1;
                (
                    self.cons.pop().unwrap_or(0.0),
                    self.cons.pop().unwrap_or(0.0),
                )
            } else {
                (0.0, 0.0)
            };
            self.tap.push([l, r]);
            let (l, r) = (l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0));
            if frame.len() == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
                for s in &mut frame[2..] {
                    *s = T::EQUILIBRIUM;
                }
            }
        }
        if played > 0 {
            self.shared.played.fetch_add(played, Ordering::Relaxed);
            let t = self.tap.take();
            let _ = self.levels.push(t);
        }
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut cb: Callback,
) -> Result<cpal::Stream, String> {
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| cb.fill(data),
            |e| eprintln!("audio output error: {e}"),
            None,
        )
        .map_err(|e| format!("Couldn't open the audio output: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Couldn't start the audio output: {e}"))?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    impl SourceOpener for Nothing {
        fn open(&self, _: &dj_core::Source) -> Option<Box<dyn crate::AudioSource>> {
            None
        }
    }

    /// Needs an audio output device, so it doesn't run by default:
    /// `cargo test -p dj-engine -- --ignored`. Plays silence.
    #[test]
    #[ignore]
    fn plays_silence_on_the_default_device() {
        let mut p = Player::new();
        p.play(Arc::new(Snapshot::default()), Arc::new(Nothing), None, 2.0)
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let pos = p.position().unwrap();
        assert!(pos > 2.2 && pos < 2.7, "position {pos}");
        let levels = p.take_levels().unwrap().levels();
        assert_eq!(levels[0].peak, 0.0);
        p.stop();
        assert!(!p.is_playing());
    }
}
