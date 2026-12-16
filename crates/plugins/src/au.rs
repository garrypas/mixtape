//! Audio Units (macOS): listing the system's effects, running them and showing their views.
//!
//! Plugins are opened through the version 2 API (`AudioComponentInstanceNew`), which also runs
//! version 3 (app extension) Audio Units. A plugin's own Cocoa view is used when it has one,
//! otherwise CoreAudioKit's generic view (sliders for its parameters).

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dj_core::{PluginFormat, PluginRef};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::NSView;
use objc2_audio_toolbox::*;
use objc2_core_audio_kit::AUGenericView;
use objc2_core_audio_types::*;
use objc2_core_foundation::{
    CFData, CFPropertyListCreateData, CFPropertyListCreateWithData, CFPropertyListFormat,
    CFRetained, CFString, CFType, CFURL,
};
use objc2_foundation::{NSBundle, NSPoint, NSSize, NSString, NSURL};

use crate::window::Window;
use crate::{Backend, Editor, MAX_BLOCK, PluginInfo};

fn id_string(d: &AudioComponentDescription) -> String {
    format!(
        "{:08x}-{:08x}-{:08x}",
        d.componentType, d.componentSubType, d.componentManufacturer
    )
}

fn description(id: &str) -> Option<AudioComponentDescription> {
    let parts: Vec<u32> = id
        .split('-')
        .map(|p| u32::from_str_radix(p, 16).ok())
        .collect::<Option<_>>()?;
    let [t, s, m] = parts[..] else { return None };
    Some(AudioComponentDescription {
        componentType: t,
        componentSubType: s,
        componentManufacturer: m,
        componentFlags: 0,
        componentFlagsMask: 0,
    })
}

/// The system's effect Audio Units (listed without loading them): plain effects and music
/// effects (effects that also take MIDI, which is how FabFilter registers theirs).
pub fn list() -> Vec<PluginInfo> {
    let mut out = Vec::new();
    for kind in [kAudioUnitType_Effect, kAudioUnitType_MusicEffect] {
        list_type(kind, &mut out);
    }
    out
}

