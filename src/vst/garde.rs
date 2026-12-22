//! Garde-fou : exécute un appel de plugin et rattrape son plantage (Windows, voir garde.c).
//!
//! Règle d'emploi : **un seul appel de plugin par garde**, avec uniquement des pointeurs et des
//! nombres dans la fermeture. Rien ne doit rester à libérer entre le plugin et le garde-fou,
//! puisqu'un plantage saute directement à la sortie.
//!
//! Ailleurs que sous Windows, l'appel est direct : c'est le gardien (`gardien.rs`) qui relance.

/// Plantage rattrapé : code Windows et adresse de l'instruction fautive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crash {
    pub code: u32,
    pub addr: u64,
}

#[cfg(windows)]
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

#[cfg(not(windows))]
pub fn run<R: Copy, F: FnOnce() -> R>(f: F) -> Result<R, Crash> {
    Ok(f())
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

#[cfg(all(test, windows))]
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
}
