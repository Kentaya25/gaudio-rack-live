//! Sauvegarde de la session (chaîne, états des plugins, snapshots, réglages audio).

use std::path::{Path, PathBuf};

use anyhow::Result;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::engine::{AudioSettings, MICRO_BASE};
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
    /// Dosage du plugin : 1 = tout traité, 0 = son direct.
    #[serde(default = "full")]
    pub mix: f32,
}

fn full() -> f32 {
    1.0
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
    #[serde(default = "full")]
    pub mix: f32,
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

/// Une paire de sortie de la carte (canaux comptés à partir de 0 ; égaux = sortie mono).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutPair {
    pub l: usize,
    pub r: usize,
}

impl OutPair {
    /// Un seul canal de la carte, en mono (gauche et droite mélangées).
    pub fn mono(c: usize) -> OutPair {
        OutPair { l: c, r: c }
    }

    pub fn is_mono(&self) -> bool {
        self.l == self.r
    }

    /// Les deux sorties ont-elles un canal en commun (5-6 et 5) ?
    pub fn overlaps(&self, o: &OutPair) -> bool {
        [self.l, self.r].iter().any(|c| *c == o.l || *c == o.r)
    }

    /// Volume et coupure de cette sortie (0 dB et active si jamais réglée).
    pub fn level<'a>(&self, outputs: &'a [OutputLevel]) -> Option<&'a OutputLevel> {
        outputs.iter().find(|o| o.l == self.l && o.r == self.r)
    }

    /// Sortie vers le Micro Windows de place `k`.
    pub fn micro(k: usize) -> OutPair {
        OutPair { l: MICRO_BASE + 2 * k, r: MICRO_BASE + 2 * k + 1 }
    }

    /// Place du Micro Windows visé (`None` : sortie de la carte).
    pub fn micro_place(&self) -> Option<usize> {
        (self.l >= MICRO_BASE).then(|| (self.l - MICRO_BASE) / 2)
    }
}

/// Branche ou débranche une sortie. Un rack envoie une paire en stéréo ou l'un de ses canaux en
/// mono, pas les deux : la nouvelle sortie prend la place de celle qu'elle recouvre.
pub fn toggle_out(outs: &[OutPair], o: OutPair) -> Vec<OutPair> {
    if outs.contains(&o) {
        return outs.iter().copied().filter(|x| *x != o).collect();
    }
    let mut v: Vec<OutPair> = Vec::with_capacity(outs.len() + 1);
    let mut placed = false;
    for x in outs {
        if !x.overlaps(&o) {
            v.push(*x);
        } else if !placed {
            v.push(o);
            placed = true;
        }
    }
    if !placed {
        v.push(o);
    }
    v
}

/// Volume et coupure d'une sortie (tranches de sortie de la Console).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputLevel {
    pub l: usize,
    pub r: usize,
    #[serde(default)]
    pub db: f32,
    #[serde(default)]
    pub mute: bool,
}

/// Ce que montre le haut de la Console (choisi dans Réglages).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConsoleTop {
    /// Le conducteur des scènes, avec Précédente et GO.
    Scenes,
    /// L'état de chaque rack : CPU, retard, alertes ; l'heure et la durée du concert.
    #[default]
    Etat,
    /// Rien : les faders prennent toute la hauteur.
    Rien,
}

fn show_all<const N: usize>() -> [bool; N] {
    [true; N]
}

/// Un rack : son nom, sa couleur, ses branchements et sa chaîne de plugins.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RackConfig {
    pub id: u64,
    pub name: String,
    /// Couleur d'accent (indice dans la palette des racks).
    #[serde(default)]
    pub color: usize,
    /// Canaux d'entrée gauche et droit (égaux = mono).
    #[serde(default)]
    pub in_l: usize,
    #[serde(default)]
    pub in_r: usize,
    #[serde(default)]
    pub outs: Vec<OutPair>,
    #[serde(default = "one")]
    pub in_gain_db: f32,
    #[serde(default = "one")]
    pub out_gain_db: f32,
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub slots: Vec<SlotConfig>,
    /// Taille du rack à l'écran : 12 ou 24 unités (U).
    #[serde(default = "twelve")]
    pub units: usize,
    /// Phase de l'entrée inversée.
    #[serde(default)]
    pub invert: bool,
    /// Niveau envoyé vers chaque sortie (dB), quand il n'est pas à 0 dB.
    #[serde(default)]
    pub out_levels: Vec<(OutPair, f32)>,
    /// Niveau des sorties débranchées depuis l'ouverture : rebranchée, une sortie le retrouve.
    #[serde(skip)]
    pub past_levels: Vec<(OutPair, f32)>,
}

