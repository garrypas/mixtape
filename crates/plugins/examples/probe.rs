//! Try the plugin host from the command line:
//! `cargo run -p dj-plugins --example probe -- "Pro-L 2"`
//!
//! Scans for plugins, then for each one whose name contains the argument: loads it, plays a
//! loud sine through it, reports the level, latency and settings size, and checks its settings
//! survive a round trip into a second copy.

use dj_core::{PluginSlot, SlotId};
use dj_plugins::{Host, scan, scan_child_main};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if scan_child_main(&args) {
        return;
    }
    let filter = args
        .first()
        .map(|a| a.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let exe = std::env::current_exe().unwrap();
    let t = std::time::Instant::now();
    let all = scan(&exe, false, &|name| eprintln!("  opening {name}"));
    println!(
        "{} effect plugins found in {:.1} s",
        all.len(),
        t.elapsed().as_secs_f64()
    );
    for info in all
        .iter()
        .filter(|i| i.plugin.name.to_lowercase().contains(&filter))
    {
        println!(
            "\n{} — {} ({}) {}",
            info.plugin.name,
            info.plugin.vendor,
            info.plugin.format.label(),
            info.category
        );
        let mut host = Host::new(all.clone());
        host.set_rate(48000);
        let slot = PluginSlot {
            id: SlotId(1),
            plugin: info.plugin.clone(),
            bypass: false,
            state: Vec::new(),
        };
        host.sync(std::slice::from_ref(&slot));
        println!("  status: {:?}", host.status(slot.id));
        let chain = host.chain();
        if !chain.is_active() {
            continue;
        }
        let peak = |chain: &dj_plugins::Chain| {
            let mut peak = 0f32;
            for block in 0..400 {
                let mut l: Vec<f32> = (0..128)
                    .map(|i| {
                        let n = (block * 128 + i) as f32;
                        4.0 * (n * 440.0 * std::f32::consts::TAU / 48000.0).sin()
                    })
                    .collect();
                let mut r = l.clone();
                chain.process(&mut l, &mut r);
                if block > 100 {
                    peak = l.iter().chain(&r).fold(peak, |m, x| m.max(x.abs()));
                }
            }
            peak
        };
        println!("  latency: {} frames", chain.latency());
        println!("  sine at +12 dBFS comes out at peak {:.3}", peak(&chain));
        let state = host.state(slot.id).unwrap();
        println!("  settings: {} bytes", state.len());
        let offline = host.offline_chain(std::slice::from_ref(&slot), 44100);
        println!(
            "  offline copy: active {}, peak {:.3}",
            offline.is_active(),
            peak(&offline)
        );
    }
}
