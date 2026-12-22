//! Le gardien : relance Rack Live, et le son, si l'appli tombe malgré le garde-fou.
//!
//! Rack Live lance une copie minuscule de lui-même (`--gardien`) qui ne fait qu'attendre sa fin.
//! Fermeture normale, fin de tâche ou arrêt de Windows : le gardien s'en va. Plantage : il
//! relance l'appli (`--reprise`), qui recharge la session et redémarre le son.
//!
//! Deux petits fichiers du dossier des réglages l'aident :
//! - `en-cours.json` : ce que l'appli faisait (son en marche, plugin en chargement) ;
//! - `plantage.bin` : code et adresse du plantage, écrits au dernier moment.

// Pas encore branché sur Mac : la relance n'y existe pas.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub const ARG: &str = "--gardien";
pub const RESUME: &str = "--reprise";

/// Un plugin bloque le fil audio : Rack Live s'arrête lui-même avec ce code pour être relancé.
const FROZEN: u32 = 0xE047_0001;
/// Relances de suite, quand l'appli retombe en moins d'une minute.
const MAX_IN_A_ROW: u32 = 3;

/// Ce que l'appli était en train de faire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doing {
    /// Fermeture demandée : ce qui arrive ensuite n'appelle aucune relance.
    pub closed: bool,
    pub audio: bool,
    /// Plugin (identifiant) en cours de chargement, ou qui bloque le son.
    pub plugin: Option<u64>,
    /// Où chaque plugin est rangé en mémoire, pour nommer le responsable d'un plantage.
    pub modules: Vec<(u64, PathBuf)>,
}

/// Dernier mot d'un plantage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LastWords {
    pub code: u32,
    /// Début du module (DLL) où se trouvait l'instruction fautive.
    pub base: u64,
}

/// Relance après un plantage : ce qu'on sait de la séance interrompue.
#[derive(Clone, Debug, Default)]
pub struct Resume {
    /// Plantages de suite.
    pub count: u32,
    pub doing: Doing,
    pub crash: Option<LastWords>,
}

impl Resume {
    /// Plugin dans lequel l'appli a planté, si c'en est un.
    pub fn culprit(&self) -> Option<&PathBuf> {
        let c = self.crash?;
        self.doing.modules.iter().find(|(base, _)| *base == c.base).map(|(_, p)| p)
    }

    /// Cause en clair, pour le journal.
    pub fn cause(&self) -> String {
        let what = match self.crash {
            Some(c) if c.code == FROZEN => "un plugin bloquait le son".into(),
            Some(c) => crate::vst::garde::describe(c.code),
            None => "cause inconnue".into(),
        };
        match self.culprit().and_then(|p| p.file_name()) {
            Some(n) => format!("{}, {what}", n.to_string_lossy()),
            None => what,
        }
    }

    /// Faut-il laisser ce plugin de côté cette fois ? Oui s'il se chargeait ou bloquait le son ;
    /// et, dès le deuxième plantage de suite, s'il est dans le module fautif.
    pub fn sets_aside(&self, uid: u64, path: &PathBuf) -> bool {
        self.doing.plugin == Some(uid) || (self.count >= 2 && self.culprit() == Some(path))
    }
}

/// Que faire quand l'appli s'arrête ? `Some(n)` : la relancer, n-ième plantage de suite.
fn verdict(code: u32, closed: bool, ran: Duration, before: u32) -> Option<u32> {
    // Un plantage a un code « grave » de Windows ; 101 est une erreur interne de Rust. La fin de
    // tâche (1), Ctrl+C et l'arrêt de Windows n'en sont pas.
    const KILLED: u32 = u32::MAX;
    const CTRL_C: u32 = 0xC000_013A;
    const WINDOWS_CLOSING: u32 = 0xC000_0142;
    let crash = code == 101 || (code >= 0x8000_0000 && ![KILLED, CTRL_C, WINDOWS_CLOSING].contains(&code));
    if closed || !crash {
        return None;
    }
    let n = if ran >= Duration::from_secs(60) { 1 } else { before + 1 };
    (n <= MAX_IN_A_ROW).then_some(n)
}

// ---------------------------------------------------------------------------
// Côté appli
// ---------------------------------------------------------------------------