fn list_type(kind: u32, out: &mut Vec<PluginInfo>) {
    let mut want = AudioComponentDescription {
        componentType: kind,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    let mut comp: AudioComponent = std::ptr::null_mut();
    loop {
        comp = unsafe { AudioComponentFindNext(comp, NonNull::from(&mut want)) };
        if comp.is_null() {
            break;
        }
        let mut d: AudioComponentDescription = unsafe { std::mem::zeroed() };
        if unsafe { AudioComponentGetDescription(comp, NonNull::from(&mut d)) } != 0 {
            continue;
        }
        let mut name: *const CFString = std::ptr::null();
        unsafe { AudioComponentCopyName(comp, NonNull::from(&mut name)) };
        let full = NonNull::new(name as *mut CFString)
            .map(|n| unsafe { CFRetained::from_raw(n) }.to_string())
            .unwrap_or_default();
        // Names are "Manufacturer: Plugin".
        let (vendor, name) = full.split_once(": ").unwrap_or(("", &full));
        out.push(PluginInfo {
            plugin: PluginRef {
                format: PluginFormat::AudioUnit,
                id: id_string(&d),
                name: name.trim().to_string(),
                vendor: vendor.trim().to_string(),
            },
            path: PathBuf::new(),
            category: String::new(),
        });
    }
}

/// An `AudioBufferList` with two (non-interleaved stereo) buffers.
#[repr(C)]
struct StereoBufferList {
    count: u32,
    buffers: [AudioBuffer; 2],
}

struct Proc {
    out: [Vec<f32>; 2],
    /// Frames processed since the last reset.
    pos: f64,
    rate: f64,
    offline: bool,
    initialized: bool,
}

pub struct AuPlugin {
    unit: AudioUnit,
    /// The block being processed, read by [`input`] (pointer handed to the plugin).
    input: *mut [Vec<f32>; 2],
    proc: Mutex<Proc>,
    latency: AtomicUsize,
}

// An AudioUnit may be used from any thread, one at a time (processing is behind `proc`).
unsafe impl Send for AuPlugin {}
unsafe impl Sync for AuPlugin {}

/// The plugin pulls its input from here.
unsafe extern "C-unwind" fn input(
    refcon: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    _ts: NonNull<AudioTimeStamp>,
    _bus: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> i32 {
    if data.is_null() {
        return -50; // paramErr
    }
    let inp = unsafe { &mut *(refcon.as_ptr() as *mut [Vec<f32>; 2]) };
    let list = unsafe { &mut *(data as *mut StereoBufferList) };
    let n = (frames as usize).min(MAX_BLOCK);
    for (i, b) in list
        .buffers
        .iter_mut()
        .take(list.count.min(2) as usize)
        .enumerate()
    {
        if b.mData.is_null() {
            b.mData = inp[i].as_mut_ptr() as *mut c_void;
        } else {
            unsafe {
                std::ptr::copy_nonoverlapping(inp[i].as_ptr(), b.mData as *mut f32, n);
            }
        }
        b.mDataByteSize = (n * 4) as u32;
    }
    0
}

pub fn load(info: &PluginInfo) -> Result<Arc<dyn Backend>, String> {
    let mut d = description(&info.plugin.id).ok_or("The plugin's id isn't valid.")?;
    let comp = unsafe { AudioComponentFindNext(std::ptr::null_mut(), NonNull::from(&mut d)) };
    if comp.is_null() {
        return Err(format!(
            "{} isn't installed on this computer.",
            info.plugin.name
        ));
    }
    let mut unit: AudioUnit = std::ptr::null_mut();
    if unsafe { AudioComponentInstanceNew(comp, NonNull::from(&mut unit)) } != 0 || unit.is_null() {
        return Err("The plugin couldn't be created.".into());
    }
    let input = Box::into_raw(Box::new([vec![0.0f32; MAX_BLOCK], vec![0.0f32; MAX_BLOCK]]));
    Ok(Arc::new(AuPlugin {
        unit,
        input,
        proc: Mutex::new(Proc {
            out: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
            pos: 0.0,
            rate: 0.0,
            offline: false,
            initialized: false,
        }),
        latency: AtomicUsize::new(0),
    }))
}

impl AuPlugin {
    fn set<T>(&self, prop: u32, scope: u32, value: &T) -> i32 {
        unsafe {
            AudioUnitSetProperty(
                self.unit,
                prop,
                scope,
                0,
                value as *const T as *const c_void,
                std::mem::size_of::<T>() as u32,
            )
        }
    }

    fn read_latency(&self, rate: f64) {
        let mut secs = 0.0f64;
        let mut size = std::mem::size_of::<f64>() as u32;
        let r = unsafe {
            AudioUnitGetProperty(
                self.unit,
                kAudioUnitProperty_Latency,
                kAudioUnitScope_Global,
                0,
                NonNull::from(&mut secs).cast(),
                NonNull::from(&mut size),
            )
        };
        let frames = if r == 0 {
            (secs * rate).round().max(0.0)
        } else {
            0.0
        };
        self.latency.store(frames as usize, Ordering::Relaxed);
    }
}

impl Backend for AuPlugin {
    fn prepare(&self, rate: f64, offline: bool) -> Result<(), String> {
        let mut p = self.proc.lock().unwrap();
        if p.initialized && p.rate == rate && p.offline == offline {
            return Ok(());
        }
        if p.initialized {
            unsafe { AudioUnitUninitialize(self.unit) };
            p.initialized = false;
        }
        let format = AudioStreamBasicDescription {
            mSampleRate: rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagsNativeFloatPacked | kAudioFormatFlagIsNonInterleaved,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        for scope in [kAudioUnitScope_Input, kAudioUnitScope_Output] {
            if self.set(kAudioUnitProperty_StreamFormat, scope, &format) != 0 {
                return Err(format!("The plugin doesn't run in stereo at {rate} Hz."));
            }
        }
        self.set(
            kAudioUnitProperty_MaximumFramesPerSlice,
            kAudioUnitScope_Global,
            &(MAX_BLOCK as u32),
        );
        self.set(
            kAudioUnitProperty_OfflineRender,
            kAudioUnitScope_Global,
            &(offline as u32),
        );
        let callback = AURenderCallbackStruct {
            inputProc: Some(input),
            inputProcRefCon: self.input as *mut c_void,
        };
        self.set(
            kAudioUnitProperty_SetRenderCallback,
            kAudioUnitScope_Input,
            &callback,
        );
        if unsafe { AudioUnitInitialize(self.unit) } != 0 {
            return Err("The plugin couldn't be switched on.".into());
        }
        p.initialized = true;
        p.rate = rate;
        p.offline = offline;
        p.pos = 0.0;
        self.read_latency(rate);
        Ok(())
    }

    fn process(&self, l: &mut [f32], r: &mut [f32]) {
        let mut guard = self.proc.lock().unwrap();
        let p = &mut *guard;
        if !p.initialized {
            return;
        }
        let n = l.len().min(MAX_BLOCK);
        unsafe {
            let inp = &mut *self.input;
            inp[0][..n].copy_from_slice(&l[..n]);
            inp[1][..n].copy_from_slice(&r[..n]);
        }
        let mut list = StereoBufferList {
            count: 2,
            buffers: [0, 1].map(|i| AudioBuffer {
                mNumberChannels: 1,
                mDataByteSize: (n * 4) as u32,
                mData: p.out[i].as_mut_ptr() as *mut c_void,
            }),
        };
        let mut ts: AudioTimeStamp = unsafe { std::mem::zeroed() };
        ts.mSampleTime = p.pos;
        ts.mFlags = AudioTimeStampFlags::SampleTimeValid;
        let mut flags = AudioUnitRenderActionFlags(0);
        let ok = unsafe {
            AudioUnitRender(
                self.unit,
                &mut flags,
                NonNull::from(&mut ts),
                0,
                n as u32,
                NonNull::from(&mut list).cast(),
            )
        } == 0;
        p.pos += n as f64;
        if ok {
            // The plugin may hand back its own buffers.
            for (i, out) in [&mut *l, &mut *r].into_iter().enumerate() {
                let src = list.buffers[i].mData as *const f32;
                if !src.is_null() {
                    unsafe { std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), n) };
                }
            }
        }
    }

    fn latency(&self) -> usize {
        self.latency.load(Ordering::Relaxed)
    }

    fn reset(&self) {
        let mut p = self.proc.lock().unwrap();
        unsafe { AudioUnitReset(self.unit, kAudioUnitScope_Global, 0) };
        p.pos = 0.0;
    }

    /// The plugin's ClassInfo property list, as a binary plist.
    fn state(&self) -> Vec<u8> {
        let mut plist: *const c_void = std::ptr::null();
        let mut size = std::mem::size_of::<*const c_void>() as u32;
        let r = unsafe {
            AudioUnitGetProperty(
                self.unit,
                kAudioUnitProperty_ClassInfo,
                kAudioUnitScope_Global,
                0,
                NonNull::from(&mut plist).cast(),
                NonNull::from(&mut size),
            )
        };
        let Some(plist) = NonNull::new(plist as *mut CFType).filter(|_| r == 0) else {
            return Vec::new();
        };
        let plist = unsafe { CFRetained::from_raw(plist) };
        let data = unsafe {
            CFPropertyListCreateData(
                None,
                Some(&plist),
                CFPropertyListFormat::BinaryFormat_v1_0,
                0,
                std::ptr::null_mut(),
            )
        };
        data.map(|d| d.to_vec()).unwrap_or_default()
    }

    fn set_state(&self, state: &[u8]) -> Result<(), String> {
        let data = CFData::from_bytes(state);
        let plist = unsafe {
            CFPropertyListCreateWithData(
                None,
                Some(&data),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        }
        .ok_or("The saved settings are damaged.")?;
        let ptr = CFRetained::as_ptr(&plist).as_ptr() as *const c_void;
        if self.set(kAudioUnitProperty_ClassInfo, kAudioUnitScope_Global, &ptr) != 0 {
            return Err("The plugin didn't accept its saved settings.".into());
        }
        // Let the plugin's view know every parameter changed.
        let mut param = AudioUnitParameter {
            mAudioUnit: self.unit,
            mParameterID: kAUParameterListener_AnyParameter,
            mScope: kAudioUnitScope_Global,
            mElement: 0,
        };
        unsafe {
            AUParameterListenerNotify(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                NonNull::from(&mut param),
            )
        };
        Ok(())
    }

    fn open_editor(&self, title: &str) -> Option<Box<dyn Editor>> {
        let view = unsafe { self.cocoa_view() }.or_else(|| {
            let mtm = MainThreadMarker::new()?;
            let v =
                unsafe { AUGenericView::initWithAudioUnit(AUGenericView::alloc(mtm), self.unit) };
            Some(Retained::into_super(v))
        })?;
        let size = view.frame().size;
        let window = Window::new(title, size.width.max(50.0), size.height.max(50.0), false)?;
        let content = window.content_view()?;
        view.setFrameOrigin(NSPoint::new(0.0, 0.0));
        content.addSubview(&view);
        Some(Box::new(AuEditor { view, window }))
    }

    fn poll(&self) {
        let rate = self.proc.lock().unwrap().rate;
        if rate > 0.0 {
            self.read_latency(rate);
        }
    }
}

impl AuPlugin {
    /// The plugin's own Cocoa view, if it has one.
    unsafe fn cocoa_view(&self) -> Option<Retained<NSView>> {
        let mut size = 0u32;
        let r = unsafe {
            AudioUnitGetPropertyInfo(
                self.unit,
                kAudioUnitProperty_CocoaUI,
                kAudioUnitScope_Global,
                0,
                &mut size,
                std::ptr::null_mut(),
            )
        };
        if r != 0 || (size as usize) < std::mem::size_of::<AudioUnitCocoaViewInfo>() {
            return None;
        }
        // The struct ends with as many class names as fit in `size`; the first is used.
        let mut buf = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        let r = unsafe {
            AudioUnitGetProperty(
                self.unit,
                kAudioUnitProperty_CocoaUI,
                kAudioUnitScope_Global,
                0,
                NonNull::new(buf.as_mut_ptr() as *mut c_void)?,
                NonNull::from(&mut size),
            )
        };
        if r != 0 {
            return None;
        }
        let words = size as usize / std::mem::size_of::<usize>();
        // Owned references: released when these drop.
        let url: CFRetained<CFURL> =
            unsafe { CFRetained::from_raw(NonNull::new(buf[0] as *mut CFURL)?) };
        let classes: Vec<CFRetained<CFString>> = buf[1..words.max(1)]
            .iter()
            .filter_map(|&p| NonNull::new(p as *mut CFString))
            .map(|p| unsafe { CFRetained::from_raw(p) })
            .collect();
        let class_name = classes.first()?;
        // CFURL and NSURL, CFString and NSString are the same objects.
        let nsurl = unsafe { &*(CFRetained::as_ptr(&url).as_ptr() as *const NSURL) };
        let bundle = NSBundle::bundleWithURL(nsurl)?;
        let name = unsafe { &*(CFRetained::as_ptr(class_name).as_ptr() as *const NSString) };
        let class = bundle.classNamed(name)?;
        let factory: Option<Retained<AnyObject>> = unsafe { msg_send![class, new] };
        let factory = factory?;
        let view: Option<Retained<NSView>> = unsafe {
            msg_send![&factory, uiViewForAudioUnit: self.unit, withSize: NSSize::new(600.0, 400.0)]
        };
        view
    }
}

impl Drop for AuPlugin {
    fn drop(&mut self) {
        unsafe {
            if self.proc.lock().unwrap().initialized {
                AudioUnitUninitialize(self.unit);
            }
            AudioComponentInstanceDispose(self.unit);
            drop(Box::from_raw(self.input));
        }
    }
}

struct AuEditor {
    view: Retained<NSView>,
    window: Window,
}

impl Editor for AuEditor {
    fn is_open(&self) -> bool {
        self.window.is_open()
    }

    fn bring_to_front(&self) {
        self.window.bring_to_front();
    }

    /// The plugin may resize its view: the window follows.
    fn poll(&mut self) {
        let s = self.view.frame().size;
        if (s.width, s.height) != self.window.content_size() && s.width > 0.0 && s.height > 0.0 {
            self.window.set_content_size(s.width, s.height);
            self.view.setFrameOrigin(NSPoint::new(0.0, 0.0));
        }
    }
}

impl Drop for AuEditor {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
    }
}
