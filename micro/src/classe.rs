//! Classe COM du module : ce que Windows appelle pour le créer.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use crate::{apo, Guid, CLSID_MODULE};

pub(crate) const IID_IUNKNOWN: Guid = Guid::from_u128(0x00000000_0000_0000_C000_000000000046);
pub(crate) const IID_ICLASSFACTORY: Guid = Guid::from_u128(0x00000001_0000_0000_C000_000000000046);

pub(crate) const S_OK: i32 = 0;
pub(crate) const S_FALSE: i32 = 1;
pub(crate) const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
pub(crate) const E_POINTER: i32 = 0x8000_4003u32 as i32;
pub(crate) const CLASS_E_CLASSNOTAVAILABLE: i32 = 0x8004_0111u32 as i32;

// ───────────────────────── Fabrique de classe COM ─────────────────────────

#[repr(C)]
struct ClassFactory {
    vtbl: *const ClassFactoryVtbl,
}

#[repr(C)]
struct ClassFactoryVtbl {
    query_interface: unsafe extern "system" fn(*mut ClassFactory, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut ClassFactory) -> u32,
    release: unsafe extern "system" fn(*mut ClassFactory) -> u32,
    create_instance: unsafe extern "system" fn(*mut ClassFactory, *mut c_void, *const Guid, *mut *mut c_void) -> i32,
    lock_server: unsafe extern "system" fn(*mut ClassFactory, i32) -> i32,
}

struct SyncFactory(ClassFactory);
unsafe impl Sync for SyncFactory {}

static FACTORY_VTBL: ClassFactoryVtbl =
    ClassFactoryVtbl { query_interface: cf_query_interface, add_ref: cf_add_ref, release: cf_release, create_instance, lock_server };
static FACTORY: SyncFactory = SyncFactory(ClassFactory { vtbl: &FACTORY_VTBL });

unsafe extern "system" fn create_instance(_: *mut ClassFactory, outer: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    // Le moteur audio agrège ses modules : l'objet extérieur est accepté.
    apo::create_instance(outer, iid, ppv)
}

unsafe extern "system" fn cf_query_interface(this: *mut ClassFactory, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    if !iid.is_null() && (*iid == IID_IUNKNOWN || *iid == IID_ICLASSFACTORY) {
        *ppv = this as *mut c_void;
        S_OK
    } else {
        *ppv = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

// La fabrique est statique : le comptage de références est inutile.
unsafe extern "system" fn cf_add_ref(_: *mut ClassFactory) -> u32 {
    2
}

unsafe extern "system" fn cf_release(_: *mut ClassFactory) -> u32 {
    1
}

unsafe extern "system" fn lock_server(_: *mut ClassFactory, _: i32) -> i32 {
    S_OK
}

// ───────────────────────── Exports de la DLL ─────────────────────────

/// # Safety
/// Appelé par COM avec des pointeurs valides.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const Guid, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if clsid.is_null() || *clsid != CLSID_MODULE {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    cf_query_interface(&FACTORY.0 as *const ClassFactory as *mut ClassFactory, iid, ppv)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    if apo::APO_OBJECTS.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