fn twelve() -> usize {
    12
}

/// Entrée d'un rack qui n'en a pas : il ne reçoit aucun son (racks vides de base).
pub const NO_INPUT: usize = usize::MAX;

/// Tailles de texte proposées dans Réglages.
pub const TEXT_SIZES: [f32; 3] = [1.0, 1.15, 1.3];

/// Raccourcis du nombre de racks proposés dans Réglages (« − » et « + » donnent tous les autres).
pub const RACK_CHOICES: [usize; 6] = [2, 4, 8, 16, 24, 32];

fn eight() -> usize {
    8
}

impl RackConfig {
    /// Le rack reçoit-il une entrée de la carte ?
    pub fn has_input(&self) -> bool {
        self.in_l != NO_INPUT && self.in_r != NO_INPUT
    }

    /// Rack vide de base : ni plugin ni entrée, et éteint ; il attend qu'on s'en serve.
    pub fn is_unused(&self) -> bool {
        self.slots.is_empty() && !self.has_input()
    }

    pub fn new(id: u64, name: String, color: usize, input: (usize, usize), outs: Vec<OutPair>) -> RackConfig {
        RackConfig {
            id,
            name,
            color,
            in_l: input.0,
            in_r: input.1,
            outs,
            in_gain_db: 0.0,
            out_gain_db: 0.0,
            on: true,
            mute: false,
            solo: false,
            slots: Vec::new(),
            units: 12,
            invert: false,
            out_levels: Vec::new(),
            past_levels: Vec::new(),
        }
    }

    /// Le rack sans ses plugins : ce que les pages affichent, sans copier leurs réglages à chaque image.
    pub fn face(&self) -> RackConfig {
        RackConfig {
            id: self.id,
            name: self.name.clone(),
            color: self.color,
            in_l: self.in_l,
            in_r: self.in_r,
            outs: self.outs.clone(),
            in_gain_db: self.in_gain_db,
            out_gain_db: self.out_gain_db,
            on: self.on,
            mute: self.mute,
            solo: self.solo,
            slots: Vec::new(),
            units: self.units,
            invert: self.invert,
            out_levels: self.out_levels.clone(),
            past_levels: self.past_levels.clone(),
        }
    }

    /// Niveau envoyé vers la sortie `o` (dB).
    pub fn out_db(&self, o: &OutPair) -> f32 {
        self.out_levels.iter().find(|(p, _)| p == o).map_or(0.0, |(_, d)| *d)
    }

    /// Change les sorties du rack. Une sortie qui passe de stéréo à mono (ou l'inverse) garde le
    /// niveau envoyé ; une sortie débranchée puis rebranchée le retrouve : pas de saut de volume.
    pub fn set_outs(&mut self, outs: Vec<OutPair>) {
        let carried: Vec<(OutPair, f32)> = outs
            .iter()
            .filter(|o| !self.outs.contains(o))
            .filter_map(|o| {
                let near = self.outs.iter().filter(|x| x.overlaps(o)).map(|x| self.out_db(x)).reduce(f32::min);
                near.or_else(|| self.past_levels.iter().find(|(p, _)| p == o).map(|(_, d)| *d)).map(|db| (*o, db))
            })
            .collect();
        for o in self.outs.iter().filter(|o| !outs.contains(o)) {
            let db = self.out_db(o);
            self.past_levels.retain(|(p, _)| p != o);
            self.past_levels.push((*o, db));
        }
        self.outs = outs;
        for (o, db) in carried {
            self.set_out_db(o, db);
        }
        let keep = self.outs.clone();
        self.out_levels.retain(|(p, _)| keep.contains(p));
    }

