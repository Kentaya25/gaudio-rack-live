//! Module de traitement chargé par Windows (« APO », Audio Processing Object) sur une **entrée**.
//!
//! Windows le place dans son moteur audio (`audiodg.exe`) comme dernier effet (EFX) de l'entrée choisie :
//! toutes les applis qui ouvrent ce micro reçoivent ce qu'il rend. Il remplace le son capté par celui
//! de Gaudio Rack Live, et met le son brut à la disposition de Rack Live (micro unique).
//!
//! L'enveloppe COM vient de Gaudio FIR DSP, où le même genre de module corrige une sortie.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::*};

use crate::journal::noter as log;
use crate::lien::{self, Emetteur, Etat, Lecteur, Lien, Sens};
use crate::{Guid, CLSID_MODULE, IID_IUNKNOWN};

pub const IID_IAUDIOPROCESSINGOBJECT: Guid = Guid::from_u128(0xFD7F2B29_24D0_4B5C_B177_592C39F9CA10);
const IID_RT: Guid = Guid::from_u128(0x9E1D6A6D_DDBC_4E95_A4C7_AD64BA37846C);
const IID_CONFIGURATION: Guid = Guid::from_u128(0x0E5ED805_ABA6_49C3_8F9A_2B8C889C4FA8);
const IID_SYSTEM_EFFECTS: Guid = Guid::from_u128(0x5FA00F27_ADD6_499A_8A9D_6B98521FA75B);
const IID_SYSTEM_EFFECTS2: Guid = Guid::from_u128(0xBAFE99D2_7436_44CE_9E0E_4D89AFBFFF56);
const SUBTYPE_IEEE_FLOAT: Guid = Guid::from_u128(0x00000003_0000_0010_8000_00AA00389B71);

/// APO_FLAG_INPLACE | SAMPLESPERFRAME_MUST_MATCH | FRAMESPERSECOND_MUST_MATCH | BITSPERSAMPLE_MUST_MATCH.
pub const APO_FLAGS: u32 = 0x1 | 0x2 | 0x4 | 0x8;

const S_OK: i32 = 0;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;
const APOERR_ALREADY_UNLOCKED: i32 = 0x887D_0006u32 as i32;
const APOERR_FORMAT_NOT_SUPPORTED: i32 = 0x887D_0003u32 as i32;
const APOERR_NUM_CONNECTIONS_INVALID: i32 = 0x887D_0007u32 as i32;

const BUFFER_SILENT: u32 = 2;
const BUFFER_VALID: u32 = 1;

pub static APO_OBJECTS: AtomicI32 = AtomicI32::new(0);

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemAlloc(cb: usize) -> *mut c_void;
    fn PropVariantClear(v: *mut PropVariant) -> i32;
}

// ───────────────────────── Structures Windows ─────────────────────────

#[repr(C)]
struct ConnectionProperty {
    buffer: usize,
    valid_frames: u32,
    flags: u32,
    signature: u32,
}

#[repr(C)]
struct ConnectionDescriptor {
    kind: u32,
    buffer: usize,
    max_frames: u32,
    format: *mut MediaType,
    signature: u32,
}

#[repr(C)]
struct UncompressedFormat {
    format_type: Guid,
    samples_per_frame: u32,
    bytes_per_container: u32,
    valid_bits: u32,
    frames_per_second: f32,
    channel_mask: u32,
}

#[repr(C)]
struct MediaType {
    vtbl: *const MediaTypeVtbl,
}

#[repr(C)]
struct MediaTypeVtbl {
    query_interface: unsafe extern "system" fn(*mut MediaType, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut MediaType) -> u32,
    release: unsafe extern "system" fn(*mut MediaType) -> u32,
    is_compressed_format: unsafe extern "system" fn(*mut MediaType, *mut i32) -> i32,
    is_equal: unsafe extern "system" fn(*mut MediaType, *mut MediaType, *mut u32) -> i32,
    get_audio_format: unsafe extern "system" fn(*mut MediaType) -> *const c_void,
    get_uncompressed_audio_format: unsafe extern "system" fn(*mut MediaType, *mut UncompressedFormat) -> i32,
}

/// (voies, fréquence) si le format est en flottants 32 bits.
unsafe fn float_format(mt: *mut MediaType) -> Option<(usize, f64)> {
    if mt.is_null() {
        return None;
    }
    let mut f: UncompressedFormat = std::mem::zeroed();
    if ((*(*mt).vtbl).get_uncompressed_audio_format)(mt, &mut f) < 0 {
        return None;
    }
    (f.format_type == SUBTYPE_IEEE_FLOAT && f.bytes_per_container == 4 && f.samples_per_frame > 0)
        .then_some((f.samples_per_frame as usize, f.frames_per_second as f64))
}

