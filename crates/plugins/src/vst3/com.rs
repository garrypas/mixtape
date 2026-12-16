#![allow(non_snake_case)]
#![allow(clippy::unnecessary_cast)] // the SDK's enum types differ between macOS and Windows
//! The objects a VST3 host provides to plugins: the host application (which also creates
//! messages for plugins whose processor and controller talk to each other), memory streams for
//! settings, parameter changes for the processor, the component handler (edits made in the
//! controller or its window) and the plug frame (window resizing).

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use vst3::Steinberg::Vst::IAttributeList_::AttrID;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComWrapper, Interface};

fn same(a: *const TUID, iid: &[u8; 16]) -> bool {
    !a.is_null() && unsafe { std::slice::from_raw_parts(a as *const u8, 16) } == iid
}

pub fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) {
        *d = s as TChar;
        n += 1;
    }
    let end = n.min(dst.len().saturating_sub(1));
    if let Some(d) = dst.get_mut(end) {
        *d = 0;
    }
}

// ---------------------------------------------------------------- host application

pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        copy_wstring("Mixtape", unsafe { &mut *name });
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if obj.is_null() {
            return kInvalidArgument;
        }
        let made = if same(cid, &IMessage::IID) && same(iid, &IMessage::IID) {
            ComWrapper::new(Message {
                id: Mutex::new(None),
                attributes: ComWrapper::new(AttributeList::default()),
            })
            .to_com_ptr::<IMessage>()
            .map(|p| p.into_raw() as *mut c_void)
        } else if same(cid, &IAttributeList::IID) && same(iid, &IAttributeList::IID) {
            ComWrapper::new(AttributeList::default())
                .to_com_ptr::<IAttributeList>()
                .map(|p| p.into_raw() as *mut c_void)
        } else {
            None
        };
        unsafe {
            *obj = made.unwrap_or(std::ptr::null_mut());
        }
        if made.is_some() {
            kResultOk
        } else {
            kNoInterface
        }
    }
}

// ---------------------------------------------------------------- messages

pub struct Message {
    id: Mutex<Option<CString>>,
    attributes: ComWrapper<AttributeList>,
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        // The string lives as long as the message (or until the id changes), as in the SDK.
        self.id
            .lock()
            .unwrap()
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        *self.id.lock().unwrap() = (!id.is_null()).then(|| unsafe { CStr::from_ptr(id) }.into());
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attributes
            .as_com_ref::<IAttributeList>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

enum Attr {
    Int(i64),
    Float(f64),
    String(Vec<TChar>),
    Binary(Vec<u8>),
}

#[derive(Default)]
pub struct AttributeList {
    values: Mutex<HashMap<CString, Attr>>,
}

impl Class for AttributeList {
    type Interfaces = (IAttributeList,);
}

impl AttributeList {
    fn set(&self, id: AttrID, v: Attr) -> tresult {
        if id.is_null() {
            return kInvalidArgument;
        }
        let key = unsafe { CStr::from_ptr(id) }.into();
        self.values.lock().unwrap().insert(key, v);
        kResultOk
    }

    fn with<T>(&self, id: AttrID, f: impl FnOnce(&Attr) -> Option<T>) -> Option<T> {
        if id.is_null() {
            return None;
        }
        let key = unsafe { CStr::from_ptr(id) };
        self.values.lock().unwrap().get(key).and_then(f)
    }
}

impl IAttributeListTrait for AttributeList {
    unsafe fn setInt(&self, id: AttrID, value: int64) -> tresult {
        self.set(id, Attr::Int(value))
    }