    pub fn set_out_db(&mut self, o: OutPair, db: f32) {
        self.out_levels.retain(|(p, _)| *p != o);
        if db.abs() > 0.05 {
            self.out_levels.push((o, db));
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub audio: AudioSettings,
    /// Les racks (au moins un). Une session 0.6 n'en a pas : sa chaîne devient « Rack 1 ».
    #[serde(default)]
    pub racks: Vec<RackConfig>,
    /// Rack affiché à l'écran Rack.
    #[serde(default)]
    pub current_rack: usize,
    /// Retarde les racks rapides pour qu'ils arrivent en même temps que le plus lent de la même sortie.
    #[serde(default = "yes")]
    pub align_outputs: bool,
    /// Chaîne de la version 0.6 (un seul rack) ; vide ensuite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<SlotConfig>,
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub active_snapshot: Option<usize>,
    /// La scène en cours a été supprimée : place du conducteur où GO reprend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_snapshot: Option<usize>,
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
    /// Volume général (maître), en dB.
    #[serde(default)]
    pub master_db: f32,
    /// Volume et coupure de chaque sortie réglée (les autres sont à 0 dB).
    #[serde(default)]
    pub outputs: Vec<OutputLevel>,
    /// Taille du texte : 100, 115 ou 130 % (rang dans `TEXT_SIZES`).
    #[serde(default)]
    pub text_size: usize,
    /// Haut de la Console.
    #[serde(default)]
    pub console_top: ConsoleTop,
    /// Parties des tranches affichées : entrée, chaîne, départs, fader.
    #[serde(default = "show_all")]
    pub console_show: [bool; 4],
    /// Colonnes affichées de la page Rack : les racks, la bibliothèque, l'unité choisie.
    #[serde(default = "show_all")]
    pub rack_show: [bool; 3],
    /// Page Scènes : « Au GO, ça change », et les racks en accès direct.
    #[serde(default = "show_all")]
    pub scenes_show: [bool; 2],
    /// Page Routing en câbles (sinon en grille).
    #[serde(default)]
    pub routing_cables: bool,
    /// Appareils MIDI connus (allumés ou non), dans l'ordre où ils sont apparus.
    #[serde(default)]
    pub midi_devices: Vec<MidiDevice>,
    /// Le clavier de l'ordi pilote les assignations « touche ».
    #[serde(default = "yes")]
    pub keys_on: bool,
    /// Nombre de racks de base du projet (8 par défaut) : le projet est complété par des racks vides.
    #[serde(default = "eight")]
    pub base_racks: usize,
    /// Cet ordinateur : un nombre au hasard, pour reconnaître un projet fait ailleurs (0 : pas encore tiré).
    #[serde(default)]
    pub poste: u64,
    /// Le projet ouvert (`None` : session d'avant les projets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projet: Option<crate::projet::Pointeur>,
}

/// Un appareil MIDI et ses réglages. Il n'est écouté que s'il est allumé : sous Windows,
/// une entrée MIDI ouverte par Rack Live n'est plus disponible pour les autres logiciels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiDevice {
    pub name: String,
    #[serde(default)]
    pub on: bool,
    /// Canal écouté (0 à 15) ; `None` : tous.
    #[serde(default)]
    pub channel: Option<u8>,
    /// Un Program Change n rappelle la scène n+1.
    #[serde(default = "yes")]
    pub program_change: bool,
}

impl MidiDevice {
    pub fn new(name: &str) -> Self {
        MidiDevice { name: name.to_string(), on: false, channel: None, program_change: true }
    }
}

impl Session {
    /// Sessions d'avant la 0.9 : un seul appareil choisi dans Réglages audio. Il devient
    /// le premier appareil de la liste, allumé, avec le réglage Program Change d'alors.
    pub fn migrate_midi(&mut self) {
        if self.midi_devices.is_empty() {
            if let Some(name) = self.midi_input.clone() {
                self.midi_devices.push(MidiDevice { name, on: true, channel: None, program_change: self.midi_program_change });
            }
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Session {
            audio: AudioSettings::default(),
            racks: Vec::new(),
            current_rack: 0,
            align_outputs: true,
            slots: Vec::new(),
            snapshots: Vec::new(),
            active_snapshot: None,
            resume_snapshot: None,
            in_gain_db: 0.0,
            out_gain_db: 0.0,
            extra_vst3_paths: Vec::new(),
            midi_input: None,
            midi_program_change: true,
            next_uid: 1,
            recall_safe: Vec::new(),
            midi_bindings: Vec::new(),
            master_db: 0.0,
            outputs: Vec::new(),
            text_size: 0,
            console_top: ConsoleTop::Etat,
            console_show: show_all(),
            rack_show: show_all(),
            scenes_show: show_all(),
            routing_cables: false,
            midi_devices: Vec::new(),
            keys_on: true,
            base_racks: 8,
            poste: 0,
            projet: None,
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
    // Essais automatiques : jamais dans les vrais réglages.
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!("grl-essais-{}-{:?}", std::process::id(), std::thread::current().id()));
    #[cfg(not(test))]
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
        assert!(s.midi_devices.is_empty() && s.keys_on);
        // Et la nouvelle forme fait l'aller-retour.
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.snapshots[0].name, "Couplet");
    }

