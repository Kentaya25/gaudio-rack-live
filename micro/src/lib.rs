//! Sortie « Micro Windows » de Gaudio Rack Live.
//!
//! Cette bibliothèque sert deux fois :
//! - compilée en DLL, c'est le module que Windows charge sur l'entrée choisie ([`apo`]) ;
//! - liée à Rack Live, elle fournit la liaison audio ([`lien`]) et l'installation ([`installation`]).

#![cfg(all(windows, target_arch = "x86_64"))]

pub mod apo;
pub mod installation;
mod journal;
pub mod lien;
mod registre;

/// Les essais qui changent des variables d'environnement ou le registre passent un par un.
#[cfg(test)]
pub(crate) static UN_PAR_UN: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::ffi::c_void;
use std::fmt;
use std::sync::atomic::Ordering;

/// Classe COM du module.
pub const CLSID_MODULE: Guid = Guid::from_u128(0x6E4C1B92_83DF_4A67_9D15_C27A50E8F341);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const fn from_u128(v: u128) -> Self {
        Guid {
            data1: (v >> 96) as u32,
            data2: ((v >> 80) & 0xffff) as u16,
            data3: ((v >> 64) & 0xffff) as u16,
            data4: (v as u64).to_be_bytes(),
        }
    }

    /// Accepte `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` avec ou sans accolades.
    pub fn parse(s: &str) -> Option<Self> {
        let hex: String = s.trim().trim_start_matches('{').trim_end_matches('}').chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 {
            return None;
        }
        u128::from_str_radix(&hex, 16).ok().map(Self::from_u128)
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = &self.data4;
        write!(
            f,
            "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            self.data1, self.data2, self.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        )
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

const IID_IUNKNOWN: Guid = Guid::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_ICLASSFACTORY: Guid = Guid::from_u128(0x00000001_0000_0000_C000_000000000046);

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: i32 = 0x8004_0111u32 as i32;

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
