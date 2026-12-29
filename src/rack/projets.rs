//! Le projet ouvert : enregistré tout seul dans son fichier, ouvert, copié, exporté, renommé.
//!
//! `session.json` garde toujours tout le travail sur l'ordinateur ; le fichier projet est écrit en
//! plus, dans un fil à part : une clé USB lente ou retirée ne retarde ni l'interface ni les pédales.

use super::{minuscule, Cure};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context as _, Result};

use super::Rack;
use crate::engine::Command;
use crate::projet::{self, Fiche, Lu, Pointeur, Pose};
use crate::session::{self, unb64, Session, SlotConfig};
use crate::vst::module::ClassEntry;
use crate::vst::plugin::PluginInstance;

/// Nouvel essai quand le fichier n'a pas pu être écrit.
const REESSAI: Duration = Duration::from_secs(5);

/// Pourquoi on écrit un fichier projet.
#[derive(Clone, Debug, PartialEq)]
enum But {
    Enregistrer,
    /// Enregistrer sous : le projet continue dans ce fichier, sous ce nom.
    Basculer(String),
    Exporter,
}

struct Travail {
    fichier: PathBuf,
    /// Créer son dossier : seulement celui des projets, jamais celui d'une clé retirée.
    creer: bool,
    contenu: Arc<Vec<u8>>,
    connues: Vec<u64>,
    but: But,
}

struct Fait {
    fichier: PathBuf,
    contenu: Arc<Vec<u8>>,
    but: But,
    resultat: Result<Pose>,
}

/// Ce que Rack Live sait du fichier du projet ouvert.
#[derive(Default)]
pub struct EtatProjet {
    fil: Option<(Sender<Travail>, Receiver<Fait>)>,
    recus: Vec<Fait>,
    en_cours: usize,
    /// Dernier contenu établi (celui de `emises.last()`).
    contenu: Arc<Vec<u8>>,
    dernier_essai: Option<Instant>,
    /// Pourquoi le fichier ne s'écrit pas en ce moment.
    pub echec: Option<String>,
    /// Dernière fois que tout était dans le fichier.
    pub enregistre: Option<SystemTime>,
    /// Le pointeur a changé : `session.json` doit le savoir.
    noter: bool,
}

/// Le fil qui écrit : il s'arrête tout seul quand son `EtatProjet` disparaît.
fn ouvrir_fil() -> (Sender<Travail>, Receiver<Fait>) {
    let (tx, travaux) = channel::<Travail>();
    let (faits, rx) = channel();
    std::thread::spawn(move || {
        for t in travaux {
            if let Some(d) = t.fichier.parent().filter(|_| t.creer) {
                let _ = std::fs::create_dir_all(d); // un échec se voit à l'écriture
            }
            let resultat = projet::ecrire(&t.fichier, &t.contenu, &t.connues, t.but != But::Enregistrer);
            if faits.send(Fait { fichier: t.fichier, contenu: t.contenu, but: t.but, resultat }).is_err() {
                break;
            }
        }
    });
    (tx, rx)
}