    /// Une session 0.6 (une seule chaîne, canaux dans les réglages audio) devient « Rack 1 », sans rien perdre.
    #[test]
    fn a_0_6_session_becomes_rack_1() {
        let json = r#"{"audio":{"host":"ASIO","input":"","output":"Orion","sample_rate":48000,"buffer":128,
                        "in_l":4,"in_r":4,"out_l":2,"out_r":3,"autostart":true},
                       "slots":[{"uid":7,"entry":{"path":"x.vst3","cid":"00","name":"Comp","vendor":"V","category":"Audio Module Class","sub_categories":"","version":"1"},"bypass":true}],
                       "in_gain_db":3.0,"out_gain_db":-6.0,"next_uid":8}"#;
        let mut s: Session = serde_json::from_str(json).unwrap();
        assert!(s.align_outputs, "alignement coché par défaut");
        s.adopt_single_chain();
        assert_eq!(s.racks.len(), 1);
        let r = &s.racks[0];
        assert_eq!((r.name.as_str(), r.in_l, r.in_r), ("Rack 1", 4, 4));
        assert_eq!(r.outs, vec![OutPair { l: 2, r: 3 }]);
        assert_eq!((r.in_gain_db, r.out_gain_db), (3.0, -6.0));
        assert_eq!(r.slots.len(), 1);
        assert_eq!(r.slots[0].uid, 7);
        assert_eq!(r.units, 12, "rack de 12 U par défaut");
        assert!(s.slots.is_empty());
        // Une deuxième fois ne change rien.
        s.adopt_single_chain();
        assert_eq!(s.racks.len(), 1);
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.racks[0].slots[0].uid, 7);
    }
}

impl Session {
    /// Un rack vide de base, à ajouter en fin de liste : « Rack N », sans entrée ni sortie, éteint.
    pub fn empty_rack(&self) -> RackConfig {
        let id = self.racks.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let mut n = self.racks.len() + 1;
        while self.racks.iter().any(|r| r.name == format!("Rack {n}")) {
            n += 1;
        }
        let mut r = RackConfig::new(id, format!("Rack {n}"), self.racks.len() % crate::rack::RACK_COLORS, (NO_INPUT, NO_INPUT), Vec::new());
        r.on = false;
        r
    }

    /// Complète le projet par des racks vides jusqu'au nombre de racks de base.
    pub fn fill_base_racks(&mut self) {
        let goal = self.base_racks.clamp(1, crate::engine::MAX_RACKS);
        while self.racks.len() < goal {
            let r = self.empty_rack();
            self.racks.push(r);
        }
    }

    /// Sorties physiques utilisées, une par tranche de la Console : celles de la carte, puis les
    /// sorties Windows. Un canal en mono qui fait partie d'une paire utilisée reste dans la
    /// tranche de cette paire : c'est la même sortie de la carte.
    pub fn strips(&self) -> Vec<OutPair> {
        let mut all: Vec<OutPair> = Vec::new();
        for o in self.racks.iter().flat_map(|r| &r.outs) {
            if !all.contains(o) {
                all.push(*o);
            }
        }
        let mut v: Vec<OutPair> = all.iter().copied().filter(|o| !o.is_mono() || !all.iter().any(|x| !x.is_mono() && x.overlaps(o))).collect();
        v.sort_by_key(|o| (o.micro_place().is_some(), o.l, o.r));
        v
    }