static ON: AtomicBool = AtomicBool::new(false);
static DOING: Mutex<Option<Doing>> = Mutex::new(None);
static RESUMED: OnceLock<Resume> = OnceLock::new();

fn doing_path() -> PathBuf {
    crate::session::config_dir().join("en-cours.json")
}

fn words_path() -> PathBuf {
    crate::session::config_dir().join("plantage.bin")
}

fn read_doing() -> Doing {
    std::fs::read(doing_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn read_words() -> Option<LastWords> {
    let b = std::fs::read(words_path()).ok()?;
    Some(LastWords { code: u32::from_le_bytes(b.get(..4)?.try_into().ok()?), base: u64::from_le_bytes(b.get(4..12)?.try_into().ok()?) })
}

/// Au lancement de l'appli : lit ce que faisait la séance précédente, puis poste le gardien.
pub fn begin(args: &[String]) {
    let after = |k: usize| args.iter().position(|a| a == RESUME).and_then(|i| args.get(i + k)).and_then(|n| n.parse::<u32>().ok());
    let previous = Resume {
        count: after(1).unwrap_or(0),
        doing: read_doing(),
        // Certains arrêts (mémoire abîmée…) ne laissent pas de dernier mot : reste le code de fin.
        crash: read_words().or(after(2).map(|code| LastWords { code, base: 0 })),
    };
    let count = previous.count;
    let _ = RESUMED.set(previous);
    // `closed` à vrai d'abord : la ligne d'après écrit donc toujours un état tout neuf.
    *DOING.lock() = Some(Doing { closed: true, ..Default::default() });
    ON.store(true, Ordering::Release);
    update(|d| d.closed = false);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        let (date, time) = crate::journal::now();
        crate::journal::append(&date, &time, &format!("Erreur interne : {i}"));
        default(i);
    }));
    #[cfg(windows)]
    win::begin(count);
    #[cfg(not(windows))]
    let _ = count;
}

/// La séance interrompue, si on vient d'être relancé par le gardien.
pub fn resumed() -> Option<&'static Resume> {
    previous().filter(|r| r.count > 0)
}

/// Ce qu'on sait de la séance précédente, quelle que soit la façon dont elle a fini.
pub fn previous() -> Option<&'static Resume> {
    #[cfg(test)]
    if let Some(r) = PRETEND.get() {
        return Some(r);
    }
    RESUMED.get()
}

#[cfg(test)]
thread_local! {
    /// Séance précédente inventée par un essai, pour son seul fil.
    static PRETEND: std::cell::Cell<Option<&'static Resume>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub fn pretend(r: Option<Resume>) {
    PRETEND.set(r.map(|r| &*Box::leak(Box::new(r))));
}

/// Note ce que fait l'appli (écrit seulement si ça change ; rien pendant les essais).
pub fn update(f: impl FnOnce(&mut Doing)) {
    if !ON.load(Ordering::Acquire) {
        return;
    }
    let mut g = DOING.lock();
    let Some(d) = g.as_mut() else { return };
    let before = d.clone();
    f(d);
    if *d != before {
        let _ = std::fs::write(doing_path(), serde_json::to_vec(d).unwrap_or_default());
    }
}

/// Fermeture demandée : plus de relance, et la fermeture ne peut pas rester bloquée.
pub fn closing() {
    if !ON.load(Ordering::Acquire) {
        return;
    }
    update(|d| d.closed = true);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(15));
        stop_now(0);
    });
}

/// Fin immédiate, sans laisser les plugins faire quoi que ce soit.
pub fn stop_now(code: u32) -> ! {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}

// ---------------------------------------------------------------------------
// Un plugin qui ne rend jamais la main bloque tout le son
// ---------------------------------------------------------------------------

/// Plugin que le fil audio est en train d'appeler (0 : aucun), et nombre d'appels.
static INSIDE: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);

/// Fil audio : avant et après chaque plugin.
#[inline]
pub fn enter(uid: u64) {
    CALLS.fetch_add(1, Ordering::Relaxed);
    INSIDE.store(uid, Ordering::Release);
}

#[inline]
pub fn leave() {
    INSIDE.store(0, Ordering::Release);
}