fn meme_fichier(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Nom d'une copie : celui du projet si le fichier le porte, sinon celui choisi pour le fichier.
fn nom_de_copie(f: &Path, nom: &str) -> String {
    let tige = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if projet::nom_de_fichier(nom) == tige { nom.to_string() } else { tige }
}

impl Rack {
    pub fn nom_projet(&self) -> &str {
        self.session.projet.as_ref().map_or("", |p| &p.nom)
    }

    /// Tout le travail établi est-il dans le fichier ?
    pub fn projet_a_jour(&self) -> bool {
        self.session.projet.as_ref().is_none_or(|p| p.confirmee.is_some() && p.emises.last() == p.confirmee.as_ref())
    }

    /// Le fichier (ou la session) ne s'écrit pas en ce moment.
    pub fn projet_en_panne(&self) -> bool {
        let bloque = self.projet.en_cours > 0 && self.projet.dernier_essai.is_some_and(|t| t.elapsed() > REESSAI);
        self.projet.echec.is_some() || self.save_failed || (bloque && !self.projet_a_jour())
    }

    /// Tant que les plugins se chargent, la session n'est pas complète : on ne la copie pas, on ne la quitte pas.
    fn fini_de_charger(&self) -> Result<()> {
        if self.is_restoring() {
            bail!("attends la fin du chargement des plugins");
        }
        Ok(())
    }

    /// Fiche du projet ouvert, telle qu'il est maintenant.
    pub fn fiche_projet(&self) -> Fiche {
        let mut f = Fiche::de(&self.session, self.nom_projet());
        // Pendant le chargement, les plugins sont encore dans la session.
        if !self.is_restoring() {
            f.plugins = self.chains.iter().map(|c| c.plugins.len() + c.missing.len()).sum();
        }
        f
    }

    /// Quand le projet a été ouvert, si on peut y revenir.
    pub fn ouverture(&self) -> Option<SystemTime> {
        let p = self.session.projet.as_ref().filter(|p| p.ouvert_le > 0)?;
        projet::ouverture().exists().then(|| projet::instant(p.ouvert_le))
    }

    // -----------------------------------------------------------------------
    // Enregistrement
    // -----------------------------------------------------------------------

    /// Établit le contenu du projet à partir de la session (appelé par `save`, avant `session.json`).
    pub(super) fn etablir_projet(&mut self) {
        let Some(p) = self.session.projet.as_ref() else { return };
        match projet::octets(&self.session, &p.nom) {
            Ok(c) => {
                let h = projet::empreinte(&c);
                self.projet.contenu = Arc::new(c);
                if let Some(p) = self.session.projet.as_mut().filter(|p| p.emises.last() != Some(&h)) {
                    p.emises.push(h);
                    let trop = p.emises.len().saturating_sub(8);
                    p.emises.drain(..trop);
                }
            }
            Err(e) => self.fail(format!("Projet non enregistré : {e:#}")),
        }
    }

    fn envoyer(&mut self, fichier: PathBuf, contenu: Arc<Vec<u8>>, connues: Vec<u64>, but: But) {
        let creer = fichier.parent() == Some(&projet::dossier());
        let fil = self.projet.fil.get_or_insert_with(ouvrir_fil);
        if fil.0.send(Travail { fichier, creer, contenu, connues, but }).is_ok() {
            self.projet.en_cours += 1;
        } else {
            self.projet.fil = None; // le prochain essai en ouvrira un neuf
        }
    }

    /// Suit les écritures en cours ; lance celle qui manque.
    pub(super) fn suivre_projet(&mut self) {
        if let Some((_, rx)) = &self.projet.fil {
            self.projet.recus.extend(rx.try_iter());
        }
        for f in std::mem::take(&mut self.projet.recus) {
            self.projet.en_cours = self.projet.en_cours.saturating_sub(1);
            self.ecriture_finie(f);
        }
        let pret = self.projet.en_cours == 0 && !self.is_restoring() && !self.projet.contenu.is_empty();
        let attendre = self.projet.echec.is_some() && self.projet.dernier_essai.is_some_and(|t| t.elapsed() < REESSAI);
        if pret && !attendre && !self.projet_a_jour() {
            if let Some(p) = &self.session.projet {
                let connues = p.emises.iter().copied().chain(p.confirmee).collect();
                let (fichier, contenu) = (p.fichier.clone(), self.projet.contenu.clone());
                self.projet.dernier_essai = Some(Instant::now());
                self.envoyer(fichier, contenu, connues, But::Enregistrer);
            }
        }
        // L'écriture confirmée est notée dans la session, sans relire les plugins.
        if self.projet.noter && pret && !self.dirty {
            self.projet.noter = false;
            self.dirty = session::write_json(&session::session_path(), &self.session).is_err();
        }
    }

    fn ecriture_finie(&mut self, f: Fait) {
        let h = projet::empreinte(&f.contenu);
        match (f.but, f.resultat) {
            (But::Enregistrer, r) => {
                // Le projet a pu changer de nom ou de fichier entre-temps.
                let Some(p) = self.session.projet.as_mut().filter(|p| p.fichier == f.fichier) else { return };
                match r {
                    Ok(pose) => {
                        p.confirmee = Some(h);
                        p.ecrit_le = projet::secondes(pose.date);
                        self.projet.noter = true;
                        self.projet.enregistre = Some(SystemTime::now());
                        let nom = p.nom.clone();
                        if self.projet.echec.take().is_some() {
                            self.cured(Cure::Projects);
                            self.info(format!("« {nom} » est de nouveau enregistré"));
                        }
                        if let Some(a) = pose.autre {
                            let a = a.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                            self.info(format!("Le fichier de « {nom} » avait été changé ailleurs : cette version est gardée à côté, « {a} »"));
                        }
                    }
                    Err(e) => {
                        let nom = p.nom.clone();
                        if self.projet.echec.replace(format!("{e:#}")).is_none() {
                            self.fail_at(Cure::Projects, format!("« {nom} » n'est pas enregistré dans son fichier ({e:#}) : ton travail reste sur cet ordinateur, Rack Live réessaie"));
                        }
                    }
                }
            }
            (But::Basculer(nom), Ok(pose)) => {
                let _ = std::fs::write(projet::ouverture(), &*f.contenu);
                self.info(format!("Enregistré sous « {nom} »"));
                self.projet.echec = None;
                self.projet.enregistre = Some(SystemTime::now());
                self.projet.contenu = f.contenu;
                self.session.projet = Some(Pointeur {
                    fichier: f.fichier,
                    nom,
                    confirmee: Some(h),
                    emises: vec![h],
                    ecrit_le: projet::secondes(pose.date),
                    ouvert_le: projet::secondes(SystemTime::now()),
                });
                // Ce qui a bougé pendant la copie part dans le nouveau fichier.
                self.dirty = true;
            }
            (But::Exporter, Ok(_)) => self.info(format!("Exporté : {}", f.fichier.display())),
            (But::Basculer(_), Err(e)) => self.fail(format!("Enregistrer sous : impossible ({e:#})")),
            (But::Exporter, Err(e)) => self.fail(format!("Exporter : impossible ({e:#})")),
        }
    }

    /// Attend la fin des écritures, au plus `max`. Vrai si tout est dans le fichier.
    pub fn attendre_projet(&mut self, max: Duration) -> bool {
        let fin = Instant::now() + max;
        loop {
            self.suivre_projet();
            if self.projet.en_cours == 0 {
                return self.projet_a_jour();
            }
            let Some((_, rx)) = &self.projet.fil else { return false };
            match rx.recv_timeout(fin.saturating_duration_since(Instant::now())) {
                Ok(f) => self.projet.recus.push(f),
                Err(_) => return false,
            }
        }
    }

    // -----------------------------------------------------------------------
    // Copies
    // -----------------------------------------------------------------------

    fn copie(&mut self, f: PathBuf, nom: &str, but: But) {
        self.save();
        match self.fini_de_charger().and_then(|()| projet::octets(&self.session, nom)) {
            Ok(c) => self.envoyer(f, Arc::new(c), Vec::new(), but),
            Err(e) => self.fail(format!("Copie impossible : {e:#}")),
        }
    }

    /// Enregistre sous un autre fichier, et continue dedans. Le son ne s'arrête pas.
    pub fn enregistrer_sous(&mut self, f: PathBuf) {
        let f = projet::avec_extension(f);
        if self.session.projet.as_ref().is_some_and(|p| meme_fichier(&p.fichier, &f)) {
            self.save();
            return;
        }
        let nom = nom_de_copie(&f, self.nom_projet());
        self.copie(f, &nom, But::Basculer(nom.clone()));
    }

    /// Nouveau projet, copie de celui-ci : même travail, sous un autre nom, dans « Mes projets ».
    pub fn copier_sous(&mut self, nom: &str) {
        let (nom, f) = projet::libre(&projet::dossier(), nom);
        self.copie(f, &nom, But::Basculer(nom.clone()));
    }

    /// Une copie ailleurs (clé USB…) : le projet ouvert ne change pas.
    pub fn exporter(&mut self, f: PathBuf) {
        let f = projet::avec_extension(f);
        if self.session.projet.as_ref().is_some_and(|p| meme_fichier(&p.fichier, &f)) {
            self.info("C'est le fichier du projet ouvert : il s'enregistre déjà tout seul");
            return;
        }
        let nom = nom_de_copie(&f, self.nom_projet());
        self.copie(f, &nom, But::Exporter);
    }

    pub fn renommer_projet(&mut self, nom: &str) -> Result<()> {
        let nom = nom.trim();
        if nom.is_empty() {
            bail!("il faut un nom");
        }
        let Some(p) = self.session.projet.clone().filter(|p| p.nom != nom) else { return Ok(()) };
        let dossier = p.fichier.parent().context("chemin sans dossier")?;
        let neuf = dossier.join(format!("{}.{}", projet::nom_de_fichier(nom), projet::EXTENSION));
        if neuf != p.fichier {
            if neuf.exists() && !meme_fichier(&neuf, &p.fichier) {
                bail!("un projet porte déjà ce nom");
            }
            if !dossier.is_dir() && dossier != projet::dossier() {
                bail!("le disque ne répond pas");
            }
            self.attendre_projet(Duration::from_secs(2));
            if p.fichier.exists() {
                std::fs::rename(&p.fichier, &neuf)?;
            }
        }
        if let Some(p) = self.session.projet.as_mut() {
            p.fichier = neuf;
            p.nom = nom.to_string();
        }
        self.projet.noter = true;
        self.dirty = true;
        self.save();
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Changer de projet
    // -----------------------------------------------------------------------

    /// Avant de quitter le projet ouvert : il est dans son fichier, ou en copie dans « Mes projets ».
    fn mettre_a_l_abri(&mut self) -> Result<()> {
        self.fini_de_charger()?;
        self.save();
        if self.attendre_projet(Duration::from_secs(5)) {
            return Ok(());
        }
        let nom = self.nom_projet().to_string();
        let c = projet::octets(&self.session, &nom)?;
        let copie = projet::recuperer(&nom, &c).with_context(|| format!("« {nom} » ne s'enregistre pas, on reste dessus"))?;
        self.info(format!("« {nom} » ne s'enregistre pas dans son fichier : une copie est dans tes projets, « {copie} »"));
        Ok(())
    }

    /// Remplace tout le travail par celui-ci ; les plugins se rechargent un par un (`restore_step`).
    /// `audio_wanted` dit si le son doit repartir ensuite.
    fn installer(&mut self, neuf: Session, memes_plugins: &[ClassEntry]) {
        let sonne = self.engine.is_running() || self.audio_wanted || self.last_restart_try.is_some();
        for p in self.chains.iter_mut().flat_map(|c| &mut c.plugins) {
            p.editor = None;
        }
        self.stop_audio();
        self.last_restart_try = None;
        // Plugins déjà chargés ici : connus, même si l'analyse ne les a pas (encore) vus.
        let connus: Vec<ClassEntry> = memes_plugins.iter().cloned().chain(self.all_plugins().map(|p| p.entry.clone())).collect();
        let mut s = projet::sur_cet_ordinateur(neuf, &self.session);
        projet::retrouver_plugins(&mut s, &connus);
        self.chains.clear();
        self.restore_queue.clear();
        self.projet = EtatProjet::default();
        self.projet_change = true;
        self.forget_steps();
        self.session = s;
        self.preparer();
        self.audio_wanted = sonne;
    }

    /// Note le projet installé, tout de suite : un plantage pendant le chargement doit revenir ici.
    fn noter_installation(&mut self) {
        self.dirty = session::write_json(&session::session_path(), &self.session).is_err() || !self.projet_a_jour();
        self.begin_restore();
    }

    /// Vrai si le travail a changé, faux si ce projet était déjà ouvert.
    pub fn ouvrir_projet(&mut self, lu: Lu, connus: &[ClassEntry]) -> Result<bool> {
        if self.session.projet.as_ref().is_some_and(|p| meme_fichier(&p.fichier, &lu.fichier)) {
            self.info(format!("« {} » est déjà ouvert", self.nom_projet()));
            return Ok(false);
        }
        self.mettre_a_l_abri()?;
        self.installer(lu.session, connus);
        self.session.projet = Some(Pointeur {
            fichier: lu.fichier,
            nom: lu.fiche.nom.clone(),
            confirmee: Some(lu.empreinte),
            emises: vec![lu.empreinte],
            ecrit_le: projet::secondes(lu.date),
            ouvert_le: 0,
        });
        self.projet.enregistre = Some(lu.date);
        projet::garder_ouverture(&mut self.session);
        self.noter_installation();
        self.info(format!("Projet ouvert : {}", lu.fiche.nom));
        Ok(true)
    }

    /// Un projet vide : les racks de base, sans entrée ni scène. Les appareils MIDI restent allumés.
    pub fn nouveau_projet(&mut self, nom: &str) -> Result<()> {
        self.mettre_a_l_abri()?;
        let mut s = Session { midi_devices: self.session.midi_devices.clone(), keys_on: self.session.keys_on, ..Default::default() };
        s.racks.push(s.empty_rack());
        self.installer(s, &[]);
        let (nom, fichier) = projet::libre(&projet::dossier(), nom);
        self.info(format!("Nouveau projet : {nom}"));
        self.session.projet = Some(Pointeur { fichier, nom, ..Default::default() });
        projet::garder_ouverture(&mut self.session);
        self.noter_installation();
        self.save();
        Ok(())
    }

    /// Le projet redevient comme à son ouverture.
    pub fn revenir_a_l_ouverture(&mut self, connus: &[ClassEntry]) -> Result<()> {
        self.fini_de_charger()?;
        let b = std::fs::read(projet::ouverture()).context("l'état de l'ouverture n'est plus là")?;
        let (_, s) = projet::lire_octets(&b)?;
        self.attendre_projet(Duration::from_secs(5));
        let p = self.session.projet.clone();
        self.installer(s, connus);
        self.session.projet = p;
        // Déjà plus récent que le fichier, si l'appli tombait maintenant.
        self.etablir_projet();
        self.noter_installation();
        self.dirty = true;
        self.info(format!("« {} » est revenu à son ouverture", self.nom_projet()));
        Ok(())
    }

    /// L'analyse vient de trouver des plugins : ceux qui manquaient reprennent leur place, qu'ils viennent
    /// d'un autre ordinateur ou d'être réinstallés sur celui-ci. Un plugin mis de côté (il a planté ou refusé
    /// de s'ouvrir) attend le prochain lancement.
    pub fn retrouver(&mut self, connus: &[ClassEntry]) {
        let sans_fichier = |e: &ClassEntry| e.path.as_os_str().is_empty() || !e.path.exists();
        for (_, sc) in self.restore_queue.iter_mut().filter(|(_, sc)| sans_fichier(&sc.entry)) {
            if let Some(e) = projet::trouver(&sc.entry, connus) {
                sc.entry = e.clone();
            }
        }
        for k in 0..self.chains.len() {
            let mut j = 0;
            while j < self.chains[k].missing.len() {
                let (at, sc) = self.chains[k].missing[j].clone();
                let Some(e) = projet::trouver(&sc.entry, connus).filter(|_| !self.chains[k].is_aside(sc.uid)) else {
                    j += 1;
                    continue;
                };
                match self.recharger_absent(k, at, SlotConfig { entry: e.clone(), ..sc }) {
                    Ok(()) => {
                        self.chains[k].missing.remove(j);
                        self.info(format!("{} est retrouvé : il reprend sa place et ses réglages", e.name));
                    }
                    Err(err) => {
                        self.info(format!("{} ne se charge pas ({err:#}) : gardé dans le projet", e.name));
                        if e.path.exists() {
                            let uid = self.chains[k].missing[j].1.uid;
                            self.chains[k].aside.push(uid);
                        }
                        self.chains[k].missing[j].1.entry = e.clone();
                        j += 1;
                    }
                }
                self.mark_dirty();
            }
        }
    }

    /// Recharge tout de suite un plugin mis de côté, à sa place et avec ses réglages.
    pub fn reload_aside(&mut self, uid: u64) {
        let found = self.chains.iter().enumerate().find_map(|(k, c)| c.missing.iter().position(|(_, m)| m.uid == uid).map(|j| (k, j)));
        let Some((k, j)) = found else { return };
        let (at, sc) = self.chains[k].missing[j].clone();
        let name = sc.entry.name.clone();
        match self.recharger_absent(k, at, sc) {
            Ok(()) => {
                self.chains[k].missing.remove(j);
                self.chains[k].aside.retain(|u| *u != uid);
                self.info(format!("{name} est de retour, avec ses réglages"));
                self.mark_dirty();
            }
            Err(e) => self.fail(format!("{name} ne s'ouvre toujours pas : {}", minuscule(&crate::vst::scan::plain_reason(&format!("{e:#}"))))),
        }
    }

    fn recharger_absent(&mut self, k: usize, at: usize, sc: SlotConfig) -> Result<()> {
        crate::gardien::update(|d| d.plugin = Some(sc.uid));
        let inst = PluginInstance::load(&sc.entry, sc.uid);
        crate::gardien::update(|d| d.plugin = None);
        let mut inst = inst?;
        inst.flags.bypass.store(sc.bypass, Ordering::Relaxed);
        inst.set_mix(sc.mix);
        inst.set_states(&unb64(&sc.comp), &unb64(&sc.ctrl));
        let slot = match &self.engine.running {
            Some(n) => Some(inst.activate(n.sample_rate as f64, n.max_block)?),
            None => None,
        };
        // Sa place, moins les absents qui sont devant lui.
        let ch = &mut self.chains[k];
        let i = (at - ch.missing.iter().filter(|(a, _)| *a < at).count()).min(ch.plugins.len());
        ch.plugins.insert(i, inst);
        if let Some(s) = slot {
            let _ = self.engine.send(Command::Insert(self.chains[k].id, Box::new(s)));
            self.send_order(k);
        }
        self.update_alignment();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{Binding, Target, Trigger};
    use crate::projet::{au_lancement, dossier, empreinte, lire, octets};
    use crate::session::MidiDevice;
    use crate::vst::essai;

    /// Lance Rack Live sur la session enregistrée, comme l'appli.
    fn lancer() -> Rack {
        let s = session::load_session().unwrap_or_default();
        let (s, notes) = au_lancement(s, &[essai::gain()], false);
        let mut r = Rack::new(s);
        r.session.audio.host = "Carte d'essai".into(); // aucun vrai pilote ne s'ouvre
        for n in notes {
            r.info(n);
        }
        r.restore();
        r
    }

    fn enregistrer(r: &mut Rack) {
        r.save();
        assert!(r.attendre_projet(Duration::from_secs(5)), "{:?}", r.projet.echec);
    }

    fn fichier(r: &Rack) -> PathBuf {
        r.session.projet.as_ref().unwrap().fichier.clone()
    }

    fn dit(r: &Rack, quoi: &str) -> bool {
        r.journal.iter().any(|(_, m)| m.contains(quoi))
    }

    fn gain_de(r: &Rack, k: usize, i: usize) -> f64 {
        f64::from_le_bytes(r.chains[k].plugins[i].get_states().0[..8].try_into().unwrap())
    }

    /// Un projet fait ailleurs, avec un plugin et une scène.
    fn autre_projet(nom: &str) -> PathBuf {
        let mut s = Session { poste: 1234, master_db: -7.0, ..Default::default() };
        s.racks = vec![s.empty_rack()];
        s.racks[0].name = "Basse".into();
        let mut e = essai::gain();
        e.path = PathBuf::from("ailleurs.vst3");
        s.racks[0].slots = vec![SlotConfig { uid: 1, entry: e, bypass: true, comp: session::b64(&essai::state(0.25, 0)), ctrl: String::new(), mix: 1.0 }];
        s.audio.output = Some("Carte du Mac".into());
        std::fs::create_dir_all(dossier()).unwrap();
        let f = dossier().join(format!("{nom}.racklive"));
        projet::ecrire(&f, &octets(&s, nom).unwrap(), &[], true).unwrap();
        f
    }

    #[test]
    fn the_work_already_there_becomes_the_first_project() {
        let mut avant = Rack::new(Session::default());
        avant.session.racks[0].name = "Chant".into();
        avant.add_plugin(&essai::gain()).unwrap();
        avant.save();
        assert!(avant.session.projet.is_none(), "session d'avant les projets");
        drop(avant);

        let mut r = lancer();
        assert_eq!(r.nom_projet(), "Mon projet");
        assert_eq!((r.session.racks[0].name.as_str(), r.chains[0].plugins.len()), ("Chant", 1), "rien n'est perdu");
        r.last_autosave = Instant::now() - Duration::from_secs(20);
        r.last_edit = Instant::now() - Duration::from_secs(20);
        r.tick();
        assert!(r.attendre_projet(Duration::from_secs(5)), "enregistré sans rien demander");
        let lu = lire(&dossier().join("Mon projet.racklive")).unwrap();
        assert_eq!((lu.session.racks[0].name.as_str(), lu.session.racks[0].slots.len()), ("Chant", 1));
        assert!(r.projet.enregistre.is_some());
        r.shutdown();
        let poste = r.session.poste;
        assert_ne!(poste, 0);
        // Lancement suivant : le même projet, pas un deuxième.
        let r = lancer();
        assert_eq!((r.nom_projet(), r.session.poste), ("Mon projet", poste));
        assert_eq!(projet::lister(&dossier()).len(), 1);
        assert!(r.projet_a_jour());
    }

    /// Clé USB retirée en plein travail : rien n'est perdu, et le fichier revient avec la clé.
    #[test]
    fn a_missing_key_is_told_and_the_file_comes_back_with_it() {
        let mut r = lancer();
        enregistrer(&mut r);
        let f = fichier(&r);
        let (cle, poche) = (f.parent().unwrap().to_path_buf(), session::config_dir().join("poche"));
        std::fs::rename(&cle, &poche).unwrap();
        std::fs::write(&cle, b"").unwrap(); // le dossier ne peut pas être recréé
        r.session.racks[0].name = "Refait".into();
        for _ in 0..3 {
            r.save();
            assert!(!r.attendre_projet(Duration::from_secs(5)));
            r.projet.dernier_essai = None;
        }
        assert!(r.projet.echec.is_some() && !r.projet_a_jour());
        assert_eq!(r.journal.iter().filter(|(_, m)| m.contains("pas enregistré")).count(), 1, "dit une fois");
        assert_eq!(session::load_session().unwrap().racks[0].name, "Refait", "le travail est sur l'ordinateur");
        std::fs::remove_file(&cle).unwrap();
        std::fs::rename(&poche, &cle).unwrap();
        r.projet.dernier_essai = Some(Instant::now() - Duration::from_secs(20));
        r.tick();
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(lire(&f).unwrap().session.racks[0].name, "Refait");
        assert!(r.projet.echec.is_none() && dit(&r, "de nouveau enregistré"));
    }

    #[test]
    fn opening_a_project_saves_the_current_one_and_keeps_the_computer() {
        let mut r = lancer();
        r.session.audio.output = Some("Orion".into());
        r.session.racks[0].name = "Chant".into();
        r.session.midi_bindings = vec![Binding { trigger: Trigger::Key('G'), target: Target::Next, dev: 0 }];
        r.add_plugin(&essai::gain()).unwrap();
        r.start_fake();
        let premier = fichier(&r);
        let f = autre_projet("Répétition");
        r.ouvrir_projet(lire(&f).unwrap(), &[essai::gain()]).unwrap();
        assert!(!r.engine.is_running() && r.audio_wanted, "le son s'arrête, puis il doit repartir");
        while r.restore_step() > 0 {}
        assert_eq!((r.nom_projet(), fichier(&r)), ("Répétition", f));
        assert_eq!((r.session.racks[0].name.as_str(), r.session.racks.len(), r.session.master_db), ("Basse", 8, -7.0));
        assert_eq!(r.chains[0].plugins.len(), 1);
        assert_eq!(gain_de(&r, 0, 0), 0.25, "le plugin a ses réglages");
        assert!(r.chains[0].plugins[0].flags.bypass.load(Ordering::Relaxed));
        assert_eq!(r.chains[0].plugins[0].entry.path, essai::gain().path, "chargé depuis cet ordinateur, pas depuis le chemin du fichier");
        assert_eq!(r.session.audio.output.as_deref(), Some("Orion"));
        assert!(r.session.midi_bindings.is_empty());
        let garde = lire(&premier).unwrap().session;
        assert_eq!((garde.racks[0].name.as_str(), garde.midi_bindings.len(), garde.racks[0].slots.len()), ("Chant", 1, 1), "l'autre est enregistré");
        // Un plantage maintenant relancerait bien ce projet-ci.
        assert_eq!(session::load_session().unwrap().projet.unwrap().nom, "Répétition");
        // Audio arrêté par l'utilisateur : il ne repart pas tout seul.
        r.audio_wanted = false;
        r.ouvrir_projet(lire(&premier).unwrap(), &[essai::gain()]).unwrap();
        assert!(!r.audio_wanted);
        // Un projet déjà ouvert n'est pas rechargé.
        while r.restore_step() > 0 {}
        r.session.racks[1].name = "Gardé".into();
        r.ouvrir_projet(lire(&premier).unwrap(), &[]).unwrap();
        assert_eq!(r.session.racks[1].name, "Gardé");
    }

    /// Le projet en cours ne peut être mis à l'abri nulle part : on reste dessus.
    #[test]
    fn the_current_work_is_never_dropped() {
        let mut r = lancer();
        enregistrer(&mut r);
        let ailleurs = session::config_dir().join("cle");
        std::fs::create_dir_all(&ailleurs).unwrap();
        r.enregistrer_sous(ailleurs.join("Concert.racklive"));
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(r.nom_projet(), "Concert");
        let f = autre_projet("Répétition");
        let lu = lire(&f).unwrap();
        r.session.racks[0].name = "Fragile".into();
        std::fs::rename(&ailleurs, session::config_dir().join("poche")).unwrap();
        // Clé retirée : une copie part dans les projets, puis on ouvre l'autre.
        let mur = dossier();
        let cache = session::config_dir().join("cache");
        std::fs::rename(&mur, &cache).unwrap();
        std::fs::write(&mur, b"").unwrap();
        let e = r.ouvrir_projet(lu.clone(), &[]).unwrap_err();
        assert!(format!("{e:#}").contains("Concert"), "{e:#}");
        assert_eq!((r.nom_projet(), r.session.racks[0].name.as_str()), ("Concert", "Fragile"));
        std::fs::remove_file(&mur).unwrap();
        std::fs::rename(&cache, &mur).unwrap();
        r.ouvrir_projet(lu, &[]).unwrap();
        assert_eq!(r.nom_projet(), "Répétition");
        assert_eq!(lire(&dossier().join("Concert (récupéré).racklive")).unwrap().session.racks[0].name, "Fragile");
    }

    /// La clé est passée par le Mac entre deux séances : c'est le fichier qui compte.
    #[test]
    fn a_file_changed_elsewhere_wins_at_launch() {
        let mut r = lancer();
        enregistrer(&mut r);
        r.shutdown();
        let f = fichier(&r);
        let sur_le_mac = |nom: &str| {
            let mut s = lire(&f).unwrap().session;
            s.racks[0].name = nom.into();
            std::fs::write(&f, octets(&s, "Mon projet").unwrap()).unwrap();
        };
        sur_le_mac("Du Mac");
        let mut r = lancer();
        assert_eq!(r.session.racks[0].name, "Du Mac");
        assert_eq!(projet::lister(&dossier()).len(), 1, "le travail d'ici y était déjà : pas de copie");
        // Cette fois, du travail d'ici n'était pas dans le fichier.
        r.session.racks[0].name = "D'ici".into();
        r.save();
        assert!(r.attendre_projet(Duration::from_secs(5)));
        let mut s = session::load_session().unwrap();
        s.racks[0].name = "D'ici, pas enregistré".into();
        s.projet.as_mut().unwrap().emises.push(42);
        session::write_json(&session::session_path(), &s).unwrap();
        sur_le_mac("Du Mac 2");
        let r = lancer();
        assert_eq!(r.session.racks[0].name, "Du Mac 2");
        assert_eq!(lire(&dossier().join("Mon projet (récupéré).racklive")).unwrap().session.racks[0].name, "D'ici, pas enregistré");
        assert!(dit(&r, "récupéré"));
    }

    /// Notre propre écriture, pas encore confirmée quand l'appli est tombée, n'est pas celle d'un autre.
    #[test]
    fn our_own_last_write_is_recognised_after_a_crash() {
        let mut r = lancer();
        enregistrer(&mut r);
        let f = fichier(&r);
        let avant = session::load_session().unwrap();
        r.session.racks[0].name = "Dernier mot".into();
        enregistrer(&mut r);
        // Plantage : session.json est à jour, mais sans la confirmation de l'écriture.
        let mut s = session::load_session().unwrap();
        s.projet.as_mut().unwrap().confirmee = avant.projet.unwrap().confirmee;
        assert!(s.projet.as_ref().unwrap().emises.contains(&empreinte(&std::fs::read(&f).unwrap())));
        session::write_json(&session::session_path(), &s).unwrap();
        let r = lancer();
        assert_eq!(r.session.racks[0].name, "Dernier mot");
        assert!(r.projet_a_jour());
        assert_eq!(projet::lister(&dossier()).len(), 1);
    }

    #[test]
    fn an_unreadable_file_does_not_replace_the_work() {
        let mut r = lancer();
        r.session.racks[0].name = "Bon".into();
        enregistrer(&mut r);
        r.shutdown();
        std::fs::write(fichier(&r), [0u8; 50]).unwrap();
        let mut r = lancer();
        assert_eq!(r.session.racks[0].name, "Bon");
        r.save();
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(lire(&fichier(&r)).unwrap().session.racks[0].name, "Bon");
        assert_eq!(std::fs::read(dossier().join("Mon projet (autre version).racklive")).unwrap(), [0u8; 50], "gardé à côté");
    }

    #[test]
    fn renaming_moves_the_file() {
        let mut r = lancer();
        enregistrer(&mut r);
        let vieux = fichier(&r);
        autre_projet("Répétition");
        r.renommer_projet("  Concert du 21/12 ").unwrap();
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!((r.nom_projet(), fichier(&r)), ("Concert du 21/12", dossier().join("Concert du 21-12.racklive")));
        assert!(!vieux.exists());
        assert_eq!(lire(&fichier(&r)).unwrap().fiche.nom, "Concert du 21/12");
        assert!(r.renommer_projet("Répétition").unwrap_err().to_string().contains("déjà"));
        assert!(r.renommer_projet("   ").is_err());
        // Seule une majuscule change : c'est le même fichier.
        r.renommer_projet("CONCERT du 21/12").unwrap();
        assert_eq!(r.nom_projet(), "CONCERT du 21/12");
        assert_eq!(projet::lister(&dossier()).len(), 2);
        assert_eq!(session::load_session().unwrap().projet.unwrap().nom, "CONCERT du 21/12");
    }

    #[test]
    fn save_as_continues_in_the_copy_and_export_does_not() {
        let mut r = lancer();
        r.start_fake();
        r.session.racks[0].name = "Commun".into();
        enregistrer(&mut r);
        let premier = fichier(&r);
        r.exporter(session::config_dir().join("Pour la clé"));
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(fichier(&r), premier, "exporter ne change pas de projet");
        let exporte = lire(&session::config_dir().join("Pour la clé.racklive")).unwrap();
        assert_eq!((exporte.fiche.nom.as_str(), exporte.session.racks[0].name.as_str()), ("Pour la clé", "Commun"));
        r.copier_sous("Mon projet"); // nom déjà pris
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(r.nom_projet(), "Mon projet 2");
        assert!(r.engine.is_running(), "le son ne s'arrête pas pour une copie");
        r.session.racks[0].name = "Seulement ici".into();
        enregistrer(&mut r);
        assert_eq!(lire(&premier).unwrap().session.racks[0].name, "Commun");
        assert_eq!(lire(&fichier(&r)).unwrap().session.racks[0].name, "Seulement ici");
        assert!(r.engine.stop_fake());
        // Copie impossible : on reste sur le projet ouvert.
        r.enregistrer_sous(session::config_dir().join("clé absente").join("X.racklive"));
        r.attendre_projet(Duration::from_secs(5));
        assert_eq!(r.nom_projet(), "Mon projet 2");
        assert!(dit(&r, "impossible"));
    }

    #[test]
    fn going_back_to_the_opening_state() {
        let mut r = lancer();
        r.add_plugin(&essai::gain()).unwrap();
        r.chains[0].plugins[0].set_states(&essai::state(0.5, 0), &[]);
        r.session.racks[0].name = "À l'ouverture".into();
        enregistrer(&mut r);
        r.shutdown();
        let mut r = lancer();
        assert!(r.ouverture().is_some());
        r.session.racks[0].name = "Raté".into();
        r.chains[0].plugins[0].set_states(&essai::state(0.9, 0), &[]);
        r.snapshot_new();
        enregistrer(&mut r);
        r.revenir_a_l_ouverture(&[essai::gain()]).unwrap();
        while r.restore_step() > 0 {}
        assert_eq!((r.session.racks[0].name.as_str(), r.session.snapshots.len()), ("À l'ouverture", 0));
        assert_eq!(gain_de(&r, 0, 0), 0.5);
        enregistrer(&mut r);
        assert_eq!(lire(&fichier(&r)).unwrap().session.racks[0].name, "À l'ouverture");
        assert_eq!(projet::lister(&dossier()).len(), 1);
        assert!(r.ouverture().is_some(), "on peut y revenir encore");
    }

    #[test]
    fn a_new_empty_project_keeps_the_midi_devices_on() {
        let mut r = lancer();
        r.add_plugin(&essai::gain()).unwrap();
        r.snapshot_new();
        r.session.midi_devices = vec![MidiDevice { on: true, ..MidiDevice::new("Pédalier") }];
        r.session.midi_bindings = vec![Binding { trigger: Trigger::Key('G'), target: Target::Next, dev: 0 }];
        r.nouveau_projet("Tournée hiver").unwrap();
        assert!(r.attendre_projet(Duration::from_secs(5)));
        assert_eq!(r.nom_projet(), "Tournée hiver");
        assert_eq!(r.session.racks.len(), 8);
        assert!(r.session.racks.iter().all(|x| x.is_unused()) && r.session.snapshots.is_empty() && r.session.midi_bindings.is_empty());
        assert!(r.session.midi_devices[0].on, "la pédale reste allumée");
        assert!(lire(&fichier(&r)).is_ok());
        assert_eq!(projet::lister(&dossier()).len(), 2);
    }

    /// Pendant le chargement, la session n'est pas complète : on ne la copie pas et on ne la quitte pas.
    #[test]
    fn nothing_leaves_a_project_that_is_still_loading() {
        let mut r = lancer();
        r.add_plugin(&essai::gain()).unwrap();
        enregistrer(&mut r);
        r.shutdown();
        let s = session::load_session().unwrap();
        let mut r = Rack::new(s);
        r.begin_restore();
        assert!(r.is_restoring());
        let lu = lire(&autre_projet("Répétition")).unwrap();
        assert!(r.ouvrir_projet(lu, &[]).unwrap_err().to_string().contains("chargement"));
        assert!(r.nouveau_projet("Vide").is_err() && r.revenir_a_l_ouverture(&[]).is_err());
        r.copier_sous("Copie");
        r.exporter(session::config_dir().join("Copie"));
        assert_eq!(r.projet.en_cours, 0);
        assert!(dit(&r, "chargement"));
        assert_eq!(r.nom_projet(), "Mon projet");
    }

    /// Un disque qui ne répond ni oui ni non n'est pas « Enregistré ».
    #[test]
    fn a_write_that_never_ends_is_shown() {
        let mut r = lancer();
        enregistrer(&mut r);
        assert!(!r.projet_en_panne());
        r.session.projet.as_mut().unwrap().emises.push(7);
        r.projet.en_cours = 1;
        r.projet.dernier_essai = Some(Instant::now());
        assert!(!r.projet_en_panne(), "une écriture normale ne fait pas clignoter le témoin");
        r.projet.dernier_essai = Some(Instant::now() - Duration::from_secs(9));
        assert!(r.projet_en_panne());
    }

    /// Un plugin absent garde sa place, et revient dès que l'analyse le trouve.
    #[test]
    fn a_missing_plugin_comes_back_once_installed() {
        let mut r = lancer();
        for g in [0.1, 0.2, 0.3] {
            r.add_plugin(&essai::gain()).unwrap();
            let i = r.chains[0].plugins.len() - 1;
            r.chains[0].plugins[i].set_states(&essai::state(g, 0), &[]);
        }
        r.save();
        let mut s = r.session.clone();
        // Le deuxième vient d'un projet, et n'est pas installé ici.
        s.racks[0].slots[1].entry = ClassEntry { path: PathBuf::new(), name: "Pro-G".into(), ..s.racks[0].slots[1].entry.clone() };
        let mut r = Rack::new(s);
        r.restore();
        assert_eq!(r.chains[0].plugins.len(), 2);
        assert!(dit(&r, "Pro-G"));
        r.start_fake();
        r.retrouver(&[]);
        assert_eq!(r.chains[0].plugins.len(), 2);
        r.retrouver(&[essai::gain()]);
        assert_eq!(r.chains[0].plugins.len(), 3);
        assert_eq!([gain_de(&r, 0, 0), gain_de(&r, 0, 1), gain_de(&r, 0, 2)], [0.1, 0.2, 0.3], "à sa place, avec ses réglages");
        let flags = r.chains[0].plugins[1].flags.clone();
        let t0 = Instant::now();
        while flags.process_calls.load(Ordering::Relaxed) == 0 {
            assert!(t0.elapsed() < Duration::from_secs(5), "il devrait traiter le son");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(r.engine.stop_fake());
    }

    /// Désinstallé puis réinstallé sur ce même ordinateur : l'analyse le ramène aussi, sans relancer l'appli.
    #[test]
    fn a_plugin_reinstalled_on_this_computer_comes_back_too() {
        let mut r = lancer();
        for g in [0.1, 0.2] {
            r.add_plugin(&essai::gain()).unwrap();
            let i = r.chains[0].plugins.len() - 1;
            r.chains[0].plugins[i].set_states(&essai::state(g, 0), &[]);
        }
        r.save();
        let mut s = r.session.clone();
        // Son fichier n'est plus là au lancement.
        s.racks[0].slots[0].entry.path = PathBuf::from("Z:/plus-la/Pro-G.vst3");
        let mut r = Rack::new(s);
        r.restore();
        assert_eq!((r.chains[0].plugins.len(), r.chains[0].missing.len()), (1, 1));
        r.retrouver(&[essai::gain()]);
        assert_eq!((r.chains[0].plugins.len(), r.chains[0].missing.len()), (2, 0));
        assert_eq!([gain_de(&r, 0, 0), gain_de(&r, 0, 1)], [0.1, 0.2], "à sa place, avec ses réglages");
    }

    /// Mis de côté après un plantage : l'analyse ne le recharge pas en pleine séance.
    #[test]
    fn a_plugin_left_out_after_a_crash_is_not_reloaded_by_a_scan() {
        let mut r = lancer();
        r.add_plugin(&essai::gain()).unwrap();
        r.save();
        let mut r = Rack::new(r.session.clone());
        let sc = r.session.racks[0].slots[0].clone();
        r.chains[0].aside.push(sc.uid);
        r.chains[0].missing.push((0, sc));
        r.retrouver(&[essai::gain()]);
        assert_eq!((r.chains[0].plugins.len(), r.chains[0].missing.len()), (0, 1));
    }

    /// Le gardien laisse de côté le plugin fautif de la séance d'avant, pas son homonyme d'un autre projet.
    #[test]
    fn a_plugin_left_out_at_launch_does_not_affect_other_projects() {
        let mut r = lancer();
        crate::gardien::pretend(Some(crate::gardien::Resume { count: 0, doing: crate::gardien::Doing { plugin: Some(1), ..Default::default() }, crash: None }));
        r.ouvrir_projet(lire(&autre_projet("Répétition")).unwrap(), &[essai::gain()]).unwrap();
        while r.restore_step() > 0 {}
        crate::gardien::pretend(None);
        assert_eq!(r.chains[0].plugins.len(), 1);
    }
}
