//! Commandes de jeu : navigation entre scènes (GO) et commandes MIDI apprises
//! (pédalier, contrôleur). Logique pure, sans interface ni audio.

use serde::{Deserialize, Serialize};

/// Ce qui déclenche une commande : une note ou un contrôleur (CC) sur un canal,
/// ou une touche du clavier de l'ordi (lettre A à Z, Rack Live au premier plan).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Trigger {
    Note { ch: u8, note: u8 },
    Cc { ch: u8, cc: u8 },
    Key(char),
}

/// Ce que fait la commande.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    /// Scène suivante (GO).
    Next,
    Previous,
    /// Scène à cette position (0 = scène 1), comme les touches 1 à 9.
    Scene(usize),
    /// Couper ou rétablir la sortie.
    Mute,
    /// Contourner ou réactiver un plugin (identifiant stable du module).
    Bypass(u64),
    /// Allumer ou éteindre (contourner) un rack entier (identifiant du rack).
    RackOn(u64),
    /// Couper ou rétablir un rack.
    RackMute(u64),
    /// Mettre un rack en solo ou l'en sortir.
    RackSolo(u64),
}

/// Appareil d'où vient le déclencheur : `ANY_DEVICE` (n'importe lequel : touches du clavier,
/// assignations d'avant la 0.9) ou l'empreinte du nom de l'appareil MIDI (`device_id`).
pub const ANY_DEVICE: u64 = 0;

/// Empreinte stable du nom d'un appareil MIDI (FNV-1a), jamais `ANY_DEVICE`.
pub fn device_id(name: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    if h == ANY_DEVICE { 1 } else { h }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub trigger: Trigger,
    pub target: Target,
    #[serde(default)]
    pub dev: u64,
}

/// Message MIDI reçu, réduit à ce qui nous intéresse.
#[derive(Debug, PartialEq, Eq)]
pub enum Incoming {
    Program(u8),
    /// Pression : note jouée, ou CC à 64 et plus (pédale enfoncée).
    Press(Trigger),
    Other,
}

pub fn decode(msg: &[u8]) -> Incoming {
    let Some(&status) = msg.first() else { return Incoming::Other };
    let ch = status & 0x0F;
    match (status & 0xF0, msg.get(1).copied(), msg.get(2).copied()) {
        (0xC0, Some(p), _) => Incoming::Program(p & 0x7F),
        (0x90, Some(note), Some(v)) if v > 0 => Incoming::Press(Trigger::Note { ch, note: note & 0x7F }),
        (0xB0, Some(cc), Some(v)) if v >= 64 => Incoming::Press(Trigger::Cc { ch, cc: cc & 0x7F }),
        _ => Incoming::Other,
    }
}

/// Deux déclencheurs se confondent-ils ? Même message, et même appareil (ou l'un des deux vaut pour tous).
fn same_source(a: &Binding, trigger: Trigger, dev: u64) -> bool {
    a.trigger == trigger && (a.dev == dev || a.dev == ANY_DEVICE || dev == ANY_DEVICE)
}

/// Apprend une commande : un déclencheur ne pilote qu'une seule chose,
/// et une chose n'a qu'un seul déclencheur (le nouveau remplace l'ancien).
pub fn learn(bindings: &mut Vec<Binding>, dev: u64, trigger: Trigger, target: Target) {
    let dev = if matches!(trigger, Trigger::Key(_)) { ANY_DEVICE } else { dev };
    bindings.retain(|b| !same_source(b, trigger, dev) && b.target != target);
    bindings.push(Binding { trigger, target, dev });
}

/// Ce que pilote ce déclencheur venu de cet appareil.
pub fn find(bindings: &[Binding], dev: u64, trigger: Trigger) -> Option<Target> {
    bindings.iter().find(|b| b.trigger == trigger && (b.dev == dev || b.dev == ANY_DEVICE)).map(|b| b.target)
}

pub fn trigger_of(bindings: &[Binding], target: Target) -> Option<Trigger> {
    bindings.iter().find(|b| b.target == target).map(|b| b.trigger)
}

/// Scène que rappellera GO : la suivante, ou la première si aucune n'est active.
/// `None` en fin de liste : GO ne reboucle jamais tout seul au début.
pub fn next_scene(active: Option<usize>, count: usize) -> Option<usize> {
    match active {
        _ if count == 0 => None,
        None => Some(0),
        Some(a) if a + 1 < count => Some(a + 1),
        Some(_) => None,
    }
}

pub fn previous_scene(active: Option<usize>, count: usize) -> Option<usize> {
    match active {
        Some(a) if a > 0 && a - 1 < count => Some(a - 1),
        _ => None,
    }
}

/// Où se retrouve l'élément `i` d'une liste quand celui de la place `from` va à la place `to`.
pub fn moved(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}

const NOTES: [&str; 12] = ["do", "do#", "ré", "ré#", "mi", "fa", "fa#", "sol", "sol#", "la", "la#", "si"];

impl Trigger {
    pub fn label(&self) -> String {
        match *self {
            // Numéro et nom de note, sans octave (do3 ou do4 selon les marques).
            Trigger::Note { ch, note } => format!("note {note} ({}) · canal {}", NOTES[(note % 12) as usize], ch + 1),
            Trigger::Cc { ch, cc } => format!("CC {cc} · canal {}", ch + 1),
            Trigger::Key(c) => format!("touche {c}"),
        }
    }