#[repr(C)]
struct RegProperties {
    clsid: Guid,
    flags: u32,
    friendly_name: [u16; 256],
    copyright: [u16; 256],
    major_version: u32,
    minor_version: u32,
    min_input_connections: u32,
    max_input_connections: u32,
    min_output_connections: u32,
    max_output_connections: u32,
    max_instances: u32,
    num_apo_interfaces: u32,
    apo_interfaces: [Guid; 1],
}

// ───────────────────────── Objet COM (4 interfaces) ─────────────────────────

#[repr(C)]
struct ApoVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    reset: unsafe extern "system" fn(*mut c_void) -> i32,
    get_latency: unsafe extern "system" fn(*mut c_void, *mut i64) -> i32,
    get_registration_properties: unsafe extern "system" fn(*mut c_void, *mut *mut RegProperties) -> i32,
    initialize: unsafe extern "system" fn(*mut c_void, u32, *const u8) -> i32,
    is_input_format_supported: unsafe extern "system" fn(*mut c_void, *mut MediaType, *mut MediaType, *mut *mut MediaType) -> i32,
    is_output_format_supported: unsafe extern "system" fn(*mut c_void, *mut MediaType, *mut MediaType, *mut *mut MediaType) -> i32,
    get_input_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

#[repr(C)]
struct RtVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    apo_process: unsafe extern "system" fn(*mut c_void, u32, *mut *mut ConnectionProperty, u32, *mut *mut ConnectionProperty),
    calc_input_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
    calc_output_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
}

#[repr(C)]
struct ConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    lock_for_process:
        unsafe extern "system" fn(*mut c_void, u32, *mut *mut ConnectionDescriptor, u32, *mut *mut ConnectionDescriptor) -> i32,
    unlock_for_process: unsafe extern "system" fn(*mut c_void) -> i32,
}

#[repr(C)]
struct Fx2Vtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_effects_list: unsafe extern "system" fn(*mut c_void, *mut *mut Guid, *mut u32, *mut c_void) -> i32,
}

#[repr(C)]
struct InnerVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// IUnknown d'un objet COM quelconque (l'objet « extérieur » du moteur audio).
#[repr(C)]
struct RawUnknown {
    vtbl: *const InnerVtbl,
}

/// Un pointeur de table par interface : COM passe à chaque méthode l'adresse du pointeur de son interface.
///
/// Le moteur audio de Windows **agrège** ses modules : il crée l'objet avec son propre IUnknown
/// (« extérieur ») et reçoit notre IUnknown « intérieur » (non délégant). Les IUnknown de nos interfaces
/// délèguent alors à l'extérieur, comme l'exigent les règles d'agrégation COM.
#[repr(C)]
pub struct ApoObject {
    apo: *const ApoVtbl,
    rt: *const RtVtbl,
    cfg: *const ConfigVtbl,
    fx2: *const Fx2Vtbl,
    inner: *const InnerVtbl,
    outer: *mut RawUnknown,
    refs: AtomicU32,
    state: UnsafeCell<Apo>,
}

const OFF_APO: usize = 0;
const OFF_RT: usize = 8;
const OFF_CFG: usize = 16;
const OFF_FX2: usize = 24;
const OFF_INNER: usize = 32;

unsafe fn obj(this: *mut c_void, offset: usize) -> *mut ApoObject {
    (this as *mut u8).sub(offset) as *mut ApoObject
}

fn create(outer: *mut RawUnknown) -> *mut ApoObject {
    APO_OBJECTS.fetch_add(1, SeqCst);
    Box::into_raw(Box::new(ApoObject {
        apo: &APO_VTBL,
        rt: &RT_VTBL,
        cfg: &CFG_VTBL,
        fx2: &FX2_VTBL,
        inner: &INNER_VTBL,
        outer,
        refs: AtomicU32::new(1),
        state: UnsafeCell::new(Apo::default()),
    }))
}

/// Pour la fabrique de classe. Avec un objet extérieur, seule l'interface IUnknown (intérieure) peut être demandée.
pub unsafe fn create_instance(outer: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if ppv.is_null() || iid.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !outer.is_null() && *iid != IID_IUNKNOWN {
        return E_NOINTERFACE;
    }
    let o = match catch_unwind(|| create(outer as *mut RawUnknown)) {
        Ok(o) => o,
        Err(_) => return E_OUTOFMEMORY,
    };
    if !outer.is_null() {
        *ppv = (o as *mut u8).add(OFF_INNER) as *mut c_void; // référence de création = celle de l'extérieur
        return S_OK;
    }
    let hr = qi(o, iid, ppv);
    release_obj(o); // la référence de création ; il reste celle prise par qi en cas de succès
    hr
}

// IUnknown intérieur (non délégant) : gère la durée de vie de l'objet.
unsafe extern "system" fn inner_qi(this: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    let o = obj(this, OFF_INNER);
    if !iid.is_null() && *iid == IID_IUNKNOWN && !ppv.is_null() {
        (*o).refs.fetch_add(1, SeqCst);
        *ppv = this;
        return S_OK;
    }
    qi(o, iid, ppv)
}
unsafe extern "system" fn inner_add_ref(this: *mut c_void) -> u32 {
    (*obj(this, OFF_INNER)).refs.fetch_add(1, SeqCst) + 1
}
unsafe extern "system" fn inner_release(this: *mut c_void) -> u32 {
    release_obj(obj(this, OFF_INNER))
}
static INNER_VTBL: InnerVtbl = InnerVtbl { query_interface: inner_qi, add_ref: inner_add_ref, release: inner_release };

