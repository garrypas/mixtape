//! VST3 plugins: loading modules, listing their effects, running them and opening their
//! editors.

// The SDK's enum types are unsigned on macOS and signed on Windows: casts that do nothing on
// one platform are needed on the other.
#![allow(clippy::unnecessary_cast)]

mod com;

use std::collections::HashMap;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use dj_core::{PluginFormat, PluginRef};
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{ComPtr, ComWrapper, Interface};

use crate::window::Window;
use crate::{Backend, Editor, MAX_BLOCK, PluginInfo};
use com::{Frame, Handler, HostApp, ParamChanges, Stream};

const AUDIO_EFFECT_CLASS: &str = "Audio Module Class";

// ---------------------------------------------------------------- class ids

/// A class id as 32 hex digits in the SDK's canonical order. On Windows the bytes are laid out
/// like a COM GUID, with the first three fields little-endian.
fn cid_to_string(cid: &TUID) -> String {
    let b: Vec<u8> = cid.iter().map(|&c| c as u8).collect();
    let order: [usize; 16] = if cfg!(windows) {
        [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15]
    } else {
        std::array::from_fn(|i| i)
    };
    order.iter().map(|&i| format!("{:02X}", b[i])).collect()
}

fn cid_from_string(s: &str) -> Option<TUID> {
    if s.len() != 32 {
        return None;
    }
    let mut canon = [0u8; 16];
    for (i, c) in canon.iter_mut().enumerate() {
        *c = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    let order: [usize; 16] = if cfg!(windows) {
        [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15]
    } else {
        std::array::from_fn(|i| i)
    };
    let mut tuid: TUID = [0; 16];
    for (dst, &i) in order.iter().enumerate() {
        tuid[dst] = canon[i] as std::ffi::c_char;
    }
    Some(tuid)
}

fn c_str(chars: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

// ---------------------------------------------------------------- modules

/// A loaded VST3 module. Modules stay loaded until the app quits: unloading plugin code is a
/// common source of crashes, and the same module is usually loaded again.
struct Module {
    factory: ComPtr<IPluginFactory>,
    #[cfg(target_os = "macos")]
    _bundle: objc2_core_foundation::CFRetained<objc2_core_foundation::CFBundle>,
}

// The factory is thread-safe by the VST3 spec; the bundle is only kept alive.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

fn module(path: &Path) -> Result<Arc<Module>, String> {
    static MODULES: OnceLock<Mutex<HashMap<PathBuf, Arc<Module>>>> = OnceLock::new();
    let mut modules = MODULES.get_or_init(Default::default).lock().unwrap();
    if let Some(m) = modules.get(path) {
        return Ok(m.clone());
    }
    let m = Arc::new(unsafe { load_module(path) }?);
    modules.insert(path.to_path_buf(), m.clone());
    Ok(m)
}

type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;

#[cfg(target_os = "macos")]
unsafe fn load_module(path: &Path) -> Result<Module, String> {
    use objc2_core_foundation::{CFBundle, CFRetained, CFString, CFURL};
    let url = CFURL::from_directory_path(path).ok_or("The plugin's path isn't valid.")?;
    let bundle = CFBundle::new(None, Some(&url)).ok_or("This isn't a plugin bundle.")?;
    if !unsafe { bundle.load_executable() } {
        return Err("The plugin's code couldn't be loaded.".into());
    }
    let entry = bundle.function_pointer_for_name(Some(&CFString::from_static_str("bundleEntry")));
    if !entry.is_null() {
        let entry: unsafe extern "C" fn(*mut std::ffi::c_void) -> bool =
            unsafe { std::mem::transmute(entry) };
        let raw = CFRetained::as_ptr(&bundle).as_ptr() as *mut std::ffi::c_void;
        if !unsafe { entry(raw) } {
            return Err("The plugin failed to start.".into());
        }
    }
    let get =
        bundle.function_pointer_for_name(Some(&CFString::from_static_str("GetPluginFactory")));
    if get.is_null() {
        return Err("This isn't a VST3 plugin.".into());
    }
    let get: GetFactory = unsafe { std::mem::transmute(get) };
    let factory = unsafe { ComPtr::from_raw(get()) }.ok_or("The plugin has no factory.")?;
    Ok(Module {
        factory,
        _bundle: bundle,
    })
}

#[cfg(windows)]
unsafe fn load_module(path: &Path) -> Result<Module, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    // A bundle folder holds the DLL for each architecture; older plugins are a single DLL.
    let dll = if path.is_dir() {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64-win"
        } else {
            "x86_64-win"
        };
        path.join("Contents")
            .join(arch)
            .join(path.file_name().unwrap_or_default())
    } else {
        path.to_path_buf()
    };
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
    let lib = unsafe { LoadLibraryW(wide.as_ptr()) };
    if lib.is_null() {
        return Err("The plugin's code couldn't be loaded.".into());
    }
    if let Some(init) = unsafe { GetProcAddress(lib, c"InitDll".as_ptr() as *const u8) } {
        let init: unsafe extern "system" fn() -> bool = unsafe { std::mem::transmute(init) };
        if !unsafe { init() } {
            return Err("The plugin failed to start.".into());
        }
    }
    let get = unsafe { GetProcAddress(lib, c"GetPluginFactory".as_ptr() as *const u8) }
        .ok_or("This isn't a VST3 plugin.")?;
    let get: GetFactory = unsafe { std::mem::transmute(get) };
    let factory = unsafe { ComPtr::from_raw(get()) }.ok_or("The plugin has no factory.")?;
    Ok(Module { factory })
}