    /// Étiquette courte, en capitales, pour les pastilles ambre : « NOTE 36 · CAN. 10 ».
    pub fn tag(&self) -> String {
        match *self {
            Trigger::Note { ch, note } => format!("NOTE {note} · CAN. {}", ch + 1),
            Trigger::Cc { ch, cc } => format!("CC {cc} · CAN. {}", ch + 1),
            Trigger::Key(c) => format!("TOUCHE {c}"),
        }
    }
}

/// Touches du clavier qui peuvent piloter une commande : les lettres (les chiffres,
/// Espace et les flèches gardent leur rôle fixe : scènes, GO, précédente).
pub const KEYS: [char; 26] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_presses_and_ignores_releases() {
        assert_eq!(decode(&[0xC3, 5]), Incoming::Program(5));
        assert_eq!(decode(&[0x91, 60, 100]), Incoming::Press(Trigger::Note { ch: 1, note: 60 }));
        assert_eq!(decode(&[0x91, 60, 0]), Incoming::Other, "note jouée à vélocité 0 = relâchée");
        assert_eq!(decode(&[0x81, 60, 64]), Incoming::Other);
        assert_eq!(decode(&[0xB0, 64, 127]), Incoming::Press(Trigger::Cc { ch: 0, cc: 64 }));
        assert_eq!(decode(&[0xB0, 64, 0]), Incoming::Other, "pédale relâchée");
        assert_eq!(decode(&[0xF8]), Incoming::Other);
        assert_eq!(decode(&[]), Incoming::Other);
    }

    #[test]
    fn one_trigger_per_target_and_per_command() {
        let pedal_a = Trigger::Cc { ch: 0, cc: 80 };
        let pedal_b = Trigger::Cc { ch: 0, cc: 81 };
        let mut b = Vec::new();
        learn(&mut b, 7, pedal_a, Target::Next);
        learn(&mut b, 7, pedal_b, Target::Previous);
        assert_eq!(find(&b, 7, pedal_a), Some(Target::Next));
        // La pédale A passe à la coupure : elle ne fait plus GO.
        learn(&mut b, 7, pedal_a, Target::Mute);
        assert_eq!(find(&b, 7, pedal_a), Some(Target::Mute));
        assert_eq!(trigger_of(&b, Target::Next), None);
        // GO réappris sur B : B ne fait plus « précédente ».
        learn(&mut b, 7, pedal_b, Target::Next);
        assert_eq!(trigger_of(&b, Target::Previous), None);
        assert_eq!(b.len(), 2);
    }

    #[test]
    fn each_device_keeps_its_own_triggers() {
        let (pedal, keys) = (device_id("Pédalier USB"), device_id("Clavier maître"));
        assert_ne!(pedal, keys);
        assert_ne!(device_id(""), ANY_DEVICE);
        let n36 = Trigger::Note { ch: 9, note: 36 };
        let mut b = Vec::new();
        learn(&mut b, pedal, n36, Target::Next);
        learn(&mut b, keys, n36, Target::Mute);
        // Le même message venu de deux appareils pilote deux choses différentes.
        assert_eq!(find(&b, pedal, n36), Some(Target::Next));
        assert_eq!(find(&b, keys, n36), Some(Target::Mute));
        assert_eq!(find(&b, device_id("autre"), n36), None);
        // Une assignation d'avant (tous les appareils) marche partout, et l'apprendre sur un appareil la remplace.
        let mut old = vec![Binding { trigger: n36, target: Target::Previous, dev: ANY_DEVICE }];
        assert_eq!(find(&old, pedal, n36), Some(Target::Previous));
        learn(&mut old, pedal, n36, Target::Next);
        assert_eq!(old.len(), 1);
        // Les touches valent pour tous les appareils.
        learn(&mut b, pedal, Trigger::Key('G'), Target::RackMute(3));
        assert_eq!(find(&b, ANY_DEVICE, Trigger::Key('G')), Some(Target::RackMute(3)));
        let json = serde_json::to_string(&b).unwrap();
        let back: Vec<Binding> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, b);
        // Fichier d'avant : pas de champ « dev ».
        let old: Vec<Binding> = serde_json::from_str(r#"[{"trigger":{"Cc":{"ch":0,"cc":80}},"target":"Next"}]"#).unwrap();
        assert_eq!(old[0].dev, ANY_DEVICE);
    }

    #[test]
    fn go_walks_the_list_without_looping() {
        assert_eq!(next_scene(None, 0), None);
        assert_eq!(next_scene(None, 3), Some(0));
        assert_eq!(next_scene(Some(0), 3), Some(1));
        assert_eq!(next_scene(Some(2), 3), None);
        assert_eq!(next_scene(Some(7), 3), None);
        assert_eq!(previous_scene(Some(2), 3), Some(1));
        assert_eq!(previous_scene(Some(0), 3), None);
        assert_eq!(previous_scene(None, 3), None);
    }

    #[test]
    fn labels() {
        assert_eq!(Trigger::Note { ch: 0, note: 60 }.label(), "note 60 (do) · canal 1");
        assert_eq!(Trigger::Cc { ch: 9, cc: 64 }.label(), "CC 64 · canal 10");
        assert_eq!(Trigger::Note { ch: 9, note: 36 }.tag(), "NOTE 36 · CAN. 10");
        assert_eq!(Trigger::Key('G').tag(), "TOUCHE G");
    }
}
