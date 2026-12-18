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

/// Ce qu'une scène modifie sur un plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    /// Réglages et bypass.
    #[default]
    Full,
    /// Seulement allumé ou contourné : les réglages restent tels quels.
    BypassOnly,
    /// La scène ne touche pas à ce plugin.
    Ignore,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapEntry {
    pub uid: u64,
    pub bypass: bool,
    pub comp: String,
    pub ctrl: String,
    #[serde(default)]
    pub scope: Scope,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub name: String,
    pub entries: Vec<SnapEntry>,
    /// Pense-bête affiché en mode scène (« couplet 2 : reverb longue »).
    #[serde(default)]
    pub note: String,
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
    /// Plugins protégés : aucune scène ne les modifie (identifiants des modules).
    #[serde(default)]
    pub recall_safe: Vec<u64>,
    /// Commandes MIDI apprises (pédalier, contrôleur).
    #[serde(default)]
    pub midi_bindings: Vec<crate::control::Binding>,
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
            recall_safe: Vec::new(),
            midi_bindings: Vec::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    // Profil d'essai (développement) : réglages rangés à part, sans toucher à la vraie session.
    if let Some(dir) = std::env::var_os("GAUDIO_RACK_LIVE_PROFIL").filter(|d| !d.is_empty()) {
        let d = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&d);
        return d;
    }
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
mod compat_tests {
    use super::*;

    /// Une session de la version 0.5 (sans portée, note, protection ni MIDI appris) se relit telle quelle.
    #[test]
    fn reads_a_0_5_session() {
        let json = r#"{"slots":[],"snapshots":[{"name":"Couplet","entries":[{"uid":3,"bypass":true,"comp":"AA==","ctrl":""}]}],
                       "active_snapshot":0,"midi_program_change":true,"next_uid":4}"#;
        let s: Session = serde_json::from_str(json).unwrap();
        let e = &s.snapshots[0].entries[0];
        assert_eq!(e.scope, Scope::Full, "les anciennes scènes modifient tout, comme avant");
        assert!(s.snapshots[0].note.is_empty());
        assert!(s.recall_safe.is_empty() && s.midi_bindings.is_empty());
        // Et la nouvelle forme fait l'aller-retour.
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.snapshots[0].name, "Couplet");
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
