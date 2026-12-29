//! Fichiers « projet » (`.racklive`) : tout le travail (racks, plugins et leurs réglages, volumes,
//! routing, MIDI, scènes) dans un seul fichier, comme le « show » d'une console.
//!
//! Première ligne : une fiche (nom, nombre de racks et de scènes…), lue seule pour la liste.
//! Ensuite : la session en JSON, sans ce qui est propre à l'ordinateur (carte son, dossiers VST3,
//! affichage) et sans le chemin des plugins : ils sont retrouvés par leur identifiant.
//!
//! Un fichier reçu n'est pas de confiance : on n'y lit aucun chemin de plugin, et ses valeurs sont
//! ramenées dans des limites sûres. La vie du projet ouvert est dans `rack/projets.rs`.

use std::collections::HashSet;
use std::io::{BufRead as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::engine::{bus_slot, MAX_CHAIN, MAX_IN_CH, MAX_OUTS, MAX_RACKS};
use crate::session::{config_dir, OutPair, Session, NO_INPUT};
use crate::vst::module::ClassEntry;
use crate::vst::{com_swapped, hex_to_tuid};

pub const EXTENSION: &str = "racklive";
/// Nom du projet créé au premier lancement, avec le travail déjà là.
pub const PREMIER: &str = "Mon projet";
const FORMAT: u32 = 1;
/// Au-delà, ce n'est pas un projet : on ne le charge pas en mémoire.
const TROP_GROS: u64 = 512 << 20;
/// Ce qui reste à l'ordinateur (et les champs d'avant la 0.7, vides aujourd'hui).
const DE_L_ORDINATEUR: [&str; 15] = [
    "audio",
    "extra_vst3_paths",
    "console_top",
    "console_show",
    "rack_show",
    "scenes_show",
    "routing_cables",
    "text_size",
    "midi_input",
    "midi_program_change",
    "slots",
    "in_gain_db",
    "out_gain_db",
    "poste",
    "projet",
];

/// Première ligne d'un projet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fiche {
    pub format: u32,
    pub nom: String,
    /// Version de Rack Live qui l'a écrit.
    pub version: String,
    /// Ordinateur qui l'a écrit : un nombre au hasard, qui ne dit rien de lui.
    pub poste: u64,
    pub racks: usize,
    /// Racks qui ont une entrée.
    pub entrees: usize,
    pub plugins: usize,
    pub scenes: usize,
    pub midi: usize,
}

/// Le projet ouvert, noté dans `session.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pointeur {
    pub fichier: PathBuf,
    pub nom: String,
    /// Empreinte du contenu dont on sait qu'il est bien dans le fichier.
    pub confirmee: Option<u64>,
    /// Dernières empreintes que nous avons écrites ou voulu écrire ; la dernière est celle de la session.
    pub emises: Vec<u64>,
    /// Date du fichier à la dernière écriture confirmée (secondes depuis 1970).
    pub ecrit_le: u64,
    /// Ouverture du projet (secondes depuis 1970), pour « Revenir à l'ouverture ».
    pub ouvert_le: u64,
}

/// Un projet lu en entier.
#[derive(Clone, Debug)]
pub struct Lu {
    pub fichier: PathBuf,
    pub fiche: Fiche,
    pub session: Session,
    pub empreinte: u64,
    pub date: SystemTime,
}

/// Une ligne de « Mes projets ».
#[derive(Clone, Debug, PartialEq)]
pub struct Ligne {
    pub fichier: PathBuf,
    pub nom: String,
    /// `None` : fichier illisible.
    pub fiche: Option<Fiche>,
    pub date: SystemTime,
}

impl Fiche {
    pub fn de(s: &Session, nom: &str) -> Fiche {
        Fiche {
            format: FORMAT,
            nom: nom.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            poste: s.poste,
            racks: s.racks.len(),
            entrees: s.racks.iter().filter(|r| r.has_input()).count(),
            plugins: s.racks.iter().map(|r| r.slots.len()).sum(),
            scenes: s.snapshots.len(),
            midi: s.midi_bindings.len(),
        }
    }
}