/// Interfaces non délégantes : renvoie le pointeur demandé et prend une référence **via l'interface**
/// (donc sur l'objet extérieur s'il y en a un).
unsafe fn qi(o: *mut ApoObject, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if iid.is_null() {
        return E_POINTER;
    }
    let iid = *iid;
    let base = o as *mut u8;
    let p = if iid == IID_IUNKNOWN && (*o).outer.is_null() || iid == IID_IAUDIOPROCESSINGOBJECT || iid == IID_SYSTEM_EFFECTS {
        base.add(OFF_APO)
    } else if iid == IID_RT {
        base.add(OFF_RT)
    } else if iid == IID_CONFIGURATION {
        base.add(OFF_CFG)
    } else if iid == IID_SYSTEM_EFFECTS2 {
        base.add(OFF_FX2)
    } else {
        return E_NOINTERFACE;
    };
    add_ref_obj(o);
    *ppv = p as *mut c_void;
    S_OK
}

/// AddRef/Release « publics » : délégués à l'objet extérieur quand le module est agrégé.
unsafe fn add_ref_obj(o: *mut ApoObject) -> u32 {
    let outer = (*o).outer;
    if outer.is_null() {
        (*o).refs.fetch_add(1, SeqCst) + 1
    } else {
        ((*(*outer).vtbl).add_ref)(outer as *mut c_void)
    }
}

unsafe fn release_public(o: *mut ApoObject) -> u32 {
    let outer = (*o).outer;
    if outer.is_null() {
        release_obj(o)
    } else {
        ((*(*outer).vtbl).release)(outer as *mut c_void)
    }
}

unsafe fn qi_public(o: *mut ApoObject, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    let outer = (*o).outer;
    if outer.is_null() {
        qi(o, iid, ppv)
    } else {
        ((*(*outer).vtbl).query_interface)(outer as *mut c_void, iid, ppv)
    }
}

unsafe fn release_obj(o: *mut ApoObject) -> u32 {
    let left = (*o).refs.fetch_sub(1, SeqCst) - 1;
    if left == 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(o))));
        APO_OBJECTS.fetch_sub(1, SeqCst);
    }
    left
}

