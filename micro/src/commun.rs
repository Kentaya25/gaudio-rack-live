//! Ce que Rack Live et l'installation se disent, sur tous les systèmes.

/// Micros Windows au plus.
pub const MAX: usize = 4;
/// Argument de ligne de commande de Rack Live qui mène à [`executer`].
pub const ARGUMENT: &str = "--micro";
pub const DLL: &str = "gaudio_micro.dll";

/// Entrée audio Windows active.
#[derive(Clone, Debug, PartialEq)]
pub struct Entree {
    /// « {xxxxxxxx-…} »
    pub id: String,
    pub nom: String,
    pub carte: String,
}

/// Micro Windows installé.
#[derive(Clone, Debug, PartialEq)]
pub struct Micro {
    /// Place (0 à MAX-1) : c'est elle que les racks visent, elle ne change pas.
    pub place: usize,
    pub id: String,
    /// Nom affiché dans les applis.
    pub nom: String,
    pub carte: String,
    pub etat: EtatMicro,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtatMicro {
    Pret,
    /// L'entrée n'existe plus ou est débranchée.
    Debranche,
    /// Une mise à jour (Windows, pilote) a effacé le module : à réparer.
    Efface,
    /// Module d'une version précédente de Rack Live : à mettre à jour.
    Ancien,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Demande {
    /// Installer, réparer ou mettre à jour. `nom` : nouveau nom affiché (`None` : garder celui de l'entrée).
    Installer { id: String, nom: Option<String> },
    Retirer { id: String },
    ToutRetirer,
}

/// Garde un nom sûr à passer en ligne de commande et à écrire dans le registre.
pub fn nom_propre(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).take(48).collect();
    t.trim().to_string()
}
