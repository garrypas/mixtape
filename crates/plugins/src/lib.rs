//! Hosting audio plugins (VST3 on macOS and Windows, Audio Units on macOS) for the master
//! channel's insert slots.
//!
//! - [`scan`] finds installed effect plugins ([`PluginInfo`]). VST3 bundles are inspected in a
//!   child process ([`scan_child_main`]), so a plugin that crashes while loading can't take the
//!   app down.
//! - [`Host`] keeps one running plugin per slot of the project's master chain, opens their
//!   editor windows and reads their settings back.
//! - [`Chain`] is what the renderer calls to process the mix. The host's chain is shared with the
//!   playback thread; [`Host::offline_chain`] makes separate copies for export.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dj_core::{PluginRef, PluginSlot, SlotId};

#[cfg(target_os = "macos")]
mod au;
mod scan;
mod vst3;
mod window;

pub use scan::{PluginInfo, cached_plugins, scan, scan_child_main};

/// Most frames a plugin is given at once (the renderer's block size is smaller).
const MAX_BLOCK: usize = 1024;

/// A loaded plugin, whatever its format.
pub(crate) trait Backend: Send + Sync {
    /// Set up for processing at `rate` (main thread). Called again when the rate changes.
    fn prepare(&self, rate: f64, offline: bool) -> Result<(), String>;
    /// Process stereo frames in place (at most [`MAX_BLOCK`]).
    fn process(&self, l: &mut [f32], r: &mut [f32]);
    /// Delay the plugin adds, in frames.
    fn latency(&self) -> usize;
    /// Forget held audio (main thread, while not processing).
    fn reset(&self);
    fn state(&self) -> Vec<u8>;
    fn set_state(&self, state: &[u8]) -> Result<(), String>;
    /// Open the plugin's own window (main thread).
    fn open_editor(&self, title: &str) -> Option<Box<dyn Editor>>;
    /// Main thread, every frame: pick up changes the plugin asked for (e.g. new latency).
    fn poll(&self) {}
}

/// A plugin's open editor window. Dropping it closes the window.
pub(crate) trait Editor {
    /// False once the user has closed the window.
    fn is_open(&self) -> bool;
    fn bring_to_front(&self);
    /// Main thread, every frame (e.g. to follow the window's size).
    fn poll(&mut self) {}
}

/// Load `info`'s plugin (main thread).
fn load(info: &PluginInfo) -> Result<Arc<dyn Backend>, String> {
    match info.plugin.format {
        dj_core::PluginFormat::Vst3 => vst3::load(info),
        #[cfg(target_os = "macos")]
        dj_core::PluginFormat::AudioUnit => au::load(info),
        #[cfg(not(target_os = "macos"))]
        dj_core::PluginFormat::AudioUnit => Err("Audio Units only run on macOS.".into()),
    }
}

/// Plugins in processing order. Cloning shares the same plugins.
#[derive(Clone, Default)]
pub struct Chain {
    plugins: Arc<Mutex<Vec<Arc<dyn Backend>>>>,
}

impl Chain {
    /// Whether any plugin is in the chain (bypassed ones aren't).
    pub fn is_active(&self) -> bool {
        !self.plugins.lock().unwrap().is_empty()
    }

    /// Total delay the plugins add, in frames.
    pub fn latency(&self) -> usize {
        self.plugins
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.latency())
            .sum()
    }

    /// Process stereo frames in place through every plugin in turn.
    pub fn process(&self, l: &mut [f32], r: &mut [f32]) {
        let plugins = self.plugins.lock().unwrap();
        for (l, r) in l.chunks_mut(MAX_BLOCK).zip(r.chunks_mut(MAX_BLOCK)) {
            for p in plugins.iter() {
                p.process(l, r);
            }
        }
    }

    /// Forget held audio (look-ahead, tails), e.g. before playing from somewhere else.
    pub fn reset(&self) {
        for p in self.plugins.lock().unwrap().iter() {
            p.reset();
        }
    }
}

/// What a slot's plugin is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotStatus {
    Running,
    /// It couldn't be loaded (e.g. not installed on this computer): the slot is skipped, and its
    /// saved settings are kept.
    Failed(String),
}

/// Runs the master chain's plugins, kept in step with the project's slots (main thread).
pub struct Host {
    catalog: Vec<PluginInfo>,
    rate: f64,
    running: HashMap<SlotId, (PluginRef, Arc<dyn Backend>)>,
    failed: HashMap<SlotId, (PluginRef, String)>,
    chain: Chain,
    editors: HashMap<SlotId, Box<dyn Editor>>,
    /// Slots whose editor was closed since the last [`Host::poll`].
    closed: Vec<SlotId>,
    last_poll: Instant,
}

impl Default for Host {
    fn default() -> Self {
        Host::new(Vec::new())
    }
}

impl Host {
    pub fn new(catalog: Vec<PluginInfo>) -> Self {
        Host {
            catalog,
            rate: 48000.0,
            running: HashMap::new(),
            failed: HashMap::new(),
            chain: Chain::default(),
            editors: HashMap::new(),
            closed: Vec::new(),
            last_poll: Instant::now(),
        }
    }

    /// Installed effect plugins, as last scanned.
    pub fn catalog(&self) -> &[PluginInfo] {
        &self.catalog
    }

    /// Use a new scan. Slots that failed to load are tried again on the next [`Host::sync`].
    pub fn set_catalog(&mut self, catalog: Vec<PluginInfo>) {
        self.catalog = catalog;
        self.failed.clear();
    }

    /// The chain playback runs: it follows the slots as they change.
    pub fn chain(&self) -> Chain {
        self.chain.clone()
    }