macro_rules! iunknown {
    ($qi:ident, $add:ident, $rel:ident, $off:expr) => {
        unsafe extern "system" fn $qi(this: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> i32 {
            qi_public(obj(this, $off), iid, ppv)
        }
        unsafe extern "system" fn $add(this: *mut c_void) -> u32 {
            add_ref_obj(obj(this, $off))
        }
        unsafe extern "system" fn $rel(this: *mut c_void) -> u32 {
            release_public(obj(this, $off))
        }
    };
}
iunknown!(apo_qi, apo_add_ref, apo_release, OFF_APO);
iunknown!(rt_qi, rt_add_ref, rt_release, OFF_RT);
iunknown!(cfg_qi, cfg_add_ref, cfg_release, OFF_CFG);
iunknown!(fx2_qi, fx2_add_ref, fx2_release, OFF_FX2);

static APO_VTBL: ApoVtbl = ApoVtbl {
    query_interface: apo_qi,
    add_ref: apo_add_ref,
    release: apo_release,
    reset,
    get_latency,
    get_registration_properties,
    initialize,
    is_input_format_supported: is_format_supported,
    is_output_format_supported: is_format_supported,
    get_input_channel_count,
};
static RT_VTBL: RtVtbl = RtVtbl {
    query_interface: rt_qi,
    add_ref: rt_add_ref,
    release: rt_release,
    apo_process,
    calc_input_frames,
    calc_output_frames,
};
static CFG_VTBL: ConfigVtbl = ConfigVtbl {
    query_interface: cfg_qi,
    add_ref: cfg_add_ref,
    release: cfg_release,
    lock_for_process,
    unlock_for_process,
};
static FX2_VTBL: Fx2Vtbl =
    Fx2Vtbl { query_interface: fx2_qi, add_ref: fx2_add_ref, release: fx2_release, get_effects_list };

unsafe fn state<'a>(this: *mut c_void, off: usize) -> &'a mut Apo {
    &mut *(*obj(this, off)).state.get()
}

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

// ───────────────────────── État et moteur ─────────────────────────

/// Durée des fondus entre le son de Rack Live et le micro brut.
const FONDU_S: f64 = 0.005;

struct Engine {
    lien: std::sync::Arc<Lien>,
    traite: Lecteur,
    brut: Emetteur,
    /// Identifiant de cette instance : seule la dernière ouverte alimente la voie « brut ».
    moi: u32,
    channels: usize,
    max_frames: usize,
    pas: f32,
    gain_traite: f32,
    gain_brut: f32,
    tl: Vec<f32>,
    tr: Vec<f32>,
    bl: Vec<f32>,
    br: Vec<f32>,
}

#[derive(Default)]
pub struct Apo {
    engine: Option<Engine>,
    channels: u32,
    /// Entrée Windows servie (« {…} »), donnée par Windows à l'initialisation.
    entree: Option<String>,
}

static INSTANCES: AtomicU32 = AtomicU32::new(1);

impl Engine {
    fn new(lien: std::sync::Arc<Lien>, channels: usize, rate: f64, max_frames: usize) -> Engine {
        let moi = INSTANCES.fetch_add(1, Relaxed);
        lien.prendre_propriete(moi);
        let vide = || vec![0.0f32; max_frames];
        Engine {
            traite: Lecteur::nouveau(lien.clone(), Sens::Traite, rate),
            brut: Emetteur::nouveau(lien.clone(), Sens::Brut, rate as u32),
            lien,
            moi,
            channels,
            max_frames,
            pas: (1.0 / (FONDU_S * rate)) as f32,
            gain_traite: 0.0,
            gain_brut: 0.0,
            tl: vide(),
            tr: vide(),
            bl: vide(),
            br: vide(),
        }
    }

    /// Thread temps réel : aucune allocation, aucun verrou, aucune entrée/sortie.
    /// `input` et `output` peuvent être le même tampon.
    unsafe fn process(&mut self, input: *const f32, output: *mut f32, frames: usize, silent_in: bool) {
        let ch = self.channels;
        let n = frames.min(self.max_frames);
        for i in 0..n {
            let (a, b) = if silent_in {
                (0.0, 0.0)
            } else {
                let a = *input.add(i * ch);
                (a, if ch > 1 { *input.add(i * ch + 1) } else { a })
            };
            self.bl[i] = if a.is_finite() { a } else { 0.0 };
            self.br[i] = if b.is_finite() { b } else { 0.0 };
        }
        if self.lien.est_proprietaire(self.moi) {
            self.brut.bloc(n);
            self.brut.ecrire(&self.bl[..n], &self.br[..n], false);
        }
        self.lien.noter_passage();

        let present = self.traite.lire(&mut self.tl[..n], &mut self.tr[..n]) != Etat::Absent;
        let vers_traite = if present { 1.0 } else { 0.0 };
        let vers_brut = if present || self.lien.secours_silence() { 0.0 } else { 1.0 };
        let approche = |g: f32, but: f32, pas: f32| if g < but { (g + pas).min(but) } else { (g - pas).max(but) };
        for i in 0..n {
            self.gain_traite = approche(self.gain_traite, vers_traite, self.pas);
            self.gain_brut = approche(self.gain_brut, vers_brut, self.pas);
            let l = (self.tl[i] * self.gain_traite + self.bl[i] * self.gain_brut).clamp(-1.0, 1.0);
            let r = (self.tr[i] * self.gain_traite + self.br[i] * self.gain_brut).clamp(-1.0, 1.0);
            if ch == 1 {
                *output.add(i) = 0.5 * (l + r);
            } else {
                // Entrées à plus de deux voies : gauche et droite alternées.
                for c in 0..ch {
                    *output.add(i * ch + c) = if c % 2 == 0 { l } else { r };
                }
            }
        }
    }
}

// ───────────────────────── Quelle entrée ? ─────────────────────────

#[repr(C)]
struct PropertyKey {
    fmtid: Guid,
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    _res: [u16; 3],
    ptr: *const u16,
    _fin: usize,
}

#[repr(C)]
struct PropertyStoreVtbl {
    _iunknown: [usize; 3],
    _get_count: usize,
    _get_at: usize,
    get_value: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32,
}

/// Début commun d'`APOInitSystemEffects` et de ses versions 2 et 3.
#[repr(C)]
struct InitSystemEffects {
    cb_size: u32,
    clsid: Guid,
    endpoint: *mut *const PropertyStoreVtbl,
}

/// PKEY_AudioEndpoint_GUID : identifiant de l'entrée, « {xxxxxxxx-…} ».
const CLE_ENTREE: PropertyKey = PropertyKey { fmtid: Guid::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 4 };
const VT_LPWSTR: u16 = 31;

unsafe fn entree_de(cb: u32, data: *const u8) -> Option<String> {
    if data.is_null() || (cb as usize) < std::mem::size_of::<InitSystemEffects>() {
        return None;
    }
    let init = &*(data as *const InitSystemEffects);
    if init.endpoint.is_null() {
        return None;
    }
    let mut v: PropVariant = std::mem::zeroed();
    let hr = ((**init.endpoint).get_value)(init.endpoint as *mut c_void, &CLE_ENTREE, &mut v);
    if hr < 0 {
        return None;
    }
    let mut texte = None;
    if v.vt == VT_LPWSTR && !v.ptr.is_null() {
        let n = (0..64).take_while(|i| *v.ptr.add(*i) != 0).count();
        // Passage par Guid : le texte sert à former un nom de fichier.
        texte = Guid::parse(&String::from_utf16_lossy(std::slice::from_raw_parts(v.ptr, n))).map(|g| g.to_string());
    }
    PropVariantClear(&mut v);
    texte
}

/// Windows n'a pas donné l'identifiant : sans ambiguïté s'il n'y a qu'une seule liaison installée.
fn seule_liaison() -> Option<String> {
    let mut l = std::fs::read_dir(lien::dossier()).ok()?.flatten().filter_map(|e| {
        let p = e.path();
        (p.extension()? == "lien").then(|| p.file_stem().map(|s| s.to_string_lossy().into_owned())).flatten()
    });
    let un = l.next()?;
    l.next().is_none().then_some(un)
}

// ───────────────────────── IAudioProcessingObject ─────────────────────────

unsafe extern "system" fn reset(_this: *mut c_void) -> i32 {
    S_OK
}

unsafe extern "system" fn get_latency(_this: *mut c_void, t: *mut i64) -> i32 {
    if t.is_null() {
        return E_POINTER;
    }
    *t = 0;
    S_OK
}

unsafe extern "system" fn get_registration_properties(_this: *mut c_void, out: *mut *mut RegProperties) -> i32 {
    guard(E_FAIL, || {
        if out.is_null() {
            return E_POINTER;
        }
        let p = CoTaskMemAlloc(std::mem::size_of::<RegProperties>()) as *mut RegProperties;
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        let mut name = [0u16; 256];
        for (d, c) in name.iter_mut().zip("Gaudio Rack Live".encode_utf16()) {
            *d = c;
        }
        p.write(RegProperties {
            clsid: CLSID_MODULE,
            flags: APO_FLAGS,
            friendly_name: name,
            copyright: name,
            major_version: 1,
            minor_version: 0,
            min_input_connections: 1,
            max_input_connections: 1,
            min_output_connections: 1,
            max_output_connections: 1,
            max_instances: u32::MAX,
            num_apo_interfaces: 1,
            apo_interfaces: [IID_IAUDIOPROCESSINGOBJECT],
        });
        *out = p;
        S_OK
    })
}

unsafe extern "system" fn initialize(this: *mut c_void, cb: u32, data: *const u8) -> i32 {
    guard(E_FAIL, || {
        state(this, OFF_APO).entree = entree_de(cb, data);
        S_OK
    })
}

unsafe extern "system" fn is_format_supported(
    _this: *mut c_void,
    _opposite: *mut MediaType,
    requested: *mut MediaType,
    supported: *mut *mut MediaType,
) -> i32 {
    guard(E_FAIL, || {
        if supported.is_null() || requested.is_null() {
            return E_POINTER;
        }
        *supported = null_mut();
        if float_format(requested).is_none() {
            let mut f: UncompressedFormat = std::mem::zeroed();
            ((*(*requested).vtbl).get_uncompressed_audio_format)(requested, &mut f);
            log(&format!(
                "format refusé : {} voies, {} bits/{} octets, {} Hz, type {}",
                f.samples_per_frame, f.valid_bits, f.bytes_per_container, f.frames_per_second, f.format_type
            ));
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
        ((*(*requested).vtbl).add_ref)(requested);
        *supported = requested;
        S_OK
    })
}

unsafe extern "system" fn get_input_channel_count(this: *mut c_void, n: *mut u32) -> i32 {
    if n.is_null() {
        return E_POINTER;
    }
    *n = state(this, OFF_APO).channels;
    S_OK
}

// ───────────────────────── IAudioProcessingObjectConfiguration ─────────────────────────

unsafe extern "system" fn lock_for_process(
    this: *mut c_void,
    n_in: u32,
    ins: *mut *mut ConnectionDescriptor,
    n_out: u32,
    outs: *mut *mut ConnectionDescriptor,
) -> i32 {
    guard(E_FAIL, || {
        if n_in != 1 || n_out != 1 || ins.is_null() || outs.is_null() {
            log(&format!("refusé : {n_in} entrée(s), {n_out} sortie(s)"));
            return APOERR_NUM_CONNECTIONS_INVALID;
        }
        let (din, dout) = (&**ins, &**outs);
        let Some((channels, rate)) = float_format(din.format) else {
            log("refusé : format d'entrée non flottant");
            return APOERR_FORMAT_NOT_SUPPORTED;
        };
        if float_format(dout.format).map(|f| f.0) != Some(channels) {
            log("refusé : formats d'entrée et de sortie différents");
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
        let max_frames = din.max_frames.max(dout.max_frames).max(1) as usize;
        let apo = state(this, OFF_CFG);
        apo.engine = None;
        apo.channels = channels as u32;
        let Some(id) = apo.entree.clone().or_else(seule_liaison) else {
            log("entrée inconnue : le micro passe sans changement");
            return S_OK;
        };
        match Lien::ouvrir(&lien::chemin(&id)) {
            Ok(l) => {
                log(&format!("démarrage sur {id} : {channels} voie(s), {rate} Hz, {max_frames} trames max"));
                apo.engine = Some(Engine::new(l, channels, rate, max_frames));
            }
            // Sans liaison, le micro reste utilisable tel quel.
            Err(e) => log(&format!("liaison de {id} illisible ({e}) : le micro passe sans changement")),
        }
        S_OK
    })
}

unsafe extern "system" fn unlock_for_process(this: *mut c_void) -> i32 {
    guard(E_FAIL, || {
        let apo = state(this, OFF_CFG);
        if apo.channels == 0 {
            return APOERR_ALREADY_UNLOCKED;
        }
        apo.channels = 0;
        if let Some(e) = apo.engine.take() {
            log(&format!("arrêt : {} trou(s)", e.traite.trous));
        }
        S_OK
    })
}

// ───────────────────────── IAudioProcessingObjectRT ─────────────────────────

unsafe extern "system" fn apo_process(
    this: *mut c_void,
    n_in: u32,
    ins: *mut *mut ConnectionProperty,
    n_out: u32,
    outs: *mut *mut ConnectionProperty,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if n_in < 1 || n_out < 1 || ins.is_null() || outs.is_null() {
            return;
        }
        let (pin, pout) = (&mut **ins, &mut **outs);
        let frames = pin.valid_frames as usize;
        let apo = state(this, OFF_RT);
        let Some(e) = apo.engine.as_mut() else {
            // Non verrouillé : simple recopie.
            if pin.buffer != pout.buffer && pin.buffer != 0 && pout.buffer != 0 {
                std::ptr::copy_nonoverlapping(pin.buffer as *const f32, pout.buffer as *mut f32, frames * apo.channels as usize);
            }
            pout.valid_frames = pin.valid_frames;
            pout.flags = pin.flags;
            return;
        };
        if pin.buffer == 0 || pout.buffer == 0 {
            return;
        }
        let silent = pin.flags == BUFFER_SILENT;
        e.process(pin.buffer as *const f32, pout.buffer as *mut f32, frames, silent);
        pout.valid_frames = frames.min(e.max_frames) as u32;
        // Toujours « valide » : le son de Rack Live existe même quand l'entrée, elle, est muette.
        pout.flags = BUFFER_VALID;
    }));
}

