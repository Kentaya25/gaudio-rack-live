//! Objets COM fournis par l'hôte aux plugins : application hôte, messages,
//! flux mémoire pour les états, files de paramètres, gestionnaire d'édition.

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComWrapper, Interface};

use super::{copy_to_tchar, guid_eq};

// ---------------------------------------------------------------------------
// Application hôte
// ---------------------------------------------------------------------------

pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication, IPlugInterfaceSupport);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        copy_to_tchar("Gaudio Rack Live", &mut *name);
        vst3::Steinberg::kResultOk
    }

    unsafe fn createInstance(&self, cid: *mut TUID, iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        if obj.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        *obj = std::ptr::null_mut();
        if guid_eq(cid, &IMessage::IID) && guid_eq(iid, &IMessage::IID) {
            let m = ComWrapper::new(Message::default());
            if let Some(p) = m.to_com_ptr::<IMessage>() {
                *obj = p.into_raw() as *mut c_void;
                return vst3::Steinberg::kResultOk;
            }
        }
        if guid_eq(cid, &IAttributeList::IID) && guid_eq(iid, &IAttributeList::IID) {
            let a = ComWrapper::new(AttrList::default());
            if let Some(p) = a.to_com_ptr::<IAttributeList>() {
                *obj = p.into_raw() as *mut c_void;
                return vst3::Steinberg::kResultOk;
            }
        }
        vst3::Steinberg::kResultFalse
    }
}

impl IPlugInterfaceSupportTrait for HostApp {
    unsafe fn isPlugInterfaceSupported(&self, iid: *const TUID) -> tresult {
        let supported: [&[u8; 16]; 6] = [
            &IComponent::IID,
            &IAudioProcessor::IID,
            &IEditController::IID,
            &IConnectionPoint::IID,
            &IComponentHandler::IID,
            &IPlugView::IID,
        ];
        if supported.iter().any(|g| guid_eq(iid, g)) {
            vst3::Steinberg::kResultTrue
        } else {
            vst3::Steinberg::kResultFalse
        }
    }
}

// ---------------------------------------------------------------------------
// Messages et listes d'attributs (communication processeur <-> contrôleur)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Message {
    id: Mutex<Option<std::ffi::CString>>,
    attrs: Mutex<Option<ComWrapper<AttrList>>>,
}

unsafe impl Send for Message {}
unsafe impl Sync for Message {}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        match &*self.id.lock() {
            Some(s) => s.as_ptr(),
            None => std::ptr::null(),
        }
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        *self.id.lock() = if id.is_null() { None } else { Some(CStr::from_ptr(id).to_owned()) };
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        let mut g = self.attrs.lock();
        let w = g.get_or_insert_with(|| ComWrapper::new(AttrList::default()));
        // Pas d'addRef : le pointeur appartient au message (convention VST3).
        match w.as_com_ref::<IAttributeList>() {
            Some(r) => r.as_ptr(),
            None => std::ptr::null_mut(),
        }
    }
}

enum Attr {
    Int(i64),
    Float(f64),
    Str(Vec<u16>),
    Bin(Vec<u8>),
}

#[derive(Default)]
pub struct AttrList {
    map: Mutex<HashMap<Vec<u8>, Attr>>,
}

impl Class for AttrList {
    type Interfaces = (IAttributeList,);
}

unsafe fn key(id: IAttributeList_::AttrID) -> Option<Vec<u8>> {
    if id.is_null() {
        None
    } else {
        Some(CStr::from_ptr(id).to_bytes().to_vec())
    }
}