    /// Les tranches de sortie ont changé (`before` : celles d'avant). Une sortie qui passe de stéréo
    /// à mono (ou l'inverse) garde son volume et sa coupure ; entre deux volumes, le plus bas.
    pub fn carry_outputs(&mut self, before: &[OutPair]) {
        for o in self.strips() {
            if before.contains(&o) {
                continue;
            }
            let old: Vec<(f32, bool)> = before.iter().filter(|b| b.overlaps(&o)).map(|b| b.level(&self.outputs).map_or((0.0, false), |x| (x.db, x.mute))).collect();
            if old.is_empty() {
                continue;
            }
            let (db, mute) = (old.iter().map(|x| x.0).fold(f32::INFINITY, f32::min), old.iter().any(|x| x.1));
            self.outputs.retain(|x| (x.l, x.r) != (o.l, o.r));
            if db != 0.0 || mute {
                self.outputs.push(OutputLevel { l: o.l, r: o.r, db, mute });
            }
        }
    }

    /// Retire les assignations MIDI en double (même déclencheur, même appareil, même action).
    pub fn dedup_bindings(&mut self) {
        let mut seen = Vec::new();
        self.midi_bindings.retain(|b| {
            let new = !seen.contains(b);
            if new {
                seen.push(*b);
            }
            new
        });
    }

