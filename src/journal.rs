//! Journal des événements, daté, gardé dans `journal.txt` (dossier des réglages).
//! Sert à comprendre après coup ce qui s'est passé pendant un concert :
//! scènes rappelées, coupures, pannes de carte, et arrêts anormaux de l'appli.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Ligne écrite à la fermeture normale. Si la dernière ligne du journal n'est pas
/// celle-ci au lancement suivant, l'appli s'est arrêtée brutalement.
pub const CLOSED: &str = "Fermeture normale";
const MAX_BYTES: u64 = 1_000_000;

fn path() -> PathBuf {
    crate::session::config_dir().join("journal.txt")
}

/// Date et heure locales : (« 2026-12-18 », « 21:04:37 »).
pub fn now() -> (String, String) {
    #[cfg(windows)]
    {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        (
            format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay),
            format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond),
        )
    }
    #[cfg(not(windows))]
    {
        // SAFETY : `localtime_r` remplit la structure donnée, sans rien garder.
        let t = unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            let s = libc::time(std::ptr::null_mut());
            libc::localtime_r(&s, &mut t);
            t
        };
        (
            format!("{:04}-{:02}-{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday),
            format!("{:02}:{:02}:{:02}", t.tm_hour, t.tm_min, t.tm_sec),
        )
    }
}

/// Une date locale, à la minute.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Local {
    pub an: i32,
    pub mois: u32,
    pub jour: u32,
    pub heure: u32,
    pub minute: u32,
}

/// Date locale d'un fichier, avec l'heure d'été ou d'hiver de ce jour-là.
pub fn local(t: SystemTime) -> Local {
    let s = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        // Windows compte en dixièmes de microseconde depuis 1601.
        let v = s.saturating_add(11_644_473_600).saturating_mul(10_000_000);
        let f = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
        // SAFETY : structures simples, remplies par Windows, rien n'est gardé.
        let l = unsafe {
            let (mut u, mut l): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
            FileTimeToSystemTime(&f, &mut u);
            SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l);
            l
        };
        Local { an: l.wYear as i32, mois: l.wMonth as u32, jour: l.wDay as u32, heure: l.wHour as u32, minute: l.wMinute as u32 }
    }
    #[cfg(not(windows))]
    {
        // SAFETY : `localtime_r` remplit la structure donnée, sans rien garder.
        let l = unsafe {
            let mut l: libc::tm = std::mem::zeroed();
            libc::localtime_r(&(s as libc::time_t), &mut l);
            l
        };
        Local { an: l.tm_year + 1900, mois: l.tm_mon as u32 + 1, jour: l.tm_mday as u32, heure: l.tm_hour as u32, minute: l.tm_min as u32 }
    }
}

/// Le jour en clair : « » (aujourd'hui), « hier », « 14/12 » ou « 14/12/2025 ».
fn jour_en_clair(l: Local, maintenant: SystemTime) -> String {
    let meme = |a: Local, b: Local| (a.an, a.mois, a.jour) == (b.an, b.mois, b.jour);
    let auj = local(maintenant);
    if meme(l, auj) {
        String::new()
    } else if maintenant.checked_sub(Duration::from_secs(86_400)).is_some_and(|h| meme(l, local(h))) {
        "hier".into()
    } else if l.an == auj.an {
        format!("{:02}/{:02}", l.jour, l.mois)
    } else {
        format!("{:02}/{:02}/{}", l.jour, l.mois, l.an)
    }
}

/// « aujourd'hui 21:47 », « hier 18:20 », « 14/12 23:05 », « 14/12/2025 ».
pub fn quand(t: SystemTime) -> String {
    let l = local(t);
    let h = format!("{:02}:{:02}", l.heure, l.minute);
    match jour_en_clair(l, SystemTime::now()).as_str() {
        "" => format!("aujourd'hui {h}"),
        j if j.len() > 5 => j.to_string(),
        j => format!("{j} {h}"),
    }
}

/// Dans une phrase : « à 21:47 », « hier à 18:20 », « le 14/12 à 23:05 ».
pub fn a_quand(t: SystemTime) -> String {
    let l = local(t);
    let h = format!("{:02}:{:02}", l.heure, l.minute);
    match jour_en_clair(l, SystemTime::now()).as_str() {
        "" => format!("à {h}"),
        "hier" => format!("hier à {h}"),
        j => format!("le {j} à {h}"),
    }
}

/// Ajoute une ligne au fichier (jamais pendant les tests).
pub fn append(date: &str, time: &str, msg: &str) {
    if cfg!(test) {
        return;
    }
    let p = path();
    // Au-delà d'un Mo, l'ancien journal devient journal.ancien.txt.
    if std::fs::metadata(&p).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&p, p.with_file_name("journal.ancien.txt"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{date} {time}  {msg}");
    }
}

/// Vrai si la session précédente ne s'est pas terminée normalement
/// (plantage, fin de tâche forcée, coupure de courant).
pub fn previous_run_ended_abruptly() -> bool {
    let Ok(text) = std::fs::read_to_string(path()) else { return false };
    ended_abruptly(&text)
}

fn ended_abruptly(text: &str) -> bool {
    match text.lines().rev().find(|l| !l.trim().is_empty()) {
        Some(last) => !last.trim_end().ends_with(CLOSED),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_abrupt_end() {
        assert!(!ended_abruptly(""));
        assert!(!ended_abruptly("2026-12-18 21:00:00  Démarrage\n2026-12-18 23:00:00  Fermeture normale\n\n"));
        assert!(ended_abruptly("2026-12-18 21:00:00  Démarrage\n2026-12-18 21:30:00  Scène « Refrain » rappelée\n"));
    }

    #[test]
    fn dates_read_like_a_person_says_them() {
        let now = SystemTime::now();
        let l = local(now);
        let (d, t) = super::now();
        assert_eq!(d, format!("{:04}-{:02}-{:02}", l.an, l.mois, l.jour), "même jour que l'horloge");
        assert!(t[..2] == format!("{:02}", l.heure) || l.minute == 59, "même heure, fuseau compris");
        // Le 15 du mois à midi : loin des changements de jour et d'heure.
        let midi = std::time::UNIX_EPOCH + Duration::from_secs(1_765_800_000); // 15/12/2025, 12:00 UTC
        let j = |s: u64| jour_en_clair(local(midi - Duration::from_secs(s)), midi);
        assert_eq!((j(0).as_str(), j(86_400).as_str(), j(3 * 86_400).as_str(), j(400 * 86_400).as_str()), ("", "hier", "12/12", "10/11/2024"));
        assert!(quand(now).starts_with("aujourd'hui ") && a_quand(now).starts_with("à "));
        assert_eq!(quand(midi), "15/12/2025");
    }

    #[test]
    fn clock_format() {
        let (d, t) = now();
        assert_eq!(t.len(), 8);
        assert!(d.len() >= 10);
    }
}