/// Empreinte d'un contenu (FNV-1a) : pour savoir si un fichier a changé, pas pour le protéger.
pub fn empreinte(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Contenu complet du fichier projet pour cette session.
pub fn octets(s: &Session, nom: &str) -> Result<Vec<u8>> {
    let mut s = s.clone();
    let fiche = Fiche::de(&s, nom);
    for x in s.racks.iter_mut().flat_map(|r| &mut r.slots) {
        x.entry.path = PathBuf::new();
    }
    let mut contenu = serde_json::to_value(&s)?;
    if let Some(o) = contenu.as_object_mut() {
        for k in DE_L_ORDINATEUR {
            o.remove(k);
        }
    }
    let mut b = serde_json::to_vec(&fiche)?;
    b.push(b'\n');
    serde_json::to_writer(&mut b, &contenu)?;
    b.push(b'\n');
    Ok(b)
}

pub fn lire_octets(b: &[u8]) -> Result<(Fiche, Session)> {
    let fin = b.iter().position(|c| *c == b'\n').unwrap_or(b.len());
    let fiche: Fiche = serde_json::from_slice(&b[..fin]).ok().filter(|f: &Fiche| f.format > 0).ok_or_else(|| anyhow!("ce n'est pas un projet Rack Live"))?;
    if fiche.format > FORMAT {
        bail!("ce projet vient d'une version plus récente de Rack Live : mets celle-ci à jour");
    }
    let mut s: Session = serde_json::from_slice(&b[fin..]).map_err(|_| anyhow!("le fichier est abîmé"))?;
    assainir(&mut s);
    Ok((fiche, s))
}

/// Ramène dans des limites sûres ce qui vient d'un fichier reçu, et oublie ses chemins.
fn assainir(s: &mut Session) {
    let db = |v: &mut f32| *v = v.clamp(-60.0, 24.0);
    let court = |n: &mut String, max: usize| {
        if n.chars().count() > max {
            *n = n.chars().take(max).collect();
        }
    };
    let permise = |o: &OutPair| bus_slot(o.l).is_some() && bus_slot(o.r).is_some();
    let (mut ids, mut uids) = (HashSet::new(), HashSet::new());
    if s.racks.is_empty() {
        s.racks.push(s.empty_rack());
    }
    s.racks.truncate(MAX_RACKS);
    for r in s.racks.iter_mut() {
        ids.insert(0);
        r.id = unique(&mut ids, r.id);
        court(&mut r.name, 200);
        r.color %= crate::rack::RACK_COLORS;
        if r.in_l >= MAX_IN_CH || r.in_r >= MAX_IN_CH {
            (r.in_l, r.in_r) = (NO_INPUT, NO_INPUT);
        }
        let mut outs: Vec<OutPair> = Vec::new();
        for o in r.outs.iter().filter(|o| permise(o)) {
            if !outs.contains(o) && outs.len() < MAX_OUTS {
                outs.push(*o);
            }
        }
        r.out_levels.retain(|(o, _)| outs.contains(o));
        r.outs = outs;
        r.out_levels.iter_mut().for_each(|(_, v)| db(v));
        db(&mut r.in_gain_db);
        db(&mut r.out_gain_db);
        r.units = if r.units == 24 { 24 } else { 12 };
        r.slots.truncate(MAX_CHAIN);
        for x in r.slots.iter_mut() {
            uids.insert(0);
            x.uid = unique(&mut uids, x.uid);
            x.entry.path = PathBuf::new();
            x.mix = x.mix.clamp(0.0, 1.0);
            court(&mut x.entry.name, 200);
        }
    }
    for x in s.snapshots.iter_mut() {
        court(&mut x.name, 200);
        court(&mut x.note, 5000);
        x.entries.iter_mut().for_each(|e| e.mix = e.mix.clamp(0.0, 1.0));
    }
    s.outputs.retain(|o| permise(&OutPair { l: o.l, r: o.r }));
    s.outputs.iter_mut().for_each(|o| db(&mut o.db));
    db(&mut s.master_db);
    s.midi_devices.iter_mut().for_each(|d| d.channel = d.channel.filter(|c| *c < 16));
    s.active_snapshot = s.active_snapshot.filter(|k| *k < s.snapshots.len());
    s.resume_snapshot = s.resume_snapshot.filter(|k| *k <= s.snapshots.len() && s.active_snapshot.is_none());
    s.current_rack = s.current_rack.min(s.racks.len() - 1);
    s.base_racks = s.base_racks.clamp(1, MAX_RACKS);
    let dernier = uids.iter().max().copied().unwrap_or(0);
    s.next_uid = s.next_uid.clamp(1, u64::MAX / 2).max(dernier + 1);
}

/// Cet identifiant, ou le premier libre s'il est déjà pris.
fn unique(pris: &mut HashSet<u64>, id: u64) -> u64 {
    let mut n = id.min(u64::MAX / 4);
    while !pris.insert(n) {
        n = pris.iter().max().copied().unwrap_or(0) + 1;
    }
    n
}

pub fn lire(fichier: &Path) -> Result<Lu> {
    let f = std::fs::File::open(fichier)?;
    let info = f.metadata()?;
    if info.len() > TROP_GROS {
        bail!("ce n'est pas un projet Rack Live");
    }
    let mut b = Vec::with_capacity(info.len() as usize);
    f.take(TROP_GROS).read_to_end(&mut b)?;
    let (mut fiche, session) = lire_octets(&b)?;
    fiche.nom = nom_montre(fichier, &fiche);
    Ok(Lu { fichier: fichier.to_path_buf(), fiche, session, empreinte: empreinte(&b), date: info.modified().unwrap_or(UNIX_EPOCH) })
}

/// Nom à montrer : celui de la fiche, sauf si le fichier a été renommé à la main.
fn nom_montre(fichier: &Path, fiche: &Fiche) -> String {
    let tige = fichier.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if nom_de_fichier(&fiche.nom) == tige { fiche.nom.clone() } else { tige }
}

/// Nom de fichier possible partout (Windows, Mac, clé USB) : « Concert du 21/12 » → « Concert du 21-12 ».
pub fn nom_de_fichier(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut n = propre.trim();
    // Marge pour « (autre version) » et le chemin : Windows compte la longueur totale.
    while n.len() > 120 {
        n = &n[..n.char_indices().next_back().map_or(0, |(i, _)| i)];
    }
    let n = n.trim_end_matches([' ', '.']);
    if n.is_empty() {
        return "Projet".into();
    }
    // Noms réservés par Windows, quelle que soit la suite après le premier point.
    let debut = n.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let port = debut.len() == 4 && (debut.starts_with("COM") || debut.starts_with("LPT")) && debut.ends_with(|c: char| c.is_ascii_digit());
    if port || ["CON", "PRN", "AUX", "NUL"].contains(&debut.as_str()) {
        return format!("_{n}");
    }
    n.to_string()
}

/// Premier nom libre dans ce dossier : « Répétition », sinon « Répétition 2 »…
pub fn libre(dossier: &Path, nom: &str) -> (String, PathBuf) {
    let mut k = 1;
    loop {
        let n = if k == 1 { nom.trim().to_string() } else { format!("{} {k}", nom.trim()) };
        let f = dossier.join(format!("{}.{EXTENSION}", nom_de_fichier(&n)));
        if !f.exists() {
            return (n, f);
        }
        k += 1;
    }
}

/// Copie gardée à côté : « Concert (autre version) », « Concert (récupéré) ».
pub fn a_cote(dossier: &Path, nom: &str, pourquoi: &str) -> PathBuf {
    libre(dossier, &format!("{nom} ({pourquoi})")).1
}

/// Le fichier choisi dans une fenêtre d'enregistrement, avec son extension (« Concert 21.12 » compris).
pub fn avec_extension(f: PathBuf) -> PathBuf {
    if est_un_projet(&f) {
        return f;
    }
    let mut n = f.into_os_string();
    n.push(".");
    n.push(EXTENSION);
    PathBuf::from(n)
}

fn est_un_projet(f: &Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// Dossier des projets : Documents › Gaudio Rack Live.
pub fn dossier() -> PathBuf {
    // Essais et profil d'essai : jamais dans les vrais Documents.
    if cfg!(test) || std::env::var_os("GAUDIO_RACK_LIVE_PROFIL").is_some_and(|d| !d.is_empty()) {
        return config_dir().join("Projets");
    }
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(config_dir).join("Gaudio Rack Live")
}

fn lire_fiche(fichier: &Path) -> Option<Fiche> {
    let mut ligne = Vec::new();
    std::io::BufReader::new(std::fs::File::open(fichier).ok()?).take(64 << 10).read_until(b'\n', &mut ligne).ok()?;
    serde_json::from_slice(&ligne).ok().filter(|f: &Fiche| f.format > 0)
}

/// Les projets de ce dossier, le plus récent d'abord.
pub fn lister(dossier: &Path) -> Vec<Ligne> {
    let mut v: Vec<Ligne> = std::fs::read_dir(dossier)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| est_un_projet(&e.path()) && !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let info = e.metadata().ok().filter(|i| i.is_file())?;
            let fichier = e.path();
            let fiche = lire_fiche(&fichier);
            let nom = nom_montre(&fichier, fiche.as_ref().unwrap_or(&Fiche::default()));
            Some(Ligne { nom, fiche, date: info.modified().unwrap_or(UNIX_EPOCH), fichier })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.nom.cmp(&b.nom)));
    v
}