impl IAttributeListTrait for AttrList {
    unsafe fn setInt(&self, id: IAttributeList_::AttrID, value: int64) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        self.map.lock().insert(k, Attr::Int(value));
        vst3::Steinberg::kResultOk
    }
    unsafe fn getInt(&self, id: IAttributeList_::AttrID, value: *mut int64) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        match self.map.lock().get(&k) {
            Some(Attr::Int(v)) if !value.is_null() => {
                *value = *v;
                vst3::Steinberg::kResultOk
            }
            _ => vst3::Steinberg::kResultFalse,
        }
    }
    unsafe fn setFloat(&self, id: IAttributeList_::AttrID, value: f64) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        self.map.lock().insert(k, Attr::Float(value));
        vst3::Steinberg::kResultOk
    }
    unsafe fn getFloat(&self, id: IAttributeList_::AttrID, value: *mut f64) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        match self.map.lock().get(&k) {
            Some(Attr::Float(v)) if !value.is_null() => {
                *value = *v;
                vst3::Steinberg::kResultOk
            }
            _ => vst3::Steinberg::kResultFalse,
        }
    }
    unsafe fn setString(&self, id: IAttributeList_::AttrID, string: *const TChar) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        if string.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        let mut v = Vec::new();
        let mut i = 0;
        while *string.add(i) != 0 {
            v.push(*string.add(i));
            i += 1;
        }
        self.map.lock().insert(k, Attr::Str(v));
        vst3::Steinberg::kResultOk
    }
    unsafe fn getString(&self, id: IAttributeList_::AttrID, string: *mut TChar, size_in_bytes: uint32) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        match self.map.lock().get(&k) {
            Some(Attr::Str(v)) if !string.is_null() && size_in_bytes >= 2 => {
                let cap = (size_in_bytes as usize / 2).saturating_sub(1);
                let n = v.len().min(cap);
                std::ptr::copy_nonoverlapping(v.as_ptr(), string, n);
                *string.add(n) = 0;
                vst3::Steinberg::kResultOk
            }
            _ => vst3::Steinberg::kResultFalse,
        }
    }
    unsafe fn setBinary(&self, id: IAttributeList_::AttrID, data: *const c_void, size: uint32) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        let v = if data.is_null() || size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(data as *const u8, size as usize).to_vec()
        };
        self.map.lock().insert(k, Attr::Bin(v));
        vst3::Steinberg::kResultOk
    }
    unsafe fn getBinary(&self, id: IAttributeList_::AttrID, data: *mut *const c_void, size: *mut uint32) -> tresult {
        let Some(k) = key(id) else { return vst3::Steinberg::kInvalidArgument };
        match self.map.lock().get(&k) {
            Some(Attr::Bin(v)) if !data.is_null() && !size.is_null() => {
                // Le Vec reste en place tant que l'attribut n'est pas remplacé.
                *data = v.as_ptr() as *const c_void;
                *size = v.len() as uint32;
                vst3::Steinberg::kResultOk
            }
            _ => vst3::Steinberg::kResultFalse,
        }
    }
}

// ---------------------------------------------------------------------------
// Flux mémoire (sauvegarde / restauration des états de plugin)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct MemoryStream {
    inner: Mutex<(Vec<u8>, usize)>,
}

impl Class for MemoryStream {
    type Interfaces = (IBStream,);
}

impl MemoryStream {
    pub fn with_data(data: Vec<u8>) -> ComWrapper<MemoryStream> {
        ComWrapper::new(MemoryStream { inner: Mutex::new((data, 0)) })
    }
    pub fn empty() -> ComWrapper<MemoryStream> {
        ComWrapper::new(MemoryStream::default())
    }
    pub fn data(&self) -> Vec<u8> {
        self.inner.lock().0.clone()
    }
    pub fn rewind(&self) {
        self.inner.lock().1 = 0;
    }
}

