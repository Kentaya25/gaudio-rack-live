//! Sauvegarde de la session (chaîne, états des plugins, snapshots, réglages audio).

use std::path::{Path, PathBuf};

use anyhow::Result;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::engine::AudioSettings;
use crate::vst::module::ClassEntry;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SlotConfig {
    pub uid: u64,
    pub entry: ClassEntry,
    pub bypass: bool,
    #[serde(default)]
    pub comp: String,
    #[serde(default)]
    pub ctrl: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapEntry {
    pub uid: u64,
    pub bypass: bool,
    pub comp: String,
    pub ctrl: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub name: String,
    pub entries: Vec<SnapEntry>,
}

fn one() -> f32 {
    0.0
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub audio: AudioSettings,
    #[serde(default)]
    pub slots: Vec<SlotConfig>,
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub active_snapshot: Option<usize>,
    #[serde(default = "one")]
    pub in_gain_db: f32,
    #[serde(default = "one")]
    pub out_gain_db: f32,
    #[serde(default)]
    pub extra_vst3_paths: Vec<PathBuf>,
    #[serde(default)]
    pub midi_input: Option<String>,
    #[serde(default = "yes")]
    pub midi_program_change: bool,
    #[serde(default)]
    pub next_uid: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            audio: AudioSettings::default(),
            slots: Vec::new(),
            snapshots: Vec::new(),
            active_snapshot: None,
            in_gain_db: 0.0,
            out_gain_db: 0.0,
            extra_vst3_paths: Vec::new(),
            midi_input: None,
            midi_program_change: true,
            next_uid: 1,
        }
    }
}

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("Gaudio Rack Live");
    adopt_previous(&base.join("RackLive"), &d);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Premier lancement sous le nom Gaudio Rack Live : reprend la session et la liste de plugins de RackLive.
/// Copie (et non déplacement) : l'ancienne version reste utilisable avec ses propres réglages.
fn adopt_previous(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    if std::fs::create_dir_all(new).is_err() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(old) {
        for e in entries.flatten() {
            if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                let _ = std::fs::copy(e.path(), new.join(e.file_name()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::adopt_previous;

    #[test]
    fn previous_settings_are_copied_once() {
        let root = std::env::temp_dir().join(format!("grl-test-{}", std::process::id()));
        let (old, new) = (root.join("RackLive"), root.join("Gaudio Rack Live"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("session.json"), b"{\"a\":1}").unwrap();
        adopt_previous(&old, &new);
        assert_eq!(std::fs::read(new.join("session.json")).unwrap(), b"{\"a\":1}");
        assert!(old.join("session.json").exists(), "l'ancien dossier reste intact");
        std::fs::write(old.join("session.json"), b"{\"a\":2}").unwrap();
        adopt_previous(&old, &new);
        assert_eq!(std::fs::read(new.join("session.json")).unwrap(), b"{\"a\":1}", "pas de seconde copie");
        let _ = std::fs::remove_dir_all(&root);
    }
}

pub fn session_path() -> PathBuf {
    config_dir().join("session.json")
}

pub fn plugin_cache_path() -> PathBuf {
    config_dir().join("plugins.json")
}

pub fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(s).unwrap_or_default()
}

/// Écriture atomique : fichier temporaire puis renommage, avec copie de secours.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    if path.exists() {
        let _ = std::fs::copy(path, path.with_extension("json.bak"));
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let try_read = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<T>(&b).ok());
    try_read(path).or_else(|| try_read(&path.with_extension("json.bak")))
}
