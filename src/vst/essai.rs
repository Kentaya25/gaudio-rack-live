//! Faux plugin VST3 pour les essais : un gain (paramètre 0) qui plante sur commande.
//!
//! Il vit dans l'exécutable de test : aucun fichier .vst3 n'est nécessaire, ni ici ni sur
//! les ordinateurs de GitHub. Son état tient en 8 octets (le gain) suivis, au besoin, d'un
//! octet qui arme un piège.

use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{uid, Class, ComRef, ComWrapper};

use super::module::{ClassEntry, Module};

/// Paramètre qui déclenche un plantage au bloc suivant (la valeur choisit lequel, voir `plant`).
pub const TRAP_PARAM: ParamID = 99;
pub const NULL_READ: u8 = 1;
pub const CPP_THROW: u8 = 2;
pub const DIVIDE: u8 = 3;
pub const STACK: u8 = 4;
/// Ne rend pas la main (jusqu'à `release_stuck`).
pub const STUCK: u8 = 5;
/// Pièges armés par l'état (9e octet).
pub const ON_GET_STATE: u8 = b'G';
pub const ON_SET_ACTIVE: u8 = b'A';
pub const ON_TERMINATE: u8 = b'T';

/// Valeur normalisée à envoyer dans `TRAP_PARAM`.
pub fn trap_value(kind: u8) -> f64 {
    kind as f64 / 100.0
}

/// État qui règle le gain et arme un piège.
pub fn state(gain: f64, trap: u8) -> Vec<u8> {
    let mut s = gain.to_le_bytes().to_vec();
    s.push(trap);
    s
}

thread_local! {
    /// Appels reçus par un plugin qui a déjà planté (il ne doit plus y en avoir aucun).
    static CALLS_AFTER_CRASH: Cell<usize> = const { Cell::new(0) };
}

pub fn calls_after_crash() -> usize {
    CALLS_AFTER_CRASH.with(|c| c.get())
}

/// Interface graphique, pour l'essai des fenêtres (aucune sinon).
static FACE: OnceLock<fn() -> *mut IPlugView> = OnceLock::new();

#[cfg(target_os = "macos")]
pub fn set_face(f: fn() -> *mut IPlugView) {
    let _ = FACE.set(f);
}

const GAIN: TUID = uid(0x47415544, 0x494F0001, 0, 1);
const CRASH_ON_LOAD: TUID = uid(0x47415544, 0x494F0001, 0, 2);

fn module() -> Arc<Module> {
    static M: OnceLock<Arc<Module>> = OnceLock::new();
    M.get_or_init(|| {
        let factory = ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().unwrap();
        super::module::register_for_tests(PathBuf::from("essai.vst3"), factory)
    })
    .clone()
}

/// Le gain, sans piège armé.
pub fn gain() -> ClassEntry {
    module().classes().remove(0)
}

/// Plante pendant son chargement.
pub fn crash_on_load() -> ClassEntry {
    module().classes().remove(1)
}

static STUCK_ON: AtomicBool = AtomicBool::new(true);

pub fn release_stuck() {
    STUCK_ON.store(false, Ordering::Release);
}

#[inline(never)]
fn plant(kind: u8) {
    #[allow(unconditional_recursion)]
    #[inline(never)]
    fn deeper(n: u64) -> u64 {
        let x = std::hint::black_box([n; 512]);
        deeper(n + 1).wrapping_add(x[(n % 512) as usize])
    }
    match kind {
        #[cfg(windows)]
        CPP_THROW => unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::RaiseException(0xE06D_7363, 0, 0, std::ptr::null());
        },
        #[cfg(target_arch = "x86_64")]
        DIVIDE => unsafe {
            std::arch::asm!("xor edx, edx", "xor ecx, ecx", "mov eax, 1", "div ecx", out("eax") _, out("ecx") _, out("edx") _);
        },
        STUCK => {
            while STUCK_ON.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
        }
        STACK => {
            std::hint::black_box(deeper(0));
        }
        _ => unsafe {
            std::ptr::read_volatile(std::hint::black_box(16usize) as *const u64);
        },
    }
}