    pub fn status(&self, slot: SlotId) -> Option<SlotStatus> {
        if self.running.contains_key(&slot) {
            Some(SlotStatus::Running)
        } else {
            self.failed
                .get(&slot)
                .map(|(_, e)| SlotStatus::Failed(e.clone()))
        }
    }

    fn find(&self, plugin: &PluginRef) -> Option<&PluginInfo> {
        self.catalog
            .iter()
            .find(|i| i.plugin.format == plugin.format && i.plugin.id == plugin.id)
    }

    fn start(
        &self,
        slot: &PluginSlot,
        rate: f64,
        offline: bool,
    ) -> Result<Arc<dyn Backend>, String> {
        let info = self
            .find(&slot.plugin)
            .ok_or_else(|| format!("{} isn't installed on this computer.", slot.plugin.name))?;
        let p = load(info)?;
        if !slot.state.is_empty()
            && let Err(e) = p.set_state(&slot.state)
        {
            eprintln!("{}: couldn't restore its settings: {e}", slot.plugin.name);
        }
        p.prepare(rate, offline)?;
        Ok(p)
    }

    /// Bring the running plugins in line with `slots`: load new ones, release removed ones,
    /// and follow the order and bypass switches.
    pub fn sync(&mut self, slots: &[PluginSlot]) {
        // A slot whose plugin changed is a new slot (new id), so ids are enough to match.
        let gone: Vec<SlotId> = self
            .running
            .keys()
            .chain(self.failed.keys())
            .filter(|id| !slots.iter().any(|s| s.id == **id))
            .copied()
            .collect();
        let mut released = Vec::new();
        for id in gone {
            self.editors.remove(&id);
            self.failed.remove(&id);
            released.extend(self.running.remove(&id));
        }
        for slot in slots {
            if self.running.contains_key(&slot.id) || self.failed.contains_key(&slot.id) {
                continue;
            }
            match self.start(slot, self.rate, false) {
                Ok(p) => {
                    self.running.insert(slot.id, (slot.plugin.clone(), p));
                }
                Err(e) => {
                    self.failed.insert(slot.id, (slot.plugin.clone(), e));
                }
            }
        }
        let order: Vec<Arc<dyn Backend>> = slots
            .iter()
            .filter(|s| !s.bypass)
            .filter_map(|s| self.running.get(&s.id).map(|(_, p)| p.clone()))
            .collect();
        let old = std::mem::replace(&mut *self.chain.plugins.lock().unwrap(), order);
        // Released here, on the main thread, after the playback thread has let go.
        drop(old);
        drop(released);
    }

    /// Prepare the running plugins for `rate` (before playback starts; no-op if unchanged).
    pub fn set_rate(&mut self, rate: u32) {
        let rate = rate as f64;
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        // Hold the chain so nothing processes while the plugins are reconfigured.
        let _chain = self.chain.plugins.lock().unwrap();
        for (plugin, p) in self.running.values() {
            if let Err(e) = p.prepare(rate, false) {
                eprintln!("{}: {e}", plugin.name);
            }
        }
    }

    /// The current settings of a running plugin.
    pub fn state(&self, slot: SlotId) -> Option<Vec<u8>> {
        self.running.get(&slot).map(|(_, p)| p.state())
    }

    /// New copies of the slots' plugins, prepared for offline rendering at `rate` with the
    /// running plugins' current settings (for export). Slots that can't be loaded are left
    /// out, as in playback.
    pub fn offline_chain(&self, slots: &[PluginSlot], rate: u32) -> Chain {
        let mut plugins = Vec::new();
        for slot in slots.iter().filter(|s| !s.bypass) {
            if !self.running.contains_key(&slot.id) {
                continue;
            }
            let mut slot = slot.clone();
            if let Some(state) = self.state(slot.id) {
                slot.state = state;
            }
            match self.start(&slot, rate as f64, true) {
                Ok(p) => plugins.push(p),
                Err(e) => eprintln!("{}: {e}", slot.plugin.name),
            }
        }
        Chain {
            plugins: Arc::new(Mutex::new(plugins)),
        }
    }

    /// Open (or bring to the front) a slot's plugin window.
    pub fn open_editor(&mut self, slot: SlotId) -> Result<(), String> {
        if let Some(e) = self.editors.get(&slot) {
            e.bring_to_front();
            return Ok(());
        }
        let (plugin, p) = self
            .running
            .get(&slot)
            .ok_or("This plugin isn't running.")?;
        let editor = p
            .open_editor(&plugin.name)
            .ok_or_else(|| format!("{} has no window to open.", plugin.name))?;
        self.editors.insert(slot, editor);
        Ok(())
    }

    pub fn close_editor(&mut self, slot: SlotId) {
        if self.editors.remove(&slot).is_some() {
            self.closed.push(slot);
        }
    }

    pub fn editor_open(&self, slot: SlotId) -> bool {
        self.editors.contains_key(&slot)
    }

    pub fn any_editor_open(&self) -> bool {
        !self.editors.is_empty()
    }

    /// Main thread, every frame. Returns slots whose settings may have changed (their editor
    /// is open, checked about once a second, or was just closed), to read with
    /// [`Host::state`].
    pub fn poll(&mut self) -> Vec<SlotId> {
        for (_, p) in self.running.values() {
            p.poll();
        }
        let mut closed = std::mem::take(&mut self.closed);
        self.editors.retain(|id, e| {
            e.poll();
            let open = e.is_open();
            if !open {
                closed.push(*id);
            }
            open
        });
        if self.last_poll.elapsed() >= Duration::from_secs(1) {
            self.last_poll = Instant::now();
            closed.extend(self.editors.keys());
        }
        closed
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.editors.clear();
        self.chain.plugins.lock().unwrap().clear();
    }
}