    /// Session sans racks (0.6 ou neuve) : sa chaîne et ses canaux deviennent « Rack 1 ».
    pub fn adopt_single_chain(&mut self) {
        if !self.racks.is_empty() {
            return;
        }
        let a = &self.audio;
        let id = self.slots.iter().map(|s| s.uid).max().unwrap_or(0).max(self.next_uid) + 1;
        let mut r = RackConfig::new(id, "Rack 1".into(), 0, (a.in_l, a.in_r), vec![OutPair { l: a.out_l, r: a.out_r }]);
        r.in_gain_db = self.in_gain_db;
        r.out_gain_db = self.out_gain_db;
        r.slots = std::mem::take(&mut self.slots);
        self.next_uid = self.next_uid.max(id + 1);
        self.racks.push(r);
        self.current_rack = 0;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn duplicate_midi_bindings_are_dropped_once() {
        use super::*;
        let mut s: Session = serde_json::from_str(
            r#"{"midi_bindings":[
                {"trigger":{"Note":{"ch":9,"note":36}},"target":"Next"},
                {"trigger":{"Cc":{"ch":0,"cc":30}},"target":{"Scene":2}},
                {"trigger":{"Note":{"ch":9,"note":36}},"target":"Next"},
                {"trigger":{"Note":{"ch":9,"note":36}},"target":"Next","dev":7}]}"#,
        )
        .unwrap();
        s.dedup_bindings();
        assert_eq!(s.midi_bindings.len(), 3, "le double exact part, l'ordre et l'autre appareil restent");
        assert_eq!(s.midi_bindings[1].target, crate::control::Target::Scene(2));
        assert_eq!(s.midi_bindings[2].dev, 7);
    }

    #[test]
    fn projects_get_eight_empty_racks_that_stay_silent() {
        use super::*;
        // Session d'avant (un seul rack, pas de champ base_racks) : complétée à 8.
        let mut s: Session = serde_json::from_str(r#"{"racks":[{"id":4,"name":"Voix","in_l":0,"in_r":0,"outs":[{"l":0,"r":1}]}]}"#).unwrap();
        assert_eq!(s.base_racks, 8);
        s.fill_base_racks();
        assert_eq!(s.racks.len(), 8);
        assert_eq!(s.racks[0].name, "Voix");
        let names: Vec<&str> = s.racks.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names[1..], ["Rack 2", "Rack 3", "Rack 4", "Rack 5", "Rack 6", "Rack 7", "Rack 8"]);
        let mut ids: Vec<u64> = s.racks.iter().map(|r| r.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 8, "identifiants uniques");
        for r in &s.racks[1..] {
            assert!(r.is_unused() && !r.on && !r.has_input() && r.outs.is_empty(), "{} : vide, éteint, sans entrée ni sortie", r.name);
        }
        assert!(!s.racks[0].is_unused());
        // Relu tel quel après enregistrement.
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.racks[3].in_l, NO_INPUT);
        assert!(!back.racks[3].has_input());
        s.base_racks = 16;
        s.fill_base_racks();
        assert_eq!(s.racks.len(), 16);
    }

    #[test]
    fn mono_and_stereo_replace_each_other() {
        use super::*;
        let (p56, m5, m6, p12) = (OutPair { l: 4, r: 5 }, OutPair::mono(4), OutPair::mono(5), OutPair { l: 0, r: 1 });
        assert_eq!(toggle_out(&[p56, p12], m5), vec![m5, p12], "la 5 en mono prend la place de 5-6");
        assert_eq!(toggle_out(&[m5, p12], m6), vec![m5, p12, m6], "5 et 6 en mono, ensemble");
        assert_eq!(toggle_out(&[m5, p12, m6], p56), vec![p56, p12], "retour en stéréo");
        assert_eq!(toggle_out(&[p56, p12], p56), vec![p12], "deuxième clic : débranchée");
        assert_eq!(toggle_out(&[OutPair::micro(0)], m5), vec![OutPair::micro(0), m5]);

        // Le niveau envoyé suit.
        let mut r = RackConfig::new(1, "R".into(), 0, (0, 0), vec![p56, p12]);
        r.set_out_db(p56, -10.0);
        r.set_out_db(p12, -3.0);
        r.set_outs(vec![m5, p12]);
        assert_eq!((r.out_db(&m5), r.out_db(&p12), r.out_levels.len()), (-10.0, -3.0, 2));
        r.set_outs(vec![p12]);
        assert_eq!(r.out_levels, vec![(p12, -3.0)]);
    }

    #[test]
    fn the_face_of_a_rack_is_everything_but_its_plugins() {
        use super::*;
        let e: ClassEntry = ClassEntry { path: "gain.vst3".into(), cid: "1".into(), name: "Gain".into(), vendor: String::new(), category: String::new(), sub_categories: String::new(), version: String::new() };
        let mut r = RackConfig::new(7, "Voix".into(), 3, (2, 3), vec![OutPair { l: 0, r: 1 }]);
        r.set_out_db(OutPair { l: 0, r: 1 }, -6.0);
        (r.in_gain_db, r.out_gain_db, r.on, r.mute, r.solo, r.units, r.invert) = (1.5, -2.5, false, true, true, 24, true);
        r.slots.push(SlotConfig { uid: 1, entry: e, bypass: true, comp: "x".repeat(1000), ctrl: String::new(), mix: 0.5 });
        let mut all = r.clone();
        all.slots.clear();
        assert_eq!(serde_json::to_string(&r.face()).unwrap(), serde_json::to_string(&all).unwrap());
    }

    #[test]
    fn output_strips_are_physical_outputs() {
        use super::*;
        let (p56, m5, m7) = (OutPair { l: 4, r: 5 }, OutPair::mono(4), OutPair::mono(6));
        let rack = |id: u64, outs: Vec<OutPair>| RackConfig::new(id, "R".into(), 0, (0, 0), outs);
        let mut s = Session { racks: vec![rack(1, vec![p56, OutPair::micro(0)]), rack(2, vec![m7, m5])], ..Default::default() };
        assert_eq!(s.strips(), vec![p56, m7, OutPair::micro(0)], "la 5 en mono est dans la tranche 5-6");
        s.outputs = vec![OutputLevel { l: 4, r: 5, db: -12.0, mute: true }];
        let before = s.strips();
        s.racks[0].set_outs(vec![]);
        s.carry_outputs(&before);
        assert_eq!(s.strips(), vec![m5, m7]);
        assert_eq!(m5.level(&s.outputs).map(|x| (x.db, x.mute)), Some((-12.0, true)), "même volume, toujours coupée");
        assert!(m7.level(&s.outputs).is_none());
    }

    #[test]
    fn out_levels_follow_their_output() {
        use super::*;
        let mut r = RackConfig::new(1, "R".into(), 0, (0, 0), vec![OutPair { l: 0, r: 1 }, OutPair { l: 2, r: 3 }]);
        assert_eq!(r.out_db(&OutPair { l: 2, r: 3 }), 0.0);
        r.set_out_db(OutPair { l: 2, r: 3 }, -6.0);
        assert_eq!(r.out_db(&OutPair { l: 2, r: 3 }), -6.0);
        assert_eq!(r.out_db(&OutPair { l: 0, r: 1 }), 0.0);
        r.set_out_db(OutPair { l: 2, r: 3 }, 0.0);
        assert!(r.out_levels.is_empty(), "0 dB n'est pas stocké");
        // Une session sans dosage ni niveaux se relit avec les valeurs par défaut.
        let old: SlotConfig = serde_json::from_str(r#"{"uid":1,"entry":{"name":"x","vendor":"","category":"","sub_categories":"","version":"","cid":"","path":""},"bypass":false}"#).expect("ancienne session");
        assert_eq!(old.mix, 1.0);
    }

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

    #[test]
    fn old_midi_choice_becomes_a_device() {
        use super::{MidiDevice, Session};
        let mut s = Session { midi_input: Some("Pédalier USB".into()), midi_program_change: false, ..Default::default() };
        s.migrate_midi();
        assert_eq!(s.midi_devices, vec![MidiDevice { name: "Pédalier USB".into(), on: true, channel: None, program_change: false }]);
        // Une seule fois : l'appareil éteint ensuite reste éteint.
        s.midi_devices[0].on = false;
        s.migrate_midi();
        assert_eq!(s.midi_devices.len(), 1);
        assert!(!s.midi_devices[0].on);
        let mut none = Session::default();
        none.migrate_midi();
        assert!(none.midi_devices.is_empty());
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

/// Écriture à l'épreuve des coupures de courant : fichier temporaire, écrit jusque sur le disque
/// (et pas seulement dans la mémoire de Windows), puis renommage. L'ancien fichier devient la
/// copie de secours, sauf s'il est abîmé. Rien n'est écrit si rien n'a changé.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    use std::io::Write as _;
    let data = serde_json::to_vec_pretty(value)?;
    let old = std::fs::read(path).unwrap_or_default();
    if old == data {
        return Ok(());
    }
    let tmp = path.with_extension("json.tmp");
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(&data)?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    // Un fichier coupé en route finit par des zéros ou au milieu d'une phrase.
    let whole = matches!((old.first(), old.last()), (Some(b'{'), Some(b'}')) | (Some(b'['), Some(b']')));
    if whole {
        let _ = std::fs::write(path.with_extension("json.bak"), &old);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// La session enregistrée. Illisible (et sa copie de secours aussi) : gardée à part, car la
/// prochaine sauvegarde l'écraserait.
pub fn load_session() -> Option<Session> {
    let p = session_path();
    let s = read_json(&p);
    if s.is_none() && p.exists() {
        let _ = std::fs::copy(&p, p.with_file_name("session.illisible.json"));
    }
    s
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let try_read = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<T>(&b).ok());
    try_read(path).or_else(|| try_read(&path.with_extension("json.bak")))
}

#[cfg(test)]
mod file_tests {
    use super::*;

    /// Session et secours illisibles : on repart à neuf, mais les fichiers sont gardés à part.
    #[test]
    fn an_unreadable_session_is_kept_aside() {
        let p = session_path();
        assert!(load_session().is_none(), "premier lancement");
        assert!(!p.with_file_name("session.illisible.json").exists());
        std::fs::write(&p, b"{ \"racks\": [").unwrap();
        assert!(load_session().is_none());
        assert_eq!(std::fs::read(p.with_file_name("session.illisible.json")).unwrap(), b"{ \"racks\": [");
        write_json(&p, &Session::default()).unwrap();
        assert!(load_session().is_some());
    }

    /// Après une coupure de courant, un fichier peut revenir rempli de zéros : la copie de
    /// secours, elle, est bonne, et ne doit pas être écrasée par le fichier abîmé.
    #[test]
    fn a_damaged_file_never_replaces_the_good_backup() {
        let dir = std::env::temp_dir().join(format!("grl-secours-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("session.json");
        let bak = p.with_extension("json.bak");
        write_json(&p, &vec![1]).unwrap();
        write_json(&p, &vec![2]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&bak), Some(vec![1]));
        for damaged in [&[0u8; 40][..], b"", b"[2, "] {
            std::fs::write(&p, damaged).unwrap();
            assert_eq!(read_json::<Vec<i32>>(&p), Some(vec![1]), "la copie de secours prend le relais");
            write_json(&p, &vec![3]).unwrap();
            assert_eq!(std::fs::read(&bak).unwrap(), serde_json::to_vec_pretty(&vec![1]).unwrap(), "secours intact");
            assert_eq!(read_json::<Vec<i32>>(&p), Some(vec![3]));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