    unsafe fn getInt(&self, id: AttrID, value: *mut int64) -> tresult {
        match self.with(id, |a| if let Attr::Int(v) = a { Some(*v) } else { None }) {
            Some(v) if !value.is_null() => {
                unsafe { *value = v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setFloat(&self, id: AttrID, value: f64) -> tresult {
        self.set(id, Attr::Float(value))
    }

    unsafe fn getFloat(&self, id: AttrID, value: *mut f64) -> tresult {
        match self.with(id, |a| {
            if let Attr::Float(v) = a {
                Some(*v)
            } else {
                None
            }
        }) {
            Some(v) if !value.is_null() => {
                unsafe { *value = v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setString(&self, id: AttrID, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut v = Vec::new();
        let mut i = 0;
        loop {
            let c = unsafe { *string.add(i) };
            v.push(c);
            if c == 0 {
                break;
            }
            i += 1;
        }
        self.set(id, Attr::String(v))
    }

    unsafe fn getString(&self, id: AttrID, string: *mut TChar, sizeInBytes: uint32) -> tresult {
        let cap = sizeInBytes as usize / std::mem::size_of::<TChar>();
        let got = self.with(id, |a| {
            if let Attr::String(s) = a {
                Some(s.clone())
            } else {
                None
            }
        });
        match got {
            Some(s) if !string.is_null() && cap > 0 => {
                let n = s.len().min(cap);
                unsafe {
                    std::ptr::copy_nonoverlapping(s.as_ptr(), string, n);
                    *string.add(n - 1) = 0;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setBinary(&self, id: AttrID, data: *const c_void, sizeInBytes: uint32) -> tresult {
        let bytes = if data.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(data as *const u8, sizeInBytes as usize) }.to_vec()
        };
        self.set(id, Attr::Binary(bytes))
    }

    unsafe fn getBinary(
        &self,
        id: AttrID,
        data: *mut *const c_void,
        sizeInBytes: *mut uint32,
    ) -> tresult {
        if id.is_null() || data.is_null() || sizeInBytes.is_null() {
            return kInvalidArgument;
        }
        let key = unsafe { CStr::from_ptr(id) };
        let values = self.values.lock().unwrap();
        match values.get(key) {
            // The pointer stays valid while the attribute is unchanged, as in the SDK.
            Some(Attr::Binary(b)) => {
                unsafe {
                    *data = b.as_ptr() as *const c_void;
                    *sizeInBytes = b.len() as uint32;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }
}

// ---------------------------------------------------------------- streams

/// An in-memory stream, for reading and writing a plugin's settings.
#[derive(Default)]
pub struct Stream {
    inner: Mutex<(Vec<u8>, usize)>,
}

impl Stream {
    pub fn new(bytes: Vec<u8>) -> ComWrapper<Stream> {
        ComWrapper::new(Stream {
            inner: Mutex::new((bytes, 0)),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.inner.lock().unwrap().0.clone()
    }
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(
        &self,
        buffer: *mut c_void,
        numBytes: int32,
        numBytesRead: *mut int32,
    ) -> tresult {
        let mut s = self.inner.lock().unwrap();
        let (data, pos) = &mut *s;
        let n = (numBytes.max(0) as usize).min(data.len().saturating_sub(*pos));
        if n > 0 && !buffer.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(data[*pos..].as_ptr(), buffer as *mut u8, n) };
        }
        *pos += n;
        if !numBytesRead.is_null() {
            unsafe { *numBytesRead = n as int32 };
        }
        kResultOk
    }

    unsafe fn write(
        &self,
        buffer: *mut c_void,
        numBytes: int32,
        numBytesWritten: *mut int32,
    ) -> tresult {
        if buffer.is_null() || numBytes < 0 {
            return kInvalidArgument;
        }
        let mut s = self.inner.lock().unwrap();
        let (data, pos) = &mut *s;
        let n = numBytes as usize;
        let src = unsafe { std::slice::from_raw_parts(buffer as *const u8, n) };
        if data.len() < *pos + n {
            data.resize(*pos + n, 0);
        }
        data[*pos..*pos + n].copy_from_slice(src);
        *pos += n;
        if !numBytesWritten.is_null() {
            unsafe { *numBytesWritten = n as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let mut s = self.inner.lock().unwrap();
        let (data, at) = &mut *s;
        let base = match mode as u32 {
            m if m == IBStream_::IStreamSeekMode_::kIBSeekSet as u32 => 0,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekCur as u32 => *at as i64,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekEnd as u32 => data.len() as i64,
            _ => return kInvalidArgument,
        };
        let new = base + pos;
        if new < 0 {
            return kInvalidArgument;
        }
        *at = new as usize;
        if !result.is_null() {
            unsafe { *result = new };
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        unsafe { *pos = self.inner.lock().unwrap().1 as int64 };
        kResultOk
    }
}

// ---------------------------------------------------------------- parameter changes

pub struct ParamQueue {
    id: ParamID,
    points: Mutex<Vec<(int32, ParamValue)>>,
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.points.lock().unwrap().len() as int32
    }

    unsafe fn getPoint(
        &self,
        index: int32,
        sampleOffset: *mut int32,
        value: *mut ParamValue,
    ) -> tresult {
        let points = self.points.lock().unwrap();
        let Some(&(o, v)) = points.get(index.max(0) as usize) else {
            return kInvalidArgument;
        };
        if !sampleOffset.is_null() {
            unsafe { *sampleOffset = o };
        }
        if !value.is_null() {
            unsafe { *value = v };
        }
        kResultOk
    }

    unsafe fn addPoint(
        &self,
        sampleOffset: int32,
        value: ParamValue,
        index: *mut int32,
    ) -> tresult {
        let mut points = self.points.lock().unwrap();
        points.push((sampleOffset, value));
        if !index.is_null() {
            unsafe { *index = points.len() as int32 - 1 };
        }
        kResultOk
    }
}

/// Parameter changes handed to the processor with a block: the edits made in the controller
/// since the last one.
#[derive(Default)]
pub struct ParamChanges {
    queues: Mutex<Vec<ComWrapper<ParamQueue>>>,
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl ParamChanges {
    /// Replace the contents with `edits` (latest value per parameter, at the block start).
    pub fn set(&self, edits: &[(ParamID, ParamValue)]) {
        let mut q = self.queues.lock().unwrap();
        q.clear();
        for &(id, v) in edits {
            match q.iter().find(|x| x.id == id) {
                Some(x) => *x.points.lock().unwrap() = vec![(0, v)],
                None => q.push(ComWrapper::new(ParamQueue {
                    id,
                    points: Mutex::new(vec![(0, v)]),
                })),
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.queues.lock().unwrap().is_empty()
    }
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.queues.lock().unwrap().len() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        let q = self.queues.lock().unwrap();
        q.get(index.max(0) as usize)
            .and_then(|x| x.as_com_ref::<IParamValueQueue>())
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        let id = unsafe { *id };
        let mut q = self.queues.lock().unwrap();
        let i = match q.iter().position(|x| x.id == id) {
            Some(i) => i,
            None => {
                q.push(ComWrapper::new(ParamQueue {
                    id,
                    points: Mutex::new(Vec::new()),
                }));
                q.len() - 1
            }
        };
        if !index.is_null() {
            unsafe { *index = i as int32 };
        }
        q[i].as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

// ---------------------------------------------------------------- component handler

/// Receives edits made in the plugin's controller (its window), to pass to the processor.
#[derive(Default)]
pub struct Handler {
    pub edits: Mutex<Vec<(ParamID, ParamValue)>>,
    /// `RestartFlags` the plugin asked for, handled on the main thread.
    pub restart: AtomicI32,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, valueNormalized: ParamValue) -> tresult {
        self.edits.lock().unwrap().push((id, valueNormalized));
        kResultOk
    }

    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.restart.fetch_or(flags, Ordering::Relaxed);
        kResultOk
    }
}

// ---------------------------------------------------------------- plug frame

/// Lets the plugin's view resize its window.
pub struct Frame {
    /// Resizes the window's content area (main thread).
    pub resize: Mutex<Option<crate::window::Resizer>>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, newSize: *mut ViewRect) -> tresult {
        if view.is_null() || newSize.is_null() {
            return kInvalidArgument;
        }
        let r = unsafe { *newSize };
        if let Some(f) = &*self.resize.lock().unwrap() {
            f(r.right - r.left, r.bottom - r.top);
        }
        unsafe {
            let view = vst3::ComRef::from_raw(view).unwrap();
            view.onSize(newSize);
        }
        kResultOk
    }
}
