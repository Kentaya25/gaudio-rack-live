//! Garde-fou : exécute un appel de plugin et rattrape son plantage (garde.c sous Windows,
//! garde_mac.cpp sur Mac).
//!
//! Règle d'emploi : **un seul appel de plugin par garde**, avec uniquement des pointeurs et des
//! nombres dans la fermeture. Rien ne doit rester à libérer entre le plugin et le garde-fou,
//! puisqu'un plantage saute directement à la sortie.
//!
//! Ailleurs, l'appel est direct.

/// Plantage rattrapé : code (celui de Windows, sur Mac aussi) et adresse de l'instruction fautive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crash {
    pub code: u32,
    pub addr: u64,
}

#[cfg(any(windows, target_os = "macos"))]
pub fn run<R: Copy, F: FnOnce() -> R>(f: F) -> Result<R, Crash> {
    use std::ffi::c_void;

    extern "C" {
        fn grl_garde(f: extern "C-unwind" fn(*mut c_void), ctx: *mut c_void, code: *mut u32, addr: *mut u64) -> i32;
    }
    struct Call<F, R> {
        f: Option<F>,
        out: Option<R>,
    }
    extern "C-unwind" fn enter<R: Copy, F: FnOnce() -> R>(ctx: *mut c_void) {
        // SAFETY : `ctx` est le `Call` ci-dessous, vivant pendant tout l'appel.
        let c = unsafe { &mut *(ctx as *mut Call<F, R>) };
        if let Some(f) = c.f.take() {
            c.out = Some(f());
        }
    }
    let mut call = Call { f: Some(f), out: None };
    let (mut code, mut addr) = (0u32, 0u64);
    // SAFETY : `grl_garde` appelle `enter` une fois, avec ce pointeur, avant de rendre la main.
    let done = unsafe { grl_garde(enter::<R, F>, &mut call as *mut _ as *mut c_void, &mut code, &mut addr) };
    match call.out {
        Some(r) if done == 1 => Ok(r),
        // 0 voudrait dire « pas de plantage » pour le reste du programme.
        _ => Err(Crash { code: code.max(1), addr }),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn run<R: Copy, F: FnOnce() -> R>(f: F) -> Result<R, Crash> {
    Ok(f())
}

/// Remet le garde-fou en place après le chargement d'un plugin, qui a pu poser le sien.
#[cfg(target_os = "macos")]
pub fn put_back() {
    extern "C" {
        fn grl_garde_poser();
    }
    // SAFETY : sans argument ; ne fait que poser nos traitements de signaux.
    unsafe { grl_garde_poser() }
}

/// Plantage hors de tout appel gardé : `f` reçoit le code et l'adresse, et termine le programme.
#[cfg(target_os = "macos")]
pub fn on_fatal(f: extern "C" fn(u32, u64)) {
    extern "C" {
        fn grl_garde_fatal(f: extern "C" fn(u32, u64));
    }
    // SAFETY : `f` vit aussi longtemps que le programme.
    unsafe { grl_garde_fatal(f) }
}

/// Le plantage en clair, pour le journal.
pub fn describe(code: u32) -> String {
    match code {
        0xC000_0005 => "accès mémoire interdit".into(),
        0xC000_0094 | 0xC000_008E => "division par zéro".into(),
        0xC000_00FD => "pile débordée".into(),
        0xC000_001D => "instruction inconnue du processeur".into(),
        0xC000_0374 => "mémoire abîmée".into(),
        0xC000_0409 => "arrêt d'urgence".into(),
        101 => "erreur interne".into(),
        0xE06D_7363 => "erreur interne du plugin".into(),
        c => format!("code {c:08X}"),
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn a_healthy_call_returns_its_value() {
        assert_eq!(run(|| 41 + 1), Ok(42));
    }

    #[test]
    fn a_crash_is_caught_with_its_code_and_the_next_call_works() {
        let r = run(|| unsafe { std::ptr::read_volatile(std::hint::black_box(16usize) as *const u64) });
        let c = r.unwrap_err();
        assert_eq!(c.code, 0xC000_0005);
        assert_ne!(c.addr, 0);
        assert_eq!(describe(c.code), "accès mémoire interdit");
        assert_eq!(run(|| 7), Ok(7));
    }

    /// Mac : une erreur C++ sortie d'un plugin, une pile débordée, puis un autre fil.
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_errors_are_caught_on_any_thread() {
        use std::ffi::c_void;
        extern "C" {
            static _ZTIi: c_void;
            fn __cxa_allocate_exception(size: usize) -> *mut c_void;
        }
        extern "C-unwind" {
            fn __cxa_throw(what: *mut c_void, kind: *const c_void, drop: *const c_void) -> !;
        }
        #[inline(never)]
        #[allow(unconditional_recursion)]
        fn deeper(n: u64) -> u64 {
            let x = std::hint::black_box([n; 512]);
            deeper(n + 1).wrapping_add(x[(n % 512) as usize])
        }
        let all = || {
            let r = run(|| -> u8 { unsafe { __cxa_throw(__cxa_allocate_exception(4), &raw const _ZTIi, std::ptr::null()) } });
            assert_eq!(r.unwrap_err().code, 0xE06D_7363);
            assert_eq!(run(|| deeper(0)).unwrap_err().code, 0xC000_00FD);
            // Un garde dans un garde : seul l'appel du dedans tombe.
            assert_eq!(run(|| run(|| unsafe { std::ptr::read_volatile(std::hint::black_box(16usize) as *const u8) }).is_err()), Ok(true));
            assert_eq!(run(|| 7), Ok(7));
        };
        // Deux fois de suite : la pile de secours doit resservir après un premier plantage.
        all();
        all();
        std::thread::spawn(all).join().unwrap();
    }
}