struct Essai {
    gain: AtomicU64,
    trap: AtomicU8,
    crashed: AtomicBool,
    crash_on_load: bool,
}

impl Class for Essai {
    type Interfaces = (IComponent, IAudioProcessor, IEditController);
}

impl Essai {
    /// Compte tout appel reçu après un plantage.
    fn seen(&self) {
        if self.crashed.load(Ordering::Relaxed) {
            CALLS_AFTER_CRASH.with(|c| c.set(c.get() + 1));
        }
    }
    fn crash(&self, kind: u8) {
        self.crashed.store(true, Ordering::Relaxed);
        plant(kind);
    }
    fn trapped(&self, on: u8) {
        self.seen();
        if self.trap.load(Ordering::Relaxed) == on {
            self.crash(NULL_READ);
        }
    }
}

impl IPluginBaseTrait for Essai {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        if self.crash_on_load {
            self.crash(NULL_READ);
        }
        vst3::Steinberg::kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        self.trapped(ON_TERMINATE);
        vst3::Steinberg::kResultOk
    }
}

impl IComponentTrait for Essai {
    unsafe fn getControllerClassId(&self, _: *mut TUID) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, _: BusDirection) -> int32 {
        (media == MediaTypes_::kAudio as MediaType) as int32
    }
    unsafe fn getBusInfo(&self, _: MediaType, _: BusDirection, _: int32, _: *mut BusInfo) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn activateBus(&self, _: MediaType, _: BusDirection, _: int32, _: TBool) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn setActive(&self, _: TBool) -> tresult {
        self.trapped(ON_SET_ACTIVE);
        vst3::Steinberg::kResultOk
    }
    unsafe fn setState(&self, s: *mut IBStream) -> tresult {
        self.seen();
        let mut b = [0u8; 9];
        let mut got = 0;
        ComRef::from_raw(s).unwrap().read(b.as_mut_ptr() as *mut c_void, 9, &mut got);
        if got >= 8 {
            self.gain.store(u64::from_le_bytes(b[..8].try_into().unwrap()), Ordering::Relaxed);
        }
        self.trap.store(b[8], Ordering::Relaxed);
        vst3::Steinberg::kResultOk
    }
    unsafe fn getState(&self, s: *mut IBStream) -> tresult {
        self.trapped(ON_GET_STATE);
        let mut b = self.gain.load(Ordering::Relaxed).to_le_bytes();
        ComRef::from_raw(s).unwrap().write(b.as_mut_ptr() as *mut c_void, 8, std::ptr::null_mut());
        vst3::Steinberg::kResultOk
    }
}

impl IAudioProcessorTrait for Essai {
    unsafe fn setBusArrangements(&self, _: *mut SpeakerArrangement, _: int32, _: *mut SpeakerArrangement, _: int32) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn getBusArrangement(&self, _: BusDirection, _: int32, a: *mut SpeakerArrangement) -> tresult {
        *a = 0b11;
        vst3::Steinberg::kResultOk
    }
    unsafe fn canProcessSampleSize(&self, _: int32) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn getLatencySamples(&self) -> uint32 {
        self.seen();
        0
    }
    unsafe fn setupProcessing(&self, _: *mut ProcessSetup) -> tresult {
        self.seen();
        vst3::Steinberg::kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        self.seen();
        vst3::Steinberg::kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        self.seen();
        let d = &*data;
        let mut trap = 0u8;
        if let Some(c) = ComRef::from_raw(d.inputParameterChanges) {
            for k in 0..c.getParameterCount() {
                let Some(q) = ComRef::from_raw(c.getParameterData(k)) else { continue };
                let (mut off, mut v) = (0, 0.0);
                if q.getPoint(q.getPointCount() - 1, &mut off, &mut v) != vst3::Steinberg::kResultOk {
                    continue;
                }
                match q.getParameterId() {
                    0 => self.gain.store(v.to_bits(), Ordering::Relaxed),
                    TRAP_PARAM => trap = (v * 100.0).round() as u8,
                    _ => {}
                }
            }
        }
        let g = f64::from_bits(self.gain.load(Ordering::Relaxed)) as f32;
        let (i, o) = (&*d.inputs, &*d.outputs);
        for ch in 0..2 {
            let (a, b) = (*i.__field0.channelBuffers32.add(ch), *o.__field0.channelBuffers32.add(ch));
            for k in 0..d.numSamples as usize {
                *b.add(k) = g * *a.add(k);
            }
        }
        if trap != 0 {
            // Au milieu du travail : la sortie est déjà à moitié écrite.
            self.crash(trap);
        }
        vst3::Steinberg::kResultOk
    }
    unsafe fn getTailSamples(&self) -> uint32 {
        0
    }
}

