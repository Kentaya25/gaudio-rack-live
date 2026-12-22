//! Chargement d'un module .vst3 (DLL) et lecture de sa fabrique de classes.
//!
//! Les modules ne sont jamais déchargés pendant que l'application tourne :
//! beaucoup de plugins (Waves compris) supportent mal un déchargement puis
//! rechargement de leur DLL. On les garde en mémoire jusqu'à la fermeture.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[cfg(not(target_os = "macos"))]
use anyhow::bail;
use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use vst3::Steinberg::Vst::IHostApplication;
use vst3::Steinberg::*;
use vst3::ComPtr;

use super::{char8_to_string, tuid_to_hex, AUDIO_MODULE_CLASS};

pub struct Module {
    pub path: PathBuf,
    pub factory: ComPtr<IPluginFactory>,
    // La bibliothèque doit vivre plus longtemps que la fabrique : on ne la libère jamais.
    _lib: &'static libloading::Library,
}

unsafe impl Send for Module {}
unsafe impl Sync for Module {}

/// Description d'une classe (un plugin) contenue dans un module.
/// Un « shell » Waves contient des centaines de classes dans un seul fichier.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClassEntry {
    pub path: PathBuf,
    pub cid: String,
    pub name: String,
    pub vendor: String,
    pub category: String,
    pub sub_categories: String,
    pub version: String,
}

/// Contexte hôte partagé, vivant pendant toute l'exécution.
fn host_context() -> *mut FUnknown {
    struct Ctx(vst3::ComWrapper<super::host_objects::HostApp>);
    unsafe impl Send for Ctx {}
    unsafe impl Sync for Ctx {}
    static HOST: OnceLock<Ctx> = OnceLock::new();
    let h = HOST.get_or_init(|| Ctx(vst3::ComWrapper::new(super::host_objects::HostApp)));
    h.0.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown
}

static MODULES: OnceLock<Mutex<HashMap<PathBuf, Arc<Module>>>> = OnceLock::new();

/// Charge (ou renvoie depuis le cache) le module VST3 situé à `bundle`.
pub fn load(bundle: &Path) -> Result<Arc<Module>> {
    let map = MODULES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(m) = map.lock().get(bundle) {
        return Ok(m.clone());
    }
    let m = Arc::new(load_uncached(bundle)?);
    map.lock().insert(bundle.to_path_buf(), m.clone());
    Ok(m)
}

/// Range un module fabriqué par les essais, comme s'il avait été chargé depuis `path`.
#[cfg(test)]
pub fn register_for_tests(path: PathBuf, factory: ComPtr<IPluginFactory>) -> Arc<Module> {
    #[cfg(windows)]
    let this = libloading::os::windows::Library::this().unwrap();
    #[cfg(unix)]
    let this = libloading::os::unix::Library::this();
    let m = Arc::new(Module { path: path.clone(), factory, _lib: Box::leak(Box::new(this.into())) });
    MODULES.get_or_init(|| Mutex::new(HashMap::new())).lock().insert(path, m.clone());
    m
}

/// À la fermeture de l'appli, une fois tous les plugins détruits : relâche chaque fabrique puis
/// appelle `ExitDll`, comme le demande la norme VST3. Sans cela, certains plugins (Raum, Waves…)
/// plantent quand Windows les décharge en fin de processus. Un module dont un plugin vit encore
/// est laissé tel quel.
pub fn exit_all() {
    let Some(map) = MODULES.get() else { return };
    let modules: Vec<(PathBuf, Arc<Module>)> = map.lock().drain().collect();
    for (path, m) in modules {
        let Some(m) = Arc::into_inner(m) else {
            log::warn!("{} : un plugin vit encore, module gardé", path.display());
            continue;
        };
        let lib = m._lib;
        drop(m);
        exit_library(lib);
    }
}

#[cfg(windows)]
fn exit_library(lib: &'static libloading::Library) {
    unsafe {
        if let Ok(exit) = lib.get::<unsafe extern "C" fn() -> bool>(b"ExitDll\0") {
            exit();
        }
    }
}

#[cfg(unix)]
fn exit_library(lib: &'static libloading::Library) {
    unsafe {
        let name: &[u8] = if cfg!(target_os = "macos") { b"bundleExit\0" } else { b"ModuleExit\0" };
        if let Ok(exit) = lib.get::<unsafe extern "C" fn() -> bool>(name) {
            exit();
        }
    }
}

/// Trouve le binaire à l'intérieur d'un bundle .vst3.
pub fn binary_path(bundle: &Path) -> Result<PathBuf> {
    if bundle.is_file() {
        // Ancien format Windows : le .vst3 est directement la DLL.
        return Ok(bundle.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    return super::bundle::executable(bundle);
    #[cfg(windows)]
    let (arch_dirs, ext): (&[&str], &str) = (&["x86_64-win"], "vst3");
    #[cfg(target_os = "linux")]
    let (arch_dirs, ext): (&[&str], &str) = (&["x86_64-linux"], "so");

    #[cfg(not(target_os = "macos"))]
    named_after(bundle, arch_dirs, ext)
}

#[cfg(not(target_os = "macos"))]
fn named_after(bundle: &Path, arch_dirs: &[&str], ext: &str) -> Result<PathBuf> {
    let stem = bundle
        .file_stem()
        .ok_or_else(|| anyhow!("nom de bundle invalide"))?
        .to_string_lossy()
        .to_string();
    for arch in arch_dirs {
        let dir = bundle.join("Contents").join(arch);
        let direct = dir.join(format!("{stem}.{ext}"));
        if direct.is_file() {
            return Ok(direct);
        }
        // Certains plugins nomment leur binaire autrement que le bundle.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() && p.extension().map(|x| x == ext).unwrap_or(false) {
                    return Ok(p);
                }
            }
        }
    }
    bail!("aucun binaire compatible dans {}", bundle.display())
}