/// Le projet `p` sur cet ordinateur : la carte son, les dossiers VST3 et l'affichage restent ceux d'ici.
pub fn sur_cet_ordinateur(p: Session, ici: &Session) -> Session {
    Session {
        audio: ici.audio.clone(),
        extra_vst3_paths: ici.extra_vst3_paths.clone(),
        console_top: ici.console_top,
        console_show: ici.console_show,
        rack_show: ici.rack_show,
        scenes_show: ici.scenes_show,
        routing_cables: ici.routing_cables,
        text_size: ici.text_size,
        poste: ici.poste,
        // Réglages d'avant la 0.9, repris une fois pour toutes dans les appareils du projet.
        midi_input: None,
        slots: Vec::new(),
        projet: None,
        ..p
    }
}

/// Retrouve par leur identifiant les plugins dont on ne connaît pas le fichier.
/// Rend le nom de ceux qui manquent ici.
pub fn retrouver_plugins(s: &mut Session, connus: &[ClassEntry]) -> Vec<String> {
    let mut absents = Vec::new();
    for x in s.racks.iter_mut().flat_map(|r| &mut r.slots).filter(|x| x.entry.path.as_os_str().is_empty()) {
        match trouver(&x.entry, connus) {
            Some(e) => x.entry = e.clone(),
            None if !absents.contains(&x.entry.name) => absents.push(x.entry.name.clone()),
            None => {}
        }
    }
    absents
}