impl IEditControllerTrait for Essai {
    unsafe fn setComponentState(&self, _: *mut IBStream) -> tresult {
        self.seen();
        vst3::Steinberg::kResultOk
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        vst3::Steinberg::kResultOk
    }
    unsafe fn getParameterCount(&self) -> int32 {
        1
    }
    unsafe fn getParameterInfo(&self, _: int32, _: *mut ParameterInfo) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn getParamStringByValue(&self, _: ParamID, _: ParamValue, _: *mut String128) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn getParamValueByString(&self, _: ParamID, _: *mut TChar, _: *mut ParamValue) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
    unsafe fn normalizedParamToPlain(&self, _: ParamID, v: ParamValue) -> ParamValue {
        v
    }
    unsafe fn plainParamToNormalized(&self, _: ParamID, v: ParamValue) -> ParamValue {
        v
    }
    unsafe fn getParamNormalized(&self, _: ParamID) -> ParamValue {
        f64::from_bits(self.gain.load(Ordering::Relaxed))
    }
    unsafe fn setParamNormalized(&self, _: ParamID, _: ParamValue) -> tresult {
        self.seen();
        vst3::Steinberg::kResultOk
    }
    unsafe fn setComponentHandler(&self, _: *mut IComponentHandler) -> tresult {
        self.seen();
        vst3::Steinberg::kResultOk
    }
    unsafe fn createView(&self, _: FIDString) -> *mut IPlugView {
        FACE.get().map_or(std::ptr::null_mut(), |f| f())
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

fn put(src: &str, dst: &mut [c_char]) {
    for (d, s) in dst.iter_mut().zip(src.bytes().chain(std::iter::once(0))) {
        *d = s as c_char;
    }
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        put("Gaudio", &mut (*info).vendor);
        vst3::Steinberg::kResultOk
    }
    unsafe fn countClasses(&self) -> int32 {
        2
    }
    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        let (cid, name) = if index == 0 { (GAIN, "Gain d'essai") } else { (CRASH_ON_LOAD, "Plante au chargement") };
        (*info).cid = cid;
        put(super::AUDIO_MODULE_CLASS, &mut (*info).category);
        put(name, &mut (*info).name);
        vst3::Steinberg::kResultOk
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        let cid = *(cid as *const TUID);
        if cid != GAIN && cid != CRASH_ON_LOAD {
            return vst3::Steinberg::kInvalidArgument;
        }
        let e = ComWrapper::new(Essai {
            gain: AtomicU64::new(1f64.to_bits()),
            trap: AtomicU8::new(0),
            crashed: AtomicBool::new(false),
            crash_on_load: cid == CRASH_ON_LOAD,
        });
        let p = e.to_com_ptr::<FUnknown>().unwrap();
        ((*(*p.as_ptr()).vtbl).queryInterface)(p.as_ptr(), iid as *const TUID, obj)
    }
}
