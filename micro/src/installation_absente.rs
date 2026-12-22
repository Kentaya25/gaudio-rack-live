//! Ailleurs que sous Windows : aucune entrée à équiper, donc rien à installer.

pub use crate::commun::*;

pub fn entrees() -> Vec<Entree> {
    Vec::new()
}

pub fn micros() -> Vec<Micro> {
    Vec::new()
}

pub fn demander(_: &Demande) -> Result<(), String> {
    Err("la sortie Windows n'existe que sous Windows".into())
}

pub fn executer(_: &[String]) -> i32 {
    1
}