/// Le même plugin, d'après son identifiant (écrit dans un sens ou dans l'autre selon le système) ?
pub fn meme_plugin(voulu: &ClassEntry, connu: &ClassEntry) -> bool {
    let (Some(a), Some(b)) = (hex_to_tuid(&voulu.cid), hex_to_tuid(&connu.cid)) else { return false };
    !connu.path.as_os_str().is_empty() && (b == a || b == com_swapped(&a))
}

/// Ce plugin parmi ceux de cet ordinateur ; s'il y est plusieurs fois, plutôt la même version.
pub fn trouver<'a>(voulu: &ClassEntry, connus: &'a [ClassEntry]) -> Option<&'a ClassEntry> {
    connus
        .iter()
        .filter(|c| meme_plugin(voulu, c))
        .min_by_key(|c| (c.name != voulu.name, c.version != voulu.version))
}

/// Ce qui s'est passé pendant une écriture.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Le fichier avait été changé par quelqu'un d'autre : cette version-là est gardée ici.
    pub autre: Option<PathBuf>,
    pub date: SystemTime,
}

/// Écrit le projet, à l'épreuve des coupures. `connues` : empreintes des contenus que nous avons
/// écrits ; tout autre contenu trouvé à cette place est gardé à côté, sauf si `remplacer`.
pub fn ecrire(fichier: &Path, octets: &[u8], connues: &[u64], remplacer: bool) -> Result<Pose> {
    let parent = fichier.parent().context("chemin sans dossier")?;
    let date = |f: &Path| std::fs::metadata(f).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
    let mut autre = None;
    match std::fs::read(fichier) {
        Ok(b) if b == octets => return Ok(Pose { autre, date: date(fichier) }),
        Ok(b) if !remplacer && !connues.contains(&empreinte(&b)) => {
            let tige = fichier.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let f = a_cote(parent, &tige, "autre version");
            std::fs::rename(fichier, &f)?;
            autre = Some(f);
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let tmp = fichier.with_extension(format!("{EXTENSION}.tmp"));
    let pose = std::fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(octets)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, fichier));
    if let Err(e) = pose {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(Pose { autre, date: date(fichier) })
}

pub fn secondes(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn instant(s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(s)
}

/// Le projet tel qu'il était à son ouverture, gardé sur l'ordinateur.
pub fn ouverture() -> PathBuf {
    config_dir().join(format!("ouverture.{EXTENSION}"))
}

/// Garde l'état d'ouverture du projet de cette session. Sans lui, pas de retour proposé.
pub fn garder_ouverture(s: &mut Session) {
    let Some(p) = &s.projet else { return };
    let garde = octets(s, &p.nom).is_ok_and(|b| std::fs::write(ouverture(), b).is_ok());
    if let Some(p) = &mut s.projet {
        p.ouvert_le = if garde { secondes(SystemTime::now()) } else { 0 };
    }
}

/// Lecture avec une limite de temps : un disque réseau ou une clé en panne peut bloquer longtemps.
fn lire_vite(f: &Path) -> Result<(Vec<u8>, SystemTime)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let f = f.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(std::fs::read(&f).and_then(|b| Ok((b, std::fs::metadata(&f)?.modified()?))));
    });
    Ok(rx.recv_timeout(Duration::from_secs(5)).context("le disque ne répond pas")??)
}

