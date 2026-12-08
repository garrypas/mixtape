//! Print probe info, analysis time and detected BPM for audio files.
//! Usage: cargo run -p dj-io --release --example analyse -- <files...>

fn main() {
    for arg in std::env::args().skip(1) {
        let path = std::path::Path::new(&arg);
        let start = std::time::Instant::now();
        match dj_io::probe(path).and_then(|p| dj_io::analyse(path).map(|a| (p, a))) {
            Ok((p, a)) => println!(
                "{arg}: {:.2}s {} Hz {} ch, waveform {:.2}s, BPM {:?}, first bar at {:?} s, RMS {:?} dB ({:?})",
                p.duration,
                p.sample_rate,
                p.channels,
                a.waveform.duration(),
                a.bpm,
                a.downbeat,
                a.rms_db,
                start.elapsed()
            ),
            Err(e) => println!("{arg}: error: {e}"),
        }
    }
}