impl IBStreamTrait for MemoryStream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: int32, num_read: *mut int32) -> tresult {
        let mut g = self.inner.lock();
        let (data, pos) = &mut *g;
        let n = (num_bytes.max(0) as usize).min(data.len().saturating_sub(*pos));
        if n > 0 && !buffer.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr().add(*pos), buffer as *mut u8, n);
        }
        *pos += n;
        if !num_read.is_null() {
            *num_read = n as int32;
        }
        vst3::Steinberg::kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, num_bytes: int32, num_written: *mut int32) -> tresult {
        let mut g = self.inner.lock();
        let (data, pos) = &mut *g;
        let n = num_bytes.max(0) as usize;
        if buffer.is_null() && n > 0 {
            return vst3::Steinberg::kInvalidArgument;
        }
        if data.len() < *pos + n {
            data.resize(*pos + n, 0);
        }
        if n > 0 {
            std::ptr::copy_nonoverlapping(buffer as *const u8, data.as_mut_ptr().add(*pos), n);
        }
        *pos += n;
        if !num_written.is_null() {
            *num_written = n as int32;
        }
        vst3::Steinberg::kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let mut g = self.inner.lock();
        let (data, cur) = &mut *g;
        let base: i64 = match mode {
            m if m == IBStream_::IStreamSeekMode_::kIBSeekSet as int32 => 0,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekCur as int32 => *cur as i64,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekEnd as int32 => data.len() as i64,
            _ => return vst3::Steinberg::kInvalidArgument,
        };
        let np = base + pos;
        if np < 0 {
            return vst3::Steinberg::kInvalidArgument;
        }
        *cur = np as usize;
        if !result.is_null() {
            *result = np;
        }
        vst3::Steinberg::kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        *pos = self.inner.lock().1 as int64;
        vst3::Steinberg::kResultOk
    }
}

// ---------------------------------------------------------------------------
// Changements de paramètres pour process() — aucune allocation en temps réel
// ---------------------------------------------------------------------------

pub const MAX_POINTS: usize = 32;
pub const MAX_QUEUES: usize = 128;

pub struct ParamQueue {
    id: UnsafeCell<ParamID>,
    points: UnsafeCell<[(int32, ParamValue); MAX_POINTS]>,
    len: UnsafeCell<usize>,
}

// Utilisé uniquement depuis le thread audio, pendant process().
unsafe impl Send for ParamQueue {}
unsafe impl Sync for ParamQueue {}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        *self.id.get()
    }
    unsafe fn getPointCount(&self) -> int32 {
        *self.len.get() as int32
    }
    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        let len = *self.len.get();
        if index < 0 || index as usize >= len || offset.is_null() || value.is_null() {
            return vst3::Steinberg::kResultFalse;
        }
        let (o, v) = (*self.points.get())[index as usize];
        *offset = o;
        *value = v;
        vst3::Steinberg::kResultTrue
    }
    unsafe fn addPoint(&self, offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        let len = &mut *self.len.get();
        let pts = &mut *self.points.get();
        // Remplace le point s'il existe déjà au même offset.
        if let Some(i) = pts[..*len].iter().position(|p| p.0 == offset) {
            pts[i].1 = value;
            if !index.is_null() {
                *index = i as int32;
            }
            return vst3::Steinberg::kResultOk;
        }
        if *len >= MAX_POINTS {
            // Plein : on écrase le dernier point (on garde la valeur la plus récente).
            pts[MAX_POINTS - 1] = (offset, value);
            if !index.is_null() {
                *index = (MAX_POINTS - 1) as int32;
            }
            return vst3::Steinberg::kResultOk;
        }
        pts[*len] = (offset, value);
        if !index.is_null() {
            *index = *len as int32;
        }
        *len += 1;
        vst3::Steinberg::kResultOk
    }
}

pub struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    ptrs: Vec<*mut IParamValueQueue>,
    used: UnsafeCell<usize>,
}

unsafe impl Send for ParamChanges {}
unsafe impl Sync for ParamChanges {}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl ParamChanges {
    pub fn new() -> ComWrapper<ParamChanges> {
        let queues: Vec<_> = (0..MAX_QUEUES)
            .map(|_| {
                ComWrapper::new(ParamQueue {
                    id: UnsafeCell::new(0),
                    points: UnsafeCell::new([(0, 0.0); MAX_POINTS]),
                    len: UnsafeCell::new(0),
                })
            })
            .collect();
        let ptrs = queues
            .iter()
            .map(|q| q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr())
            .collect();
        ComWrapper::new(ParamChanges { queues, ptrs, used: UnsafeCell::new(0) })
    }