/// Au lancement : la session gardée sur l'ordinateur, ou le fichier du projet s'il a changé ailleurs
/// (clé passée par un autre ordinateur). Rend aussi ce qu'il faut dire à l'utilisateur.
/// `reprise` : relancé après un plantage, l'état d'ouverture reste celui d'avant.
pub fn au_lancement(mut s: Session, connus: &[ClassEntry], reprise: bool) -> (Session, Vec<String>) {
    let mut notes = Vec::new();
    if s.poste == 0 {
        use std::hash::{BuildHasher as _, Hasher as _};
        // Nombre au hasard, tiré une fois ; il tient dans tous les lecteurs de JSON.
        s.poste = (std::collections::hash_map::RandomState::new().build_hasher().finish() >> 12).max(1);
    }
    match s.projet.clone() {
        None => {
            let (nom, fichier) = libre(&dossier(), PREMIER);
            s.projet = Some(Pointeur { fichier, nom, ..Default::default() });
        }
        Some(p) => match lire_vite(&p.fichier) {
            // Absent ou injoignable : la session a tout, le fichier sera refait.
            Err(_) => {
                if let Some(p) = &mut s.projet {
                    p.confirmee = None;
                }
            }
            Ok((b, date)) => {
                let h = empreinte(&b);
                if p.confirmee == Some(h) || p.emises.contains(&h) {
                    if let Some(p) = &mut s.projet {
                        p.confirmee = Some(h);
                    }
                } else {
                    match adopter(&s, &p, &b, h, date, &mut notes) {
                        Ok(neuf) => s = neuf,
                        // La session garde la main : le fichier sera mis à côté, puis refait.
                        Err(e) => {
                            notes.push(format!("Le fichier de « {} » a changé, mais {e:#} : ton dernier travail ici est gardé", p.nom));
                            if let Some(p) = &mut s.projet {
                                p.confirmee = None;
                            }
                        }
                    }
                }
            }
        },
    }
    retrouver_plugins(&mut s, connus);
    if !reprise || !ouverture().exists() {
        garder_ouverture(&mut s);
    }
    (s, notes)
}

/// Le fichier a été changé ailleurs : c'est lui qui compte. Ce qu'il n'a pas du travail d'ici est
/// d'abord gardé dans « Mes projets ».
fn adopter(ici: &Session, p: &Pointeur, b: &[u8], h: u64, date: SystemTime, notes: &mut Vec<String>) -> Result<Session> {
    let (_, lu) = lire_octets(b)?;
    let inedit = p.emises.last() != p.confirmee.as_ref();
    // Marge : une clé USB ne date ses fichiers qu'à 2 secondes près.
    let plus_ancien = secondes(date) + 2 < p.ecrit_le;
    if inedit || plus_ancien {
        let copie = recuperer(&p.nom, &octets(ici, &p.nom)?).context("la copie de ton travail d'ici est impossible")?;
        notes.push(format!("« {} » a changé ailleurs. Ton travail d'ici, plus récent ou pas encore enregistré, est dans tes projets : « {copie} »", p.nom));
    } else {
        notes.push(format!("« {} » a changé ailleurs : c'est cette version qui est ouverte", p.nom));
    }
    let connus: Vec<ClassEntry> = ici.racks.iter().flat_map(|r| &r.slots).map(|x| x.entry.clone()).collect();
    let mut s = sur_cet_ordinateur(lu, ici);
    retrouver_plugins(&mut s, &connus);
    s.projet = Some(Pointeur { fichier: p.fichier.clone(), nom: p.nom.clone(), confirmee: Some(h), emises: vec![h], ecrit_le: secondes(date), ouvert_le: 0 });
    Ok(s)
}

/// Garde une copie de secours dans « Mes projets » : « Concert (récupéré) ». Rend son nom.
pub fn recuperer(nom: &str, octets: &[u8]) -> Result<String> {
    let d = dossier();
    std::fs::create_dir_all(&d)?;
    let f = a_cote(&d, nom, "récupéré");
    ecrire(&f, octets, &[], false)?;
    Ok(f.file_stem().unwrap_or_default().to_string_lossy().into_owned())
}

/// Met le projet à la corbeille (celle de Windows ou du Mac).
pub fn a_la_corbeille(fichier: &Path) -> Result<()> {
    if cfg!(test) {
        // Les essais ont leur propre corbeille.
        let c = config_dir().join("corbeille");
        std::fs::create_dir_all(&c)?;
        std::fs::rename(fichier, c.join(fichier.file_name().context("chemin sans nom")?))?;
        return Ok(());
    }
    corbeille_du_systeme(fichier)?;
    if fichier.exists() {
        bail!("le fichier est toujours là");
    }
    Ok(())
}

#[cfg(windows)]
fn corbeille_du_systeme(fichier: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};
    if !fichier.is_absolute() {
        bail!("chemin incomplet");
    }
    // Liste de chemins terminée par deux zéros.
    let chemins: Vec<u16> = fichier.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY : la structure est faite d'entiers et de pointeurs, tout à zéro est valable.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = chemins.as_ptr();
    // Sans corbeille sur ce disque, Windows prévient avant d'effacer pour de bon.
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    // SAFETY : `chemins` vit jusqu'à la fin de l'appel.
    match unsafe { SHFileOperationW(&mut op) } {
        0 if op.fAnyOperationsAborted == 0 => Ok(()),
        0 => bail!("retrait annulé"),
        e => bail!("Windows refuse (erreur {e})"),
    }
}