/// Repère un plugin resté dans le même appel. On compte des coups d'œil et non des secondes :
/// un ordinateur qui sort de veille n'est pas un plugin bloqué.
#[derive(Default)]
struct Watch {
    last: (u64, u64),
    same: u32,
}

impl Watch {
    const EVERY: Duration = Duration::from_millis(250);
    /// Cinq secondes.
    const LOOKS: u32 = 20;

    fn look(&mut self, inside: u64, calls: u64) -> Option<u64> {
        if inside == 0 || (inside, calls) != self.last {
            self.last = (inside, calls);
            self.same = 0;
            return None;
        }
        self.same += 1;
        (self.same >= Self::LOOKS).then_some(inside)
    }
}

/// Surveille le fil audio pendant ce temps, et rend le plugin qui le bloque.
pub fn watch_for(time: Duration) -> Option<u64> {
    let t0 = std::time::Instant::now();
    let mut w = Watch::default();
    while t0.elapsed() < time {
        std::thread::sleep(Watch::EVERY);
        let stuck = w.look(INSIDE.load(Ordering::Acquire), CALLS.load(Ordering::Relaxed));
        if stuck.is_some() {
            return stuck;
        }
    }
    None
}

#[cfg(windows)]
pub use win::{guard_main, module_base, set_last_words};

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::io::IntoRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicIsize;
    use std::time::Instant;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX,
    };
    use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, OpenProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    /// `plantage.bin`, ouvert d'avance : au moment du plantage, on ne peut presque plus rien faire.
    static WORDS: AtomicIsize = AtomicIsize::new(0);

    pub fn begin(count: u32) {
        if let Ok(f) = std::fs::File::create(words_path()) {
            WORDS.store(f.into_raw_handle() as isize, Ordering::Release);
        }
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
        set_last_words();
        if let Ok(exe) = std::env::current_exe() {
            let r = Command::new(exe)
                .args([ARG, &std::process::id().to_string(), &count.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
            if let Err(e) = r {
                log::warn!("gardien non lancé : {e}");
            }
        }
        std::thread::spawn(|| {
            if let Some(uid) = watch_for(Duration::MAX) {
                update(|d| d.plugin = Some(uid));
                let (date, time) = crate::journal::now();
                crate::journal::append(&date, &time, "Un plugin bloque le son depuis 5 secondes : Rack Live se relance sans lui");
                stop_now(FROZEN);
            }
        });
    }

    /// Début du module qui contient cette adresse. Sans danger pendant un plantage.
    pub fn module_base(addr: usize) -> u64 {
        unsafe {
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let n = VirtualQuery(addr as *const c_void, &mut m, std::mem::size_of::<MEMORY_BASIC_INFORMATION>());
            if n == 0 { 0 } else { m.AllocationBase as u64 }
        }
    }

    /// Pose notre dernière volonté en cas de plantage. Certains plugins la remplacent par la
    /// leur en se chargeant : à reposer après chaque chargement.
    pub fn set_last_words() {
        if ON.load(Ordering::Acquire) {
            unsafe { SetUnhandledExceptionFilter(Some(last_words)) };
        }
    }

    /// L'appli est perdue. Note le code et le module, puis finit tout de suite : le gardien
    /// relance plus vite que si Windows préparait son rapport. Aucune allocation, aucun verrou.
    unsafe extern "system" fn last_words(e: *const EXCEPTION_POINTERS) -> i32 {
        let r = &*(*e).ExceptionRecord;
        let code = r.ExceptionCode as u32;
        let mut b = [0u8; 12];
        b[..4].copy_from_slice(&code.to_le_bytes());
        b[4..].copy_from_slice(&module_base(r.ExceptionAddress as usize).to_le_bytes());
        let mut n = 0;
        WriteFile(WORDS.load(Ordering::Acquire) as *mut c_void, b.as_ptr(), 12, &mut n, std::ptr::null_mut());
        TerminateProcess(GetCurrentProcess(), code);
        0
    }

    /// Le gardien lui-même : `--gardien <processus> <plantages de suite>`.
    pub fn guard_main(args: &[String]) -> i32 {
        let num = |i: usize| args.get(i).and_then(|v| v.parse::<u32>().ok());
        let (Some(pid), Some(before)) = (num(0), num(1)) else { return 2 };
        let t0 = Instant::now();
        let mut code = 0u32;
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return 1;
            }
            WaitForSingleObject(h, INFINITE);
            GetExitCodeProcess(h, &mut code);
            CloseHandle(h);
        }
        let closed = read_doing().closed;
        let Some(n) = verdict(code, closed, t0.elapsed(), before) else {
            if verdict(code, closed, Duration::from_secs(60), 0).is_some() {
                let (date, time) = crate::journal::now();
                crate::journal::append(&date, &time, "Rack Live s'est arrêté plusieurs fois de suite : pas de nouvelle relance");
            }
            return 0;
        };
        let Ok(exe) = std::env::current_exe() else { return 1 };
        match Command::new(exe).args([RESUME, &n.to_string(), &code.to_string()]).spawn() {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRASH: u32 = 0xC000_0005;
    const LONG: Duration = Duration::from_secs(3600);
    const SHORT: Duration = Duration::from_secs(5);

    #[test]
    fn only_a_real_crash_is_relaunched() {
        assert_eq!(verdict(CRASH, false, LONG, 0), Some(1));
        assert_eq!(verdict(FROZEN, false, LONG, 0), Some(1), "plugin qui bloque le son");
        assert_eq!(verdict(101, false, LONG, 0), Some(1), "erreur interne");
        assert_eq!(verdict(0, false, LONG, 0), None, "fermeture normale");
        assert_eq!(verdict(CRASH, true, LONG, 0), None, "plantage pendant la fermeture");
        for (code, what) in [(1, "fin de tâche"), (u32::MAX, "Stop-Process"), (0xC000_013A, "Ctrl+C"), (0x4001_0004, "arrêt de Windows"), (0xC000_0142, "Windows se ferme")] {
            assert_eq!(verdict(code, false, LONG, 0), None, "{what}");
        }
    }

    #[test]
    fn it_gives_up_after_three_crashes_in_a_row() {
        assert_eq!(verdict(CRASH, false, SHORT, 0), Some(1));
        assert_eq!(verdict(CRASH, false, SHORT, 1), Some(2));
        assert_eq!(verdict(CRASH, false, SHORT, 2), Some(3));
        assert_eq!(verdict(CRASH, false, SHORT, 3), None);
        assert_eq!(verdict(CRASH, false, LONG, 3), Some(1), "une heure sans souci : on repart de zéro");
    }

    #[test]
    fn the_culprit_is_named_and_set_aside() {
        let (a, b) = (PathBuf::from("C:/VST3/Fautif.vst3"), PathBuf::from("C:/VST3/Autre.vst3"));
        let mut r = Resume {
            count: 1,
            doing: Doing { modules: vec![(0x1000, b.clone()), (0x7000, a.clone())], ..Default::default() },
            crash: Some(LastWords { code: CRASH, base: 0x7000 }),
        };
        assert_eq!(r.cause(), "Fautif.vst3, accès mémoire interdit");
        assert!(!r.sets_aside(5, &a), "un seul plantage : on le recharge, le concert continue avec lui");
        r.count = 2;
        assert!(r.sets_aside(5, &a) && !r.sets_aside(6, &b), "deux de suite : on continue sans lui");
        r = Resume { count: 1, doing: Doing { plugin: Some(9), ..Default::default() }, crash: None };
        assert!(r.sets_aside(9, &b) && !r.sets_aside(8, &b), "il plantait en se chargeant, ou bloquait le son");
        assert_eq!(r.cause(), "cause inconnue");
    }

    #[test]
    fn a_plugin_stuck_in_one_call_is_seen_and_a_slow_one_is_not() {
        let mut w = Watch::default();
        for calls in 0..100 {
            assert_eq!(w.look(3, calls), None, "lent, mais il avance");
        }
        assert_eq!(w.look(0, 100), None);
        for _ in 0..100 {
            assert_eq!(w.look(0, 100), None, "son arrêté");
        }
        assert_eq!(w.look(7, 101), None);
        for _ in 1..Watch::LOOKS {
            assert_eq!(w.look(7, 101), None);
        }
        assert_eq!(w.look(7, 101), Some(7));
    }
}