    /// Thread audio uniquement.
    pub fn clear(&self) {
        unsafe { *self.used.get() = 0 };
    }

    pub fn is_empty(&self) -> bool {
        unsafe { *self.used.get() == 0 }
    }

    /// Thread audio uniquement.
    pub fn push(&self, id: ParamID, offset: i32, value: f64) {
        unsafe {
            let mut idx = 0;
            let q = self.addParameterData(&id, &mut idx);
            if let Some(q) = vst3::ComRef::from_raw(q) {
                let mut i = 0;
                q.addPoint(offset, value, &mut i);
            }
        }
    }

    /// Thread audio uniquement : parcourt les dernières valeurs de chaque paramètre.
    pub fn for_each_last(&self, mut f: impl FnMut(ParamID, f64)) {
        unsafe {
            let used = *self.used.get();
            for q in &self.queues[..used] {
                let len = *q.len.get();
                if len > 0 {
                    let pts = &*q.points.get();
                    f(*q.id.get(), pts[len - 1].1);
                }
            }
        }
    }
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        *self.used.get() as int32
    }
    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= *self.used.get() {
            return std::ptr::null_mut();
        }
        self.ptrs[index as usize]
    }
    unsafe fn addParameterData(&self, id: *const ParamID, index: *mut int32) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        let id = *id;
        let used = &mut *self.used.get();
        for i in 0..*used {
            if *self.queues[i].id.get() == id {
                if !index.is_null() {
                    *index = i as int32;
                }
                return self.ptrs[i];
            }
        }
        if *used >= MAX_QUEUES {
            return std::ptr::null_mut();
        }
        let q = &self.queues[*used];
        *q.id.get() = id;
        *q.len.get() = 0;
        if !index.is_null() {
            *index = *used as int32;
        }
        *used += 1;
        self.ptrs[*used - 1]
    }
}

/// Liste d'événements vide (pas de MIDI vers les effets dans cette version).
pub struct EmptyEvents;

impl Class for EmptyEvents {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EmptyEvents {
    unsafe fn getEventCount(&self) -> int32 {
        0
    }
    unsafe fn getEvent(&self, _index: int32, _e: *mut Event) -> tresult {
        vst3::Steinberg::kResultFalse
    }
    unsafe fn addEvent(&self, _e: *mut Event) -> tresult {
        vst3::Steinberg::kResultOk
    }
}

// ---------------------------------------------------------------------------
// Gestionnaire d'édition : reçoit les mouvements de boutons de l'interface du
// plugin et les transmet au processeur audio via une file sans verrou.
// ---------------------------------------------------------------------------

pub struct SlotShared {
    /// Changements de paramètres interface -> audio.
    pub to_audio: Mutex<rtrb::Producer<(ParamID, f64)>>,
    /// Vrai quand un slot audio consomme `to_audio`.
    pub active: std::sync::atomic::AtomicBool,
    /// Réglages faits pendant que l'audio est arrêté, appliqués au redémarrage.
    pub pending: Mutex<Vec<(ParamID, f64)>>,
    /// Drapeaux restartComponent en attente de traitement par l'interface.
    pub restart_flags: AtomicI32,
    /// Compteur de modifications (pour savoir si l'état a changé).
    pub edits: AtomicUsize,
}

pub struct ComponentHandler {
    pub shared: Arc<SlotShared>,
}

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        if self.shared.active.load(Ordering::Acquire) {
            let _ = self.shared.to_audio.lock().push((id, value));
        } else {
            let mut p = self.shared.pending.lock();
            p.retain(|(i, _)| *i != id);
            p.push((id, value));
        }
        self.shared.edits.fetch_add(1, Ordering::Relaxed);
        vst3::Steinberg::kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.shared.restart_flags.fetch_or(flags, Ordering::AcqRel);
        vst3::Steinberg::kResultOk
    }
}