#[cfg(target_os = "macos")]
fn corbeille_du_systeme(fichier: &Path) -> Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&fichier.to_string_lossy()));
    NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| anyhow!("macOS refuse : {}", e.localizedDescription()))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn corbeille_du_systeme(_: &Path) -> Result<()> {
    bail!("pas de corbeille sur ce système")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::control::{Binding, Target, Trigger};
    use crate::session::{MidiDevice, RackConfig, SlotConfig, Snapshot};

    pub fn classe(cid: &str, name: &str, path: &str) -> ClassEntry {
        ClassEntry {
            path: PathBuf::from(path),
            cid: cid.into(),
            name: name.into(),
            vendor: "V".into(),
            category: "Audio Module Class".into(),
            sub_categories: "Fx".into(),
            version: "1".into(),
        }
    }

    const CID_A: &str = "00112233445566778899AABBCCDDEEFF";
    /// Le même, avec l'ordre des octets de Windows.
    const CID_A_WINDOWS: &str = "33221100554477668899AABBCCDDEEFF";
    const CID_B: &str = "FF112233445566778899AABBCCDDEE00";

    fn travail() -> Session {
        let slot = |uid, e: ClassEntry| SlotConfig { uid, entry: e, bypass: false, comp: "AAEC".into(), ctrl: String::new(), mix: 0.5 };
        let mut voix = RackConfig::new(1, "Voix".into(), 2, (0, 0), vec![OutPair { l: 0, r: 1 }]);
        voix.slots = vec![slot(3, classe(CID_A, "Pro-Q", r"C:\Users\moi\VST3\Pro-Q.vst3")), slot(4, classe(CID_B, "Pro-G", r"C:\VST3\Pro-G.vst3"))];
        let vide = RackConfig::new(2, "Rack 2".into(), 0, (NO_INPUT, NO_INPUT), vec![]);
        let mut s = Session {
            racks: vec![voix, vide],
            snapshots: vec![Snapshot { name: "Couplet".into(), entries: vec![], note: "piano".into() }],
            master_db: -3.0,
            midi_devices: vec![MidiDevice::new("Pédalier")],
            midi_bindings: vec![Binding { trigger: Trigger::Note { ch: 9, note: 36 }, target: Target::Next, dev: 0 }],
            extra_vst3_paths: vec![PathBuf::from(r"D:\Mes plugins")],
            routing_cables: true,
            poste: 77,
            next_uid: 5,
            ..Default::default()
        };
        s.audio.output = Some("Orion Studio".into());
        s.projet = Some(Pointeur { fichier: PathBuf::from(r"C:\Users\moi\Documents\X.racklive"), ..Default::default() });
        s
    }

    #[test]
    fn a_project_carries_the_work_and_nothing_of_the_computer() {
        let b = octets(&travail(), "Concert du 21/12").unwrap();
        let text = String::from_utf8(b.clone()).unwrap();
        for perso in ["Users", "Orion", "Mes plugins", "VST3", "Documents"] {
            assert!(!text.contains(perso), "« {perso} » n'a rien à faire dans le fichier");
        }
        let (fiche, s) = lire_octets(&b).unwrap();
        assert_eq!((fiche.nom.as_str(), fiche.poste, fiche.format), ("Concert du 21/12", 77, FORMAT));
        assert_eq!((fiche.racks, fiche.entrees, fiche.plugins, fiche.scenes, fiche.midi), (2, 1, 2, 1, 1));
        assert_eq!(fiche.version, env!("CARGO_PKG_VERSION"));
        let r = &s.racks[0];
        assert_eq!((r.name.as_str(), r.slots[0].uid, r.slots[0].comp.as_str(), r.slots[0].mix), ("Voix", 3, "AAEC", 0.5));
        assert!(!s.racks[1].has_input());
        assert_eq!((s.master_db, s.snapshots[0].note.as_str(), s.midi_devices[0].name.as_str()), (-3.0, "piano", "Pédalier"));
        assert_eq!(s.midi_bindings.len(), 1);
        assert_eq!(octets(&s, "Concert du 21/12").unwrap().len(), octets(&Session { poste: 77, ..s.clone() }, "Concert du 21/12").unwrap().len() - 1, "seul le numéro du poste change");
    }

    #[test]
    fn the_sound_card_and_the_display_stay_on_this_computer() {
        let (_, p) = lire_octets(&octets(&travail(), "X").unwrap()).unwrap();
        let mut ici = Session { console_show: [true, false, true, true], rack_show: [true, false, true], scenes_show: [false, true], poste: 9, ..Default::default() };
        ici.audio.output = Some("MacBook Pro".into());
        ici.extra_vst3_paths = vec![PathBuf::from("/Volumes/VST")];
        ici.midi_input = Some("Vieux pédalier".into());
        let s = sur_cet_ordinateur(p, &ici);
        assert_eq!(s.audio.output.as_deref(), Some("MacBook Pro"));
        assert_eq!((s.extra_vst3_paths.len(), s.console_show[1], s.routing_cables, s.poste), (1, false, false, 9));
        assert_eq!((s.rack_show, s.scenes_show), ([true, false, true], [false, true]));
        let ecrit = String::from_utf8(octets(&ici, "X").unwrap()).unwrap();
        assert!(!ecrit.contains("_show"), "l'affichage n'est pas dans le projet");
        assert_eq!((s.racks[0].name.as_str(), s.master_db), ("Voix", -3.0));
        assert!(s.midi_input.is_none(), "un ancien choix ne revient pas dans les appareils du projet");
    }

    #[test]
    fn plugins_are_found_by_their_identity() {
        let (_, mut s) = lire_octets(&octets(&travail(), "X").unwrap()).unwrap();
        assert!(s.racks[0].slots.iter().all(|x| x.entry.path.as_os_str().is_empty()), "aucun chemin ne vient du fichier");
        // Sur le Mac : même identifiant écrit dans l'autre ordre, autre chemin ; Pro-G n'y est pas.
        let absents = retrouver_plugins(&mut s, &[classe(CID_A_WINDOWS, "Pro-Q", "/Library/Audio/Plug-Ins/VST3/Pro-Q.vst3")]);
        assert_eq!(absents, ["Pro-G"]);
        assert_eq!(s.racks[0].slots[0].entry.path, PathBuf::from("/Library/Audio/Plug-Ins/VST3/Pro-Q.vst3"));
        assert_eq!((s.racks[0].slots[1].entry.name.as_str(), s.racks[0].slots[1].comp.as_str()), ("Pro-G", "AAEC"), "gardé, avec ses réglages");
        // Deux exemplaires du même plugin : celui de la même version.
        let mut vieux = classe(CID_B, "Pro-G", "/a/Pro-G.vst3");
        vieux.version = "0".into();
        assert!(retrouver_plugins(&mut s, &[vieux, classe(CID_B, "Pro-G", "/longtemps/apres/Pro-G.vst3")]).is_empty());
        assert_eq!(s.racks[0].slots[1].entry.path, PathBuf::from("/longtemps/apres/Pro-G.vst3"));
    }

    /// Un fichier reçu peut contenir n'importe quoi : pas de chemin, pas de valeur folle.
    #[test]
    fn a_received_file_is_brought_back_within_safe_limits() {
        let mut s = travail();
        s.racks[0].slots[1].uid = 3; // identifiant en double
        s.racks[1].id = 1;
        s.racks[1].in_l = 5_000_000;
        s.racks[1].outs = (0..40).map(|k| OutPair { l: 2 * k, r: 2 * k + 1 }).chain([OutPair { l: 9_000, r: 9_001 }]).collect();
        s.racks[1].out_gain_db = 4000.0;
        s.racks[1].units = 0;
        s.racks[1].name = "x".repeat(10_000);
        s.racks[0].slots[0].mix = -8.0;
        s.master_db = 1e9;
        s.active_snapshot = Some(99);
        s.base_racks = 100_000;
        s.current_rack = 50;
        for k in 0..100 {
            s.racks.push(RackConfig::new(1000 + k, "R".into(), 0, (0, 0), vec![]));
        }
        let mut b = octets(&s, "X").unwrap();
        let text = String::from_utf8(std::mem::take(&mut b)).unwrap().replace(r#""path":"""#, r#""path":"\\\\pirate\\partage\\mal.vst3""#);
        let (_, s) = lire_octets(text.as_bytes()).unwrap();
        assert!(s.racks.iter().flat_map(|r| &r.slots).all(|x| x.entry.path.as_os_str().is_empty()));
        assert_eq!(s.racks.len(), MAX_RACKS);
        assert_ne!(s.racks[0].id, s.racks[1].id);
        assert_ne!(s.racks[0].slots[0].uid, s.racks[0].slots[1].uid);
        assert!(!s.racks[1].has_input());
        assert_eq!(s.racks[1].outs.len(), MAX_OUTS);
        assert!(s.racks[1].out_gain_db <= 24.0 && s.master_db <= 24.0 && s.racks[0].slots[0].mix == 0.0);
        assert_eq!(s.racks[1].units, 12);
        assert!(s.racks[1].name.chars().count() <= 200);
        assert!(s.active_snapshot.is_none() && s.base_racks <= MAX_RACKS && s.current_rack < MAX_RACKS);
        assert!(s.next_uid > s.racks.iter().flat_map(|r| &r.slots).map(|x| x.uid).max().unwrap());
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        let raison = |b: &[u8]| lire_octets(b).unwrap_err().to_string();
        assert_eq!(raison(b""), "ce n'est pas un projet Rack Live");
        assert_eq!(raison(b"PK\x03\x04 du zip"), "ce n'est pas un projet Rack Live");
        assert_eq!(raison(b"{\"racks\":[]}"), "ce n'est pas un projet Rack Live", "une ancienne session n'est pas un projet");
        let bon = octets(&travail(), "X").unwrap();
        assert_eq!(raison(&bon[..bon.len() / 2]), "le fichier est abîmé");
        let futur = String::from_utf8(bon).unwrap().replacen("\"format\":1", "\"format\":2", 1);
        assert_eq!(raison(futur.as_bytes()), "ce projet vient d'une version plus récente de Rack Live : mets celle-ci à jour");
    }

    #[test]
    fn names_become_file_names_that_work_everywhere() {
        for (nom, fichier) in [
            ("Concert du 21/12", "Concert du 21-12"),
            ("  Tournée été  ", "Tournée été"),
            ("a\\b:c*d?e\"f<g>h|i", "a-b-c-d-e-f-g-h-i"),
            ("Fin...", "Fin"),
            ("..", "Projet"),
            ("", "Projet"),
            ("con", "_con"),
            ("LPT1.live", "_LPT1.live"),
            ("ligne\nsuivante", "ligne suivante"),
        ] {
            assert_eq!(nom_de_fichier(nom), fichier, "{nom:?}");
        }
        assert!(nom_de_fichier(&"é".repeat(500)).len() <= 200);
        let d = config_dir().join("noms");
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(libre(&d, "Répétition"), ("Répétition".into(), d.join("Répétition.racklive")));
        std::fs::write(d.join("Répétition.racklive"), b"").unwrap();
        assert_eq!(libre(&d, "Répétition"), ("Répétition 2".into(), d.join("Répétition 2.racklive")));
    }

    #[test]
    fn someone_elses_version_is_never_overwritten() {
        let d = config_dir().join("ecrire");
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("Concert.racklive");
        assert_eq!(ecrire(&f, b"un", &[], false).unwrap().autre, None);
        assert_eq!(std::fs::read(&f).unwrap(), b"un");
        assert_eq!(ecrire(&f, b"deux", &[empreinte(b"un")], false).unwrap().autre, None, "notre propre contenu est remplacé");
        std::fs::write(&f, b"fait sur le Mac").unwrap();
        let p = ecrire(&f, b"trois", &[empreinte(b"un"), empreinte(b"deux")], false).unwrap();
        let a_cote = d.join("Concert (autre version).racklive");
        assert_eq!(p.autre.as_deref(), Some(a_cote.as_path()));
        assert_eq!((std::fs::read(&a_cote).unwrap(), std::fs::read(&f).unwrap()), (b"fait sur le Mac".to_vec(), b"trois".to_vec()));
        // Le même contenu : rien n'est touché.
        assert_eq!(ecrire(&f, b"trois", &[], false).unwrap().autre, None);
        // Remplacement accepté dans la fenêtre « Enregistrer sous ».
        assert_eq!(ecrire(&f, b"quatre", &[], true).unwrap().autre, None);
        let mut noms: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        noms.sort();
        assert_eq!(noms, ["Concert (autre version).racklive", "Concert.racklive"], "aucun fichier temporaire oublié");
        assert!(ecrire(&d.join("clé absente").join("X.racklive"), b"x", &[], false).is_err(), "on ne crée pas le dossier d'une clé retirée");
    }

    #[test]
    fn my_projects_are_listed_most_recent_first() {
        let d = dossier();
        assert!(d.starts_with(config_dir()), "les essais n'écrivent jamais dans les vrais Documents");
        assert!(lister(&d).is_empty(), "pas encore de dossier");
        std::fs::create_dir_all(&d).unwrap();
        let ecrit = |nom: &str, contenu: &[u8], il_y_a: u64| {
            let f = d.join(nom);
            std::fs::write(&f, contenu).unwrap();
            let t = SystemTime::now() - Duration::from_secs(il_y_a);
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        };
        ecrit("Concert du 21-12.racklive", &octets(&travail(), "Concert du 21/12").unwrap(), 500);
        ecrit("Renommé à la main.racklive", &octets(&travail(), "Vieux nom").unwrap(), 10);
        ecrit("Abîmé.racklive", b"\0\0\0\0", 900);
        ecrit("Concert.racklive.tmp", b"x", 1);
        ecrit("._Concert du 21-12.racklive", b"restes du Mac", 1);
        ecrit("notes.txt", b"x", 1);
        let l = lister(&d);
        assert_eq!(l.iter().map(|x| x.nom.as_str()).collect::<Vec<_>>(), ["Renommé à la main", "Concert du 21/12", "Abîmé"]);
        assert_eq!(l[1].fiche.as_ref().unwrap().scenes, 1);
        assert!(l[2].fiche.is_none());
        a_la_corbeille(&l[0].fichier).unwrap();
        assert_eq!(lister(&d).len(), 2);
        let lu = lire(&l[1].fichier).unwrap();
        assert_eq!((lu.fiche.nom.as_str(), lu.session.racks.len()), ("Concert du 21/12", 2));
        assert_eq!(lu.empreinte, empreinte(&std::fs::read(&lu.fichier).unwrap()));
        assert!(lire(&d.join("absent.racklive")).is_err());
    }
}
