//! Commandes de jeu : navigation entre scènes (GO) et commandes MIDI apprises
//! (pédalier, contrôleur). Logique pure, sans interface ni audio.

use serde::{Deserialize, Serialize};

/// Ce qui déclenche une commande : une note ou un contrôleur (CC) sur un canal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Trigger {
    Note { ch: u8, note: u8 },
    Cc { ch: u8, cc: u8 },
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub trigger: Trigger,
    pub target: Target,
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

/// Apprend une commande : un déclencheur ne pilote qu'une seule chose,
/// et une chose n'a qu'un seul déclencheur (le nouveau remplace l'ancien).
pub fn learn(bindings: &mut Vec<Binding>, trigger: Trigger, target: Target) {
    bindings.retain(|b| b.trigger != trigger && b.target != target);
    bindings.push(Binding { trigger, target });
}

pub fn find(bindings: &[Binding], trigger: Trigger) -> Option<Target> {
    bindings.iter().find(|b| b.trigger == trigger).map(|b| b.target)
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

const NOTES: [&str; 12] = ["do", "do#", "ré", "ré#", "mi", "fa", "fa#", "sol", "sol#", "la", "la#", "si"];

impl Trigger {
    pub fn label(&self) -> String {
        match *self {
            // Numéro et nom de note, sans octave (do3 ou do4 selon les marques).
            Trigger::Note { ch, note } => format!("note {note} ({}) · canal {}", NOTES[(note % 12) as usize], ch + 1),
            Trigger::Cc { ch, cc } => format!("CC {cc} · canal {}", ch + 1),
        }
    }
}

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
        learn(&mut b, pedal_a, Target::Next);
        learn(&mut b, pedal_b, Target::Previous);
        assert_eq!(find(&b, pedal_a), Some(Target::Next));
        // La pédale A passe à la coupure : elle ne fait plus GO.
        learn(&mut b, pedal_a, Target::Mute);
        assert_eq!(find(&b, pedal_a), Some(Target::Mute));
        assert_eq!(trigger_of(&b, Target::Next), None);
        // GO réappris sur B : B ne fait plus « précédente ».
        learn(&mut b, pedal_b, Target::Next);
        assert_eq!(trigger_of(&b, Target::Previous), None);
        assert_eq!(b.len(), 2);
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
    }
}
