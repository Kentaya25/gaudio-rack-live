//! Journal des événements, daté, gardé dans `journal.txt` (dossier des réglages).
//! Sert à comprendre après coup ce qui s'est passé pendant un concert :
//! scènes rappelées, coupures, pannes de carte, et arrêts anormaux de l'appli.

use std::io::Write as _;
use std::path::PathBuf;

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
    fn clock_format() {
        let (d, t) = now();
        assert_eq!(t.len(), 8);
        assert!(d.len() >= 10);
    }
}
