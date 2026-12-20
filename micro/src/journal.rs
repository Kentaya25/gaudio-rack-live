//! Journal du module et de l'installation : `%ProgramData%\Gaudio Rack Live\micro\journal.txt`.
//! Jamais appelé depuis le thread audio.

use std::io::Write;

const TAILLE_MAX: u64 = 256 * 1024;

pub fn noter(msg: &str) {
    // Le dossier est créé (avec ses droits) par l'installation, jamais ici.
    let p = crate::lien::dossier().join("journal.txt");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > TAILLE_MAX) {
        let _ = std::fs::rename(&p, p.with_extension("ancien.txt"));
    }
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let exe = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "[{s}] [{exe}] {msg}");
    }
}