/// The effect plugins in a VST3 bundle (run in the scanning child process).
pub fn scan_bundle(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let m = module(path)?;
    let f = &m.factory;
    let mut info: PFactoryInfo = unsafe { std::mem::zeroed() };
    unsafe { f.getFactoryInfo(&mut info) };
    let factory_vendor = c_str(&info.vendor);
    let f2 = f.cast::<IPluginFactory2>();
    let mut out = Vec::new();
    for i in 0..unsafe { f.countClasses() } {
        let (cid, category, name, vendor, subs) = match &f2 {
            Some(f2) => {
                let mut ci: PClassInfo2 = unsafe { std::mem::zeroed() };
                if unsafe { f2.getClassInfo2(i, &mut ci) } != kResultOk {
                    continue;
                }
                (
                    ci.cid,
                    c_str(&ci.category),
                    c_str(&ci.name),
                    c_str(&ci.vendor),
                    c_str(&ci.subCategories),
                )
            }
            None => {
                let mut ci: PClassInfo = unsafe { std::mem::zeroed() };
                if unsafe { f.getClassInfo(i, &mut ci) } != kResultOk {
                    continue;
                }
                (
                    ci.cid,
                    c_str(&ci.category),
                    c_str(&ci.name),
                    String::new(),
                    String::new(),
                )
            }
        };
        // Effects only: instruments can't go on the master channel.
        if category != AUDIO_EFFECT_CLASS || (subs.contains("Instrument") && !subs.contains("Fx")) {
            continue;
        }
        out.push(PluginInfo {
            plugin: PluginRef {
                format: PluginFormat::Vst3,
                id: cid_to_string(&cid),
                name,
                vendor: if vendor.is_empty() {
                    factory_vendor.clone()
                } else {
                    vendor
                },
            },
            path: path.to_path_buf(),
            category: subs,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------- running a plugin

struct Proc {
    inp: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    changes: ComWrapper<ParamChanges>,
    /// Frames processed since the last reset (the plugin's idea of the song position).
    pos: i64,
    rate: f64,
    offline: bool,
    /// Set up and processing.
    running: bool,
}

pub struct Vst3Plugin {
    host: ComWrapper<HostApp>,
    handler: ComWrapper<Handler>,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: Option<ComPtr<IEditController>>,
    /// The controller is a separate object (initialized and connected by us).
    separate: bool,
    proc: Mutex<Proc>,
    latency: AtomicUsize,
    _module: Arc<Module>,
}

fn host_unknown(host: &ComWrapper<HostApp>) -> *mut FUnknown {
    host.as_com_ref::<IHostApplication>()
        .map_or(std::ptr::null_mut(), |r| r.as_ptr() as *mut FUnknown)
}

fn create<I: Interface>(m: &Module, cid: &TUID) -> Option<ComPtr<I>> {
    let mut obj = std::ptr::null_mut();
    let r = unsafe {
        m.factory
            .createInstance(cid.as_ptr(), I::IID.as_ptr() as FIDString, &mut obj)
    };
    if r != kResultOk {
        return None;
    }
    unsafe { ComPtr::from_raw(obj as *mut I) }
}

pub fn load(info: &PluginInfo) -> Result<Arc<dyn Backend>, String> {
    let m = module(&info.path)?;
    let cid = cid_from_string(&info.plugin.id).ok_or("The plugin's id isn't valid.")?;
    let component: ComPtr<IComponent> =
        create(&m, &cid).ok_or("The plugin couldn't be created.")?;
    let host = ComWrapper::new(HostApp);
    if unsafe { component.initialize(host_unknown(&host)) } != kResultOk {
        return Err("The plugin failed to start.".into());
    }
    let processor = component
        .cast::<IAudioProcessor>()
        .ok_or("This plugin doesn't process audio.")?;

    // The controller: part of the component, or a separate object.
    let (controller, separate) = match component.cast::<IEditController>() {
        Some(c) => (Some(c), false),
        None => {
            let mut ccid: TUID = [0; 16];
            let c = (unsafe { component.getControllerClassId(&mut ccid) } == kResultOk)
                .then(|| create::<IEditController>(&m, &ccid))
                .flatten()
                .filter(|c| unsafe { c.initialize(host_unknown(&host)) } == kResultOk);
            (c, true)
        }
    };
    let handler = ComWrapper::new(Handler::default());
    if let Some(c) = &controller {
        let h = handler.as_com_ref::<IComponentHandler>().unwrap().as_ptr();
        unsafe { c.setComponentHandler(h) };
        if separate {
            connect(&component, c, true);
        }
    }

    // Stereo in, stereo out.
    let mut stereo: [SpeakerArrangement; 1] = [SpeakerArr::kStereo];
    let mut stereo_out = stereo;
    unsafe {
        processor.setBusArrangements(stereo.as_mut_ptr(), 1, stereo_out.as_mut_ptr(), 1);
    }
    let ins =
        unsafe { component.getBusCount(MediaTypes_::kAudio as i32, BusDirections_::kInput as i32) };
    let outs = unsafe {
        component.getBusCount(MediaTypes_::kAudio as i32, BusDirections_::kOutput as i32)
    };
    if ins < 1 || outs < 1 {
        return Err("This plugin has no audio input, so it can't be used as an effect.".into());
    }
    unsafe {
        component.activateBus(
            MediaTypes_::kAudio as i32,
            BusDirections_::kInput as i32,
            0,
            1,
        );
        component.activateBus(
            MediaTypes_::kAudio as i32,
            BusDirections_::kOutput as i32,
            0,
            1,
        );
    }

    let p = Vst3Plugin {
        host,
        handler,
        component,
        processor,
        controller,
        separate,
        proc: Mutex::new(Proc {
            inp: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
            out: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
            changes: ComWrapper::new(ParamChanges::default()),
            pos: 0,
            rate: 0.0,
            offline: false,
            running: false,
        }),
        latency: AtomicUsize::new(0),
        _module: m,
    };
    // The controller starts from the processor's settings.
    p.sync_controller(&p.component_state());
    Ok(Arc::new(p))
}

fn connect(component: &ComPtr<IComponent>, controller: &ComPtr<IEditController>, on: bool) {
    let (Some(a), Some(b)) = (
        component.cast::<IConnectionPoint>(),
        controller.cast::<IConnectionPoint>(),
    ) else {
        return;
    };
    unsafe {
        if on {
            a.connect(b.as_ptr());
            b.connect(a.as_ptr());
        } else {
            a.disconnect(b.as_ptr());
            b.disconnect(a.as_ptr());
        }
    }
}

impl Vst3Plugin {
    fn component_state(&self) -> Vec<u8> {
        let s = Stream::new(Vec::new());
        let p = s.as_com_ref::<IBStream>().unwrap().as_ptr();
        unsafe { self.component.getState(p) };
        s.bytes()
    }

    fn sync_controller(&self, component_state: &[u8]) {
        if let Some(c) = &self.controller {
            let s = Stream::new(component_state.to_vec());
            unsafe { c.setComponentState(s.as_com_ref::<IBStream>().unwrap().as_ptr()) };
        }
    }

    /// Stop processing (with the processing lock held).
    fn stop(&self, p: &mut Proc) {
        if p.running {
            unsafe {
                self.processor.setProcessing(0);
                self.component.setActive(0);
            }
            p.running = false;
        }
    }

    /// Set up and start processing at the stored rate (with the processing lock held).
    fn start(&self, p: &mut Proc) -> Result<(), String> {
        let mut setup = ProcessSetup {
            processMode: if p.offline {
                ProcessModes_::kOffline as i32
            } else {
                ProcessModes_::kRealtime as i32
            },
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: MAX_BLOCK as i32,
            sampleRate: p.rate,
        };
        if unsafe { self.processor.setupProcessing(&mut setup) } != kResultOk {
            return Err(format!("The plugin doesn't run at {} Hz.", p.rate));
        }
        if unsafe { self.component.setActive(1) } != kResultOk {
            return Err("The plugin couldn't be switched on.".into());
        }
        unsafe { self.processor.setProcessing(1) };
        p.running = true;
        p.pos = 0;
        let lat = unsafe { self.processor.getLatencySamples() };
        self.latency.store(lat as usize, Ordering::Relaxed);
        Ok(())
    }
}

impl Backend for Vst3Plugin {
    fn prepare(&self, rate: f64, offline: bool) -> Result<(), String> {
        let mut p = self.proc.lock().unwrap();
        if p.running && p.rate == rate && p.offline == offline {
            return Ok(());
        }
        self.stop(&mut p);
        p.rate = rate;
        p.offline = offline;
        self.start(&mut p)
    }

    fn process(&self, l: &mut [f32], r: &mut [f32]) {
        let mut guard = self.proc.lock().unwrap();
        let p = &mut *guard;
        if !p.running {
            return;
        }
        let n = l.len().min(MAX_BLOCK);
        p.inp[0][..n].copy_from_slice(&l[..n]);
        p.inp[1][..n].copy_from_slice(&r[..n]);
        // Edits made in the plugin's window since the last block.
        let edits = std::mem::take(&mut *self.handler.edits.lock().unwrap());
        p.changes.set(&edits);
        let mut in_ptrs = [p.inp[0].as_mut_ptr(), p.inp[1].as_mut_ptr()];
        let mut out_ptrs = [p.out[0].as_mut_ptr(), p.out[1].as_mut_ptr()];
        let mut inputs = AudioBusBuffers {
            numChannels: 2,
            silenceFlags: 0,
            __field0: AudioBusBuffers__type0 {
                channelBuffers32: in_ptrs.as_mut_ptr(),
            },
        };
        let mut outputs = AudioBusBuffers {
            numChannels: 2,
            silenceFlags: 0,
            __field0: AudioBusBuffers__type0 {
                channelBuffers32: out_ptrs.as_mut_ptr(),
            },
        };
        let mut ctx: ProcessContext = unsafe { std::mem::zeroed() };
        ctx.state = ProcessContext_::StatesAndFlags_::kPlaying as u32;
        ctx.sampleRate = p.rate;
        ctx.projectTimeSamples = p.pos;
        ctx.continousTimeSamples = p.pos;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        let changes = if p.changes.is_empty() {
            std::ptr::null_mut()
        } else {
            p.changes
                .as_com_ref::<IParameterChanges>()
                .map_or(std::ptr::null_mut(), |c| c.as_ptr())
        };
        let mut data = ProcessData {
            processMode: if p.offline {
                ProcessModes_::kOffline as i32
            } else {
                ProcessModes_::kRealtime as i32
            },
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: n as i32,
            numInputs: 1,
            numOutputs: 1,
            inputs: &mut inputs,
            outputs: &mut outputs,
            inputParameterChanges: changes,
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: &mut ctx,
        };
        let ok = unsafe { self.processor.process(&mut data) } == kResultOk;
        p.pos += n as i64;
        if ok {
            l[..n].copy_from_slice(&p.out[0][..n]);
            r[..n].copy_from_slice(&p.out[1][..n]);
        }
    }

    fn latency(&self) -> usize {
        self.latency.load(Ordering::Relaxed)
    }

    fn reset(&self) {
        // VST3 has no reset: switching off and on again clears look-ahead and tails.
        let mut p = self.proc.lock().unwrap();
        if p.running {
            self.stop(&mut p);
            if let Err(e) = self.start(&mut p) {
                eprintln!("{e}");
            }
        }
    }

    /// The processor's settings, then the controller's (e.g. its window layout).
    fn state(&self) -> Vec<u8> {
        let comp = self.component_state();
        let ctrl = match &self.controller {
            Some(c) => {
                let s = Stream::new(Vec::new());
                unsafe { c.getState(s.as_com_ref::<IBStream>().unwrap().as_ptr()) };
                s.bytes()
            }
            None => Vec::new(),
        };
        let mut out = b"MXV3".to_vec();
        out.extend((comp.len() as u32).to_le_bytes());
        out.extend(&comp);
        out.extend((ctrl.len() as u32).to_le_bytes());
        out.extend(&ctrl);
        out
    }

    fn set_state(&self, state: &[u8]) -> Result<(), String> {
        let bad = || "The saved settings are damaged.".to_string();
        let rest = state.strip_prefix(b"MXV3").ok_or_else(bad)?;
        let take = |b: &[u8]| -> Option<(Vec<u8>, usize)> {
            let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
            Some((b.get(4..4 + n)?.to_vec(), 4 + n))
        };
        let (comp, used) = take(rest).ok_or_else(bad)?;
        let (ctrl, _) = take(&rest[used..]).ok_or_else(bad)?;
        let s = Stream::new(comp.clone());
        let r = unsafe {
            self.component
                .setState(s.as_com_ref::<IBStream>().unwrap().as_ptr())
        };
        if r != kResultOk {
            return Err("The plugin didn't accept its saved settings.".into());
        }
        self.sync_controller(&comp);
        if let Some(c) = &self.controller
            && !ctrl.is_empty()
        {
            let s = Stream::new(ctrl);
            unsafe { c.setState(s.as_com_ref::<IBStream>().unwrap().as_ptr()) };
        }
        Ok(())
    }

    fn open_editor(&self, title: &str) -> Option<Box<dyn Editor>> {
        let c = self.controller.as_ref()?;
        let view = unsafe { c.createView(ViewType::kEditor) };
        let view = unsafe { ComPtr::from_raw(view) }?;
        let platform = if cfg!(windows) {
            kPlatformTypeHWND
        } else {
            kPlatformTypeNSView
        };
        if unsafe { view.isPlatformTypeSupported(platform) } != kResultOk {
            return None;
        }
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 400,
            bottom: 300,
        };
        unsafe { view.getSize(&mut rect) };
        let resizable = unsafe { view.canResize() } == kResultOk;
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let window = Window::new(title, w.max(50) as f64, h.max(50) as f64, resizable)?;
        let frame = ComWrapper::new(Frame {
            resize: Mutex::new(Some(window.resizer())),
        });
        unsafe {
            view.setFrame(frame.as_com_ref::<IPlugFrame>().unwrap().as_ptr());
            if view.attached(window.handle(), platform) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                return None;
            }
        }
        Some(Box::new(Vst3Editor {
            view,
            frame,
            size: window.content_size(),
            window,
        }))
    }

    fn poll(&self) {
        let flags = self.handler.restart.swap(0, Ordering::Relaxed);
        if flags & (RestartFlags_::kLatencyChanged | RestartFlags_::kIoChanged) as i32 != 0 {
            // The new latency is reported once the plugin is switched off and on again.
            self.reset();
        }
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        let mut p = self.proc.lock().unwrap();
        self.stop(&mut p);
        drop(p);
        if let Some(c) = &self.controller {
            unsafe { c.setComponentHandler(std::ptr::null_mut()) };
            if self.separate {
                connect(&self.component, c, false);
                unsafe { c.terminate() };
            }
        }
        self.controller = None;
        unsafe { self.component.terminate() };
        let _ = &self.host;
    }
}

struct Vst3Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<Frame>,
    window: Window,
    /// Content size last seen, to notice the user resizing the window.
    size: (f64, f64),
}

impl Editor for Vst3Editor {
    fn is_open(&self) -> bool {
        self.window.is_open()
    }

    fn bring_to_front(&self) {
        self.window.bring_to_front();
    }

    fn poll(&mut self) {
        let size = self.window.content_size();
        if size != self.size {
            self.size = size;
            let mut rect = ViewRect {
                left: 0,
                top: 0,
                right: size.0 as i32,
                bottom: size.1 as i32,
            };
            unsafe {
                if self.view.checkSizeConstraint(&mut rect) == kResultOk {
                    let fixed = (
                        (rect.right - rect.left) as f64,
                        (rect.bottom - rect.top) as f64,
                    );
                    if fixed != size {
                        self.window.set_content_size(fixed.0, fixed.1);
                        self.size = self.window.content_size();
                    }
                }
                self.view.onSize(&mut rect);
            }
        }
    }
}

impl Drop for Vst3Editor {
    fn drop(&mut self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
        *self.frame.resize.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_ids_round_trip() {
        let s = "5653544650524C3266616266696C7465";
        let tuid = cid_from_string(s).unwrap();
        assert_eq!(cid_to_string(&tuid), s);
        assert!(cid_from_string("xyz").is_none());
    }
}