fn load_uncached(bundle: &Path) -> Result<Module> {
    let bin = binary_path(bundle)?;
    let lib = open_library(bundle, &bin).with_context(|| format!("chargement de {}", bin.display()))?;
    let lib: &'static libloading::Library = Box::leak(Box::new(lib));

    unsafe {
        let get: libloading::Symbol<unsafe extern "system" fn() -> *mut IPluginFactory> = lib
            .get(b"GetPluginFactory\0")
            .map_err(|_| anyhow!("GetPluginFactory introuvable : ce n'est pas un plugin VST3"))?;
        let raw = get();
        let factory = ComPtr::from_raw(raw).ok_or_else(|| anyhow!("la fabrique du plugin est vide"))?;
        // Certains plugins veulent connaître l'hôte dès la fabrique (IPluginFactory3).
        if let Some(f3) = factory.cast::<IPluginFactory3>() {
            f3.setHostContext(host_context());
        }
        #[cfg(windows)]
        {
            let base = crate::gardien::module_base(*get as usize);
            crate::gardien::update(|d| d.modules.push((base, bundle.to_path_buf())));
            crate::gardien::set_last_words();
        }
        #[cfg(target_os = "macos")]
        {
            let base = crate::gardien::place(*get as usize);
            crate::gardien::update(|d| d.modules.push((base, bundle.to_path_buf())));
            super::garde::put_back();
            crate::gardien::set_last_words();
        }
        Ok(Module { path: bundle.to_path_buf(), factory, _lib: lib })
    }
}

#[cfg(windows)]
fn open_library(_bundle: &Path, bin: &Path) -> Result<libloading::Library> {
    let lib = unsafe { libloading::Library::new(bin)? };
    unsafe {
        if let Ok(init) = lib.get::<unsafe extern "C" fn() -> bool>(b"InitDll\0") {
            if !init() {
                log::warn!("InitDll a renvoyé false pour {}", bin.display());
            }
        }
    }
    Ok(lib)
}

#[cfg(target_os = "macos")]
fn open_library(bundle: &Path, bin: &Path) -> Result<libloading::Library> {
    super::bundle::open(bundle, bin)
}

#[cfg(target_os = "linux")]
fn open_library(_bundle: &Path, bin: &Path) -> Result<libloading::Library> {
    use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
    let lib = unsafe { Library::open(Some(bin), RTLD_NOW | RTLD_LOCAL)? };
    let handle = lib.into_raw();
    let lib = unsafe { Library::from_raw(handle) };
    unsafe {
        if let Ok(entry) = lib.get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"ModuleEntry\0") {
            if !entry(handle) {
                bail!("ModuleEntry a échoué");
            }
        }
    }
    Ok(lib.into())
}

impl Module {
    /// Liste les classes « Audio Module Class » du module.
    pub fn classes(&self) -> Vec<ClassEntry> {
        let mut out = Vec::new();
        unsafe {
            let mut finfo: PFactoryInfo = std::mem::zeroed();
            let factory_vendor = if self.factory.getFactoryInfo(&mut finfo) == vst3::Steinberg::kResultOk {
                char8_to_string(&finfo.vendor)
            } else {
                String::new()
            };
            let f2 = self.factory.cast::<IPluginFactory2>();
            let n = self.factory.countClasses();
            for i in 0..n {
                let entry = if let Some(f2) = &f2 {
                    let mut ci: PClassInfo2 = std::mem::zeroed();
                    if f2.getClassInfo2(i, &mut ci) != vst3::Steinberg::kResultOk {
                        continue;
                    }
                    let vendor = char8_to_string(&ci.vendor);
                    ClassEntry {
                        path: self.path.clone(),
                        cid: tuid_to_hex(&ci.cid),
                        name: char8_to_string(&ci.name),
                        vendor: if vendor.is_empty() { factory_vendor.clone() } else { vendor },
                        category: char8_to_string(&ci.category),
                        sub_categories: char8_to_string(&ci.subCategories),
                        version: char8_to_string(&ci.version),
                    }
                } else {
                    let mut ci: PClassInfo = std::mem::zeroed();
                    if self.factory.getClassInfo(i, &mut ci) != vst3::Steinberg::kResultOk {
                        continue;
                    }
                    ClassEntry {
                        path: self.path.clone(),
                        cid: tuid_to_hex(&ci.cid),
                        name: char8_to_string(&ci.name),
                        vendor: factory_vendor.clone(),
                        category: char8_to_string(&ci.category),
                        sub_categories: String::new(),
                        version: String::new(),
                    }
                };
                if entry.category == AUDIO_MODULE_CLASS {
                    out.push(entry);
                }
            }
        }
        out
    }

    /// Crée une instance d'une classe avec l'interface `I` demandée.
    pub fn create<I: vst3::Interface>(&self, flags: &super::plugin::SlotFlags, cid: &TUID) -> Option<ComPtr<I>> {
        let mut obj: *mut c_void = std::ptr::null_mut();
        let f = &self.factory;
        let made = flags.ok(|| unsafe { f.createInstance(cid.as_ptr(), I::IID.as_ptr() as *const _, &mut obj) });
        if !made || obj.is_null() {
            return None;
        }
        unsafe { ComPtr::from_raw(obj as *mut I) }
    }
}
