//! Garde-fou en C autour des plugins (Windows et Mac), puis icône et version de l'exe Windows
//! (`assets/app.rc`, compilé avec rc.exe du Windows SDK).

use std::path::PathBuf;

fn rc_exe() -> Option<PathBuf> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&kits)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path().join("x64").join("rc.exe")))
        .filter(|p| p.exists())
        .collect();
    found.sort();
    found.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/gaudio.ico");
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if system == "macos" {
        println!("cargo:rerun-if-changed=src/vst/garde_mac.cpp");
        cc::Build::new().cpp(true).std("c++17").file("src/vst/garde_mac.cpp").compile("grl_garde");
    }
    if system != "windows" {
        return;
    }
    // Garde-fou autour des plugins : rattraper un plantage demande un peu de C (__try / __except).
    println!("cargo:rerun-if-changed=src/vst/garde.c");
    cc::Build::new().file("src/vst/garde.c").compile("grl_garde");
    let Some(rc) = rc_exe() else {
        println!("cargo:warning=rc.exe introuvable : exe sans icône");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.res");
    let ok = std::process::Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg("assets/app.rc")
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=échec de rc.exe : exe sans icône");
    }
}