//! Plugins au format Mac : un `.vst3` y est un dossier (« bundle ») que macOS doit connaître, pour
//! que le plugin retrouve ses images et ses réglages d'usine.

use std::ffi::{c_void, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

type CFRef = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(alloc: CFRef, path: *const u8, len: isize, is_dir: u8) -> CFRef;
    fn CFURLGetFileSystemRepresentation(url: CFRef, absolute: u8, out: *mut u8, max: isize) -> u8;
    fn CFBundleCreate(alloc: CFRef, url: CFRef) -> CFRef;
    fn CFBundleCopyExecutableURL(bundle: CFRef) -> CFRef;
    fn CFBundleLoadExecutable(bundle: CFRef) -> u8;
    fn CFRelease(r: CFRef);
}

/// Libère l'objet macOS en fin de portée.
struct Owned(CFRef);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY : référence reçue d'une fonction « Create » ou « Copy », non nulle, libérée une fois.
        unsafe { CFRelease(self.0) }
    }
}

fn owned(r: CFRef) -> Option<Owned> {
    // `then`, pas `then_some` : sinon l'objet nul est créé puis libéré, et macOS arrête l'appli.
    (!r.is_null()).then(|| Owned(r))
}

fn describe(bundle: &Path) -> Result<Owned> {
    let b = bundle.as_os_str().as_bytes();
    // SAFETY : chemin donné avec sa longueur ; macOS renvoie nul en cas d'échec.
    let r = unsafe {
        owned(CFURLCreateFromFileSystemRepresentation(std::ptr::null(), b.as_ptr(), b.len() as isize, 1))
            .and_then(|url| owned(CFBundleCreate(std::ptr::null(), url.0)))
    };
    r.with_context(|| format!("{} n'est pas un plugin Mac valide", bundle.display()))
}

/// Programme rangé dans le dossier du plugin (son nom est écrit dans `Info.plist`).
pub fn executable(bundle: &Path) -> Result<PathBuf> {
    let b = describe(bundle)?;
    let mut buf = [0u8; 4096];
    // SAFETY : `buf` est donné avec sa taille ; macOS y écrit un chemin terminé par un zéro.
    let ok = unsafe { owned(CFBundleCopyExecutableURL(b.0)).is_some_and(|u| CFURLGetFileSystemRepresentation(u.0, 1, buf.as_mut_ptr(), buf.len() as isize) != 0) };
    if !ok {
        bail!("aucun binaire compatible dans {}", bundle.display());
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Ok(PathBuf::from(OsStr::from_bytes(&buf[..n])))
}

/// Charge le plugin et lui présente son dossier (`bundleEntry`), comme le demande la norme VST3.
pub fn open(bundle: &Path, bin: &Path) -> Result<libloading::Library> {
    use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
    let b = describe(bundle)?;
    // D'abord à la main : en cas de refus (plugin Intel sur puce M, signature…), macOS dit pourquoi.
    let lib = unsafe { Library::open(Some(bin), RTLD_NOW | RTLD_LOCAL)? };
    unsafe {
        CFBundleLoadExecutable(b.0);
        let Ok(entry) = lib.get::<unsafe extern "C" fn(CFRef) -> bool>(b"bundleEntry\0") else {
            bail!("bundleEntry introuvable : ce n'est pas un plugin VST3");
        };
        if !entry(b.0) {
            bail!("bundleEntry a échoué");
        }
    }
    // Le plugin garde cette référence tant qu'il est chargé, c'est-à-dire jusqu'à la fermeture.
    std::mem::forget(b);
    Ok(lib.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un vrai petit plugin Mac, dont le programme ne porte pas le nom du dossier : il est trouvé,
    /// chargé, et reçoit bien son propre dossier avant qu'on lui demande sa fabrique.
    #[test]
    fn a_mac_bundle_is_loaded_and_told_where_it_lives() {
        let root = std::env::temp_dir().join(format!("grl-bundle-{}", std::process::id()));
        let bundle = root.join("Essai Gaudio 1.2.vst3");
        let macos = bundle.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Autre Nom</string>
<key>CFBundleIdentifier</key><string>pro.gaudio.essai</string>
<key>CFBundlePackageType</key><string>BNDL</string>
</dict></plist>"#,
        )
        .unwrap();
        let c = root.join("essai.c");
        std::fs::write(
            &c,
            r#"#include <CoreFoundation/CoreFoundation.h>
#include <stdbool.h>
#include <stdlib.h>
static bool known = false;
bool bundleEntry(CFBundleRef b) {
    CFStringRef id = b ? CFBundleGetIdentifier(b) : NULL;
    known = id && CFEqual(id, CFSTR("pro.gaudio.essai"));
    return known;
}
bool bundleExit(void) { return true; }
void *GetPluginFactory(void) { if (!known) abort(); return NULL; }
"#,
        )
        .unwrap();
        let built = std::process::Command::new("cc")
            .args(["-bundle", "-framework", "CoreFoundation", "-o"])
            .arg(macos.join("Autre Nom"))
            .arg(&c)
            .status()
            .unwrap();
        assert!(built.success());
        assert!(executable(&bundle).unwrap().ends_with("Contents/MacOS/Autre Nom"));
        let e = crate::vst::module::load(&bundle).err().expect("sa fabrique est vide exprès");
        assert_eq!(format!("{e:#}"), "la fabrique du plugin est vide");
        assert!(executable(&root.join("absent.vst3")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