unsafe extern "system" fn calc_input_frames(_this: *mut c_void, n: u32) -> u32 {
    n
}

unsafe extern "system" fn calc_output_frames(_this: *mut c_void, n: u32) -> u32 {
    n
}

// ───────────────────────── IAudioSystemEffects2 ─────────────────────────

unsafe extern "system" fn get_effects_list(_this: *mut c_void, ids: *mut *mut Guid, count: *mut u32, _event: *mut c_void) -> i32 {
    if ids.is_null() || count.is_null() {
        return E_POINTER;
    }
    *ids = null_mut();
    *count = 0;
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_windows() {
        assert_eq!(std::mem::size_of::<ConnectionProperty>(), 24);
        assert_eq!(std::mem::size_of::<ConnectionDescriptor>(), 40);
        assert_eq!(std::mem::size_of::<UncompressedFormat>(), 36);
        assert_eq!(std::mem::size_of::<RegProperties>(), 16 + 4 + 512 + 512 + 32 + 16);
        assert_eq!(std::mem::offset_of!(ApoObject, rt), OFF_RT);
        assert_eq!(std::mem::offset_of!(ApoObject, cfg), OFF_CFG);
        assert_eq!(std::mem::offset_of!(ApoObject, fx2), OFF_FX2);
        assert_eq!(std::mem::offset_of!(ApoObject, inner), OFF_INNER);
    }

    /// Agrégation COM comme le fait le moteur audio : l'extérieur reçoit l'IUnknown intérieur,
    /// les interfaces délèguent leurs références à l'extérieur, la libération de l'intérieur détruit l'objet.
    #[test]
    fn aggregation_follows_com_rules() {
        static OUTER_REFS: AtomicU32 = AtomicU32::new(1);
        unsafe extern "system" fn o_qi(_: *mut c_void, _: *const Guid, _: *mut *mut c_void) -> i32 {
            E_NOINTERFACE
        }
        unsafe extern "system" fn o_add(_: *mut c_void) -> u32 {
            OUTER_REFS.fetch_add(1, SeqCst) + 1
        }
        unsafe extern "system" fn o_rel(_: *mut c_void) -> u32 {
            OUTER_REFS.fetch_sub(1, SeqCst) - 1
        }
        static OUTER_VTBL: InnerVtbl = InnerVtbl { query_interface: o_qi, add_ref: o_add, release: o_rel };
        let mut outer = RawUnknown { vtbl: &OUTER_VTBL };
        unsafe {
            let mut inner: *mut c_void = null_mut();
            let hr = create_instance(&mut outer as *mut RawUnknown as *mut c_void, &IID_IUNKNOWN, &mut inner);
            assert_eq!(hr, S_OK);
            let before = APO_OBJECTS.load(SeqCst);
            let ivt = &**(inner as *const *const InnerVtbl);
            let mut rt: *mut c_void = null_mut();
            assert_eq!((ivt.query_interface)(inner, &IID_RT, &mut rt), S_OK);
            assert_eq!(OUTER_REFS.load(SeqCst), 2, "la référence va à l'extérieur");
            let rvt = &**(rt as *const *const RtVtbl);
            assert_eq!((rvt.calc_output_frames)(rt, 480), 480);
            (rvt.release)(rt);
            assert_eq!(OUTER_REFS.load(SeqCst), 1);
            assert_eq!((ivt.release)(inner), 0);
            assert_eq!(APO_OBJECTS.load(SeqCst), before - 1, "objet détruit");
        }
    }

    // ── Faux moteur audio de Windows ──

    static FORMAT_VTBL: MediaTypeVtbl = MediaTypeVtbl {
        query_interface: fmt_qi,
        add_ref: fmt_ref,
        release: fmt_ref,
        is_compressed_format: fmt_comp,
        is_equal: fmt_eq,
        get_audio_format: fmt_get,
        get_uncompressed_audio_format: fmt_unc,
    };
    #[repr(C)]
    struct FauxFormat {
        base: MediaType,
        ch: u32,
    }
    unsafe extern "system" fn fmt_qi(_: *mut MediaType, _: *const Guid, _: *mut *mut c_void) -> i32 {
        E_NOINTERFACE
    }
    unsafe extern "system" fn fmt_ref(_: *mut MediaType) -> u32 {
        1
    }
    unsafe extern "system" fn fmt_comp(_: *mut MediaType, _: *mut i32) -> i32 {
        S_OK
    }
    unsafe extern "system" fn fmt_eq(_: *mut MediaType, _: *mut MediaType, _: *mut u32) -> i32 {
        S_OK
    }
    unsafe extern "system" fn fmt_get(_: *mut MediaType) -> *const c_void {
        std::ptr::null()
    }
    unsafe extern "system" fn fmt_unc(this: *mut MediaType, f: *mut UncompressedFormat) -> i32 {
        *f = UncompressedFormat {
            format_type: SUBTYPE_IEEE_FLOAT,
            samples_per_frame: (*(this as *mut FauxFormat)).ch,
            bytes_per_container: 4,
            valid_bits: 32,
            frames_per_second: 48_000.0,
            channel_mask: 3,
        };
        S_OK
    }

    /// Réserve de propriétés comme celle que Windows passe à l'initialisation.
    #[repr(C)]
    struct FauxMagasin {
        vtbl: *const PropertyStoreVtbl,
        id: &'static str,
    }
    unsafe extern "system" fn lire_propriete(this: *mut c_void, cle: *const PropertyKey, v: *mut PropVariant) -> i32 {
        assert!((*cle).fmtid == CLE_ENTREE.fmtid && (*cle).pid == 4);
        let t: Vec<u16> = (*(this as *const FauxMagasin)).id.encode_utf16().chain([0]).collect();
        let p = CoTaskMemAlloc(t.len() * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
        (*v).vt = VT_LPWSTR;
        (*v).ptr = p;
        S_OK
    }
    static MAGASIN_VTBL: PropertyStoreVtbl = PropertyStoreVtbl { _iunknown: [0; 3], _get_count: 0, _get_at: 0, get_value: lire_propriete };

    /// Ouvre le module par COM, comme Windows, et lui passe des blocs de 10 ms.
    struct Faux {
        apo: *mut c_void,
        rt: *mut c_void,
        cfg: *mut c_void,
        ch: usize,
    }
    impl Faux {
        fn ouvrir(id: &'static str, ch: usize) -> Faux {
            unsafe {
                let (mut apo, mut rt, mut cfg) = (null_mut(), null_mut(), null_mut());
                assert_eq!(create_instance(null_mut(), &IID_IAUDIOPROCESSINGOBJECT, &mut apo), S_OK);
                let vt = &**(apo as *const *const ApoVtbl);
                assert_eq!((vt.query_interface)(apo, &IID_RT, &mut rt), S_OK);
                assert_eq!((vt.query_interface)(apo, &IID_CONFIGURATION, &mut cfg), S_OK);
                let mut m = FauxMagasin { vtbl: &MAGASIN_VTBL, id };
                let cb = std::mem::size_of::<InitSystemEffects>() as u32;
                let init = InitSystemEffects { cb_size: cb, clsid: CLSID_MODULE, endpoint: &mut m as *mut FauxMagasin as *mut _ };
                assert_eq!((vt.initialize)(apo, cb, &init as *const _ as *const u8), S_OK);
                let mut f = FauxFormat { base: MediaType { vtbl: &FORMAT_VTBL }, ch: ch as u32 };
                let mut d = ConnectionDescriptor { kind: 0, buffer: 0, max_frames: 480, format: &mut f.base, signature: 0 };
                let mut pd: *mut ConnectionDescriptor = &mut d;
                let cv = &**(cfg as *const *const ConfigVtbl);
                assert_eq!((cv.lock_for_process)(cfg, 1, &mut pd, 1, &mut pd), S_OK);
                Faux { apo, rt, cfg, ch }
            }
        }
        /// Un bloc de micro brut (valeur constante, ou silence déclaré) ; rend ce que les applis reçoivent.
        fn bloc(&self, micro: Option<f32>) -> Vec<f32> {
            let mut b = vec![micro.unwrap_or(0.0); 480 * self.ch];
            let p = b.as_mut_ptr() as usize;
            let flags = if micro.is_some() { BUFFER_VALID } else { BUFFER_SILENT };
            let mut i = ConnectionProperty { buffer: p, valid_frames: 480, flags, signature: 0 };
            let mut o = ConnectionProperty { buffer: p, valid_frames: 0, flags: 0, signature: 0 };
            let (mut pi, mut po): (*mut _, *mut _) = (&mut i, &mut o);
            unsafe { ((**(self.rt as *const *const RtVtbl)).apo_process)(self.rt, 1, &mut pi, 1, &mut po) };
            assert_eq!((o.valid_frames, o.flags), (480, BUFFER_VALID));
            b
        }
    }
    impl Drop for Faux {
        fn drop(&mut self) {
            unsafe {
                assert_eq!(((**(self.cfg as *const *const ConfigVtbl)).unlock_for_process)(self.cfg), S_OK);
                ((**(self.cfg as *const *const ConfigVtbl)).release)(self.cfg);
                ((**(self.rt as *const *const RtVtbl)).release)(self.rt);
                assert_eq!(((**(self.apo as *const *const ApoVtbl)).release)(self.apo), 0, "objet détruit");
            }
        }
    }

    /// Le parcours complet : micro brut, Rack Live s'ouvre, coupe, se ferme, avec les deux secours.
    #[test]
    fn les_applis_recoivent_le_son_de_rack_live() {
        let _seul = crate::UN_PAR_UN.lock().unwrap_or_else(|e| e.into_inner());
        let racine = std::env::temp_dir().join(format!("gaudio-micro-apo-{}", std::process::id()));
        std::env::set_var("ProgramData", &racine);
        std::fs::create_dir_all(lien::dossier()).unwrap();
        let id = "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}";
        // Une deuxième liaison : le module doit trouver la bonne grâce à l'identifiant reçu.
        Lien::creer(&lien::chemin("{00000000-0000-0000-0000-000000000001}")).unwrap();
        for ch in [1usize, 2, 4] {
            let lien = Lien::creer(&lien::chemin(id)).unwrap();
            lien.regler_secours(false);
            let w = Faux::ouvrir(id, ch);
            for _ in 0..30 {
                w.bloc(Some(0.25));
            }
            assert!(w.bloc(Some(0.25)).iter().all(|v| *v == 0.25), "Rack Live fermé : micro brut");
            assert!(lien.passages() > 30);

            let rl = Emetteur::exclusif(lien.clone(), 48_000).unwrap();
            let mut brut = lien::RetourBrut::nouveau(lien.clone(), 48_000);
            let (g, d) = (vec![0.5f32; 480], vec![-0.5f32; 480]);
            let envoyer = |muet: bool| {
                rl.bloc(480);
                rl.ecrire(&g, &d, muet);
            };
            for _ in 0..10 {
                envoyer(false);
                w.bloc(Some(0.25));
            }
            let rendu = brut.prendre(480).unwrap();
            assert!(rendu.len() >= 960 && rendu.iter().all(|v| *v == 0.25), "Rack Live reçoit le micro brut, pas son propre son");
            envoyer(false);
            // L'entrée est déclarée muette par Windows (entrée inutilisée) : le son traité passe quand même.
            let b = w.bloc(None);
            if ch == 1 {
                assert!(b.iter().all(|v| v.abs() < 1e-6), "mono : moyenne des deux côtés");
            } else {
                let bon = |c: usize| if c % 2 == 0 { 0.5 } else { -0.5 };
                assert!(b.chunks(ch).all(|f| (0..ch).all(|c| (f[c] - bon(c)).abs() < 1e-6)), "{:?}", &b[..8]);
            }

            for _ in 0..10 {
                envoyer(true);
                w.bloc(Some(0.25));
            }
            envoyer(true);
            assert!(w.bloc(Some(0.25)).iter().all(|v| *v == 0.0), "COUPER dans Rack Live : silence, jamais le micro brut");

            lien.regler_secours(true);
            for _ in 0..40 {
                w.bloc(Some(0.25));
            }
            assert!(w.bloc(Some(0.25)).iter().all(|v| *v == 0.0), "Rack Live fermé, secours « silence »");
        }
        let _ = std::fs::remove_dir_all(&racine);
    }
}
