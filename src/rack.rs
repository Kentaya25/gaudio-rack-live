//! Les racks : chaînes de plugins, branchements, moteur audio, scènes et
//! sauvegarde. Toute la logique est ici ; l'interface ne fait qu'appeler ces méthodes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};

use crate::control::{self, Target};
use crate::engine::{AudioSettings, Command, Engine, Micros, RackControls, RackDsp, Route, MAX_CHAIN, MAX_DELAY, MAX_OUTS, MAX_RACKS};
use crate::session::{self, b64, unb64, OutPair, RackConfig, Scope, Session, SlotConfig, SnapEntry, Snapshot};
use crate::vst::module::ClassEntry;
use crate::vst::plugin::{AudioSlot, PluginInstance};
use gaudio_micro::installation::{EtatMicro, Micro};
use gaudio_micro::lien::{Emetteur, Lien};

use std::sync::atomic::Ordering;
use vst3::Steinberg::Vst::RestartFlags_;

mod projets;
mod retour;
pub use retour::{Gain, Switch, Words};
use retour::{Before, Step};

/// Nombre de couleurs de rack (palette dans `ui::theme`).
pub const RACK_COLORS: usize = 8;

/// Un rack côté interface : ses plugins et ses commandes partagées avec le thread audio.
/// Le nom, la couleur et les branchements sont dans `session.racks` (même ordre).
pub struct Chain {
    pub id: u64,
    pub plugins: Vec<PluginInstance>,
    pub controls: Arc<RackControls>,
    /// Plugins absents ou mis de côté, avec leur place dans la chaîne : ils restent dans la session.
    missing: Vec<(usize, SlotConfig)>,
    /// Parmi eux, ceux dont le fichier est bien là : mis de côté après un plantage, ou refus de se charger.
    aside: Vec<u64>,
    /// Latence de la chaîne (échantillons) et retard ajouté à chaque sortie pour l'alignement.
    pub latency: u32,
    pub delays: [u32; MAX_OUTS],
    /// Retards déjà transmis au moteur (`None` : à envoyer).
    sent: Option<[u32; MAX_OUTS]>,
}

/// Un plugin tel qu'il s'enregistre, avec ses réglages du moment.
fn slot_of(p: &PluginInstance) -> SlotConfig {
    let (c, s) = p.get_states();
    SlotConfig { uid: p.uid, entry: p.entry.clone(), bypass: p.flags.bypass.load(Ordering::Relaxed), comp: b64(&c), ctrl: b64(&s), mix: p.mix() }
}

impl Chain {
    fn new(id: u64) -> Chain {
        Chain {
            id,
            plugins: Vec::new(),
            controls: Arc::new(RackControls::default()),
            missing: Vec::new(),
            aside: Vec::new(),
            latency: 0,
            delays: [0; MAX_OUTS],
            sent: None,
        }
    }
}

/// Pourquoi l'audio ne tourne pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioOff {
    /// La carte ne répond plus : de nouveaux essais sont prévus.
    Retrying,
    ByUser,
    NotStarted,
}

pub struct Rack {
    pub engine: Engine,
    pub chains: Vec<Chain>,
    pub session: Session,
    pub log: Vec<(Instant, String)>,
    /// Dernier geste qui a échoué, tant qu'il est à l'écran.
    pub failure: Option<Failure>,
    /// Événements datés (heure, message), aussi écrits dans journal.txt.
    pub journal: std::collections::VecDeque<(String, String)>,
    /// Coupures audio déjà notées dans le journal.
    cuts_logged: u32,
    last_cuts_note: Instant,
    /// Plugins retirés dont le slot audio n'est pas encore revenu.
    zombies: Vec<PluginInstance>,
    last_restart_try: Option<Instant>,
    /// L'utilisateur a arrêté l'audio lui-même (jusqu'au prochain démarrage).
    stopped: bool,
    retry_delay: Duration,
    last_autosave: Instant,
    /// Dernier réglage touché dans une fenêtre de plugin : on sauve quand ça ne bouge plus.
    last_edit: Instant,
    dirty: bool,
    /// La dernière sauvegarde a échoué (déjà dit à l'utilisateur).
    save_failed: bool,
    /// Le son doit démarrer dès que la session sera chargée.
    pub audio_wanted: bool,
    /// Un plugin a planté pendant cette séance.
    pub had_crash: bool,
    /// Plugins de la session encore à recharger (rechargement progressif au démarrage), avec leur rack.
    restore_queue: std::collections::VecDeque<(u64, SlotConfig)>,
    pub restore_total: usize,
    /// Micros Windows installés sur cet ordinateur (sorties pour Discord, OBS, jeux).
    pub micros: Vec<MicroLive>,
    /// Tranches de sortie au dernier passage (voir `sync_outputs`).
    strips: Vec<OutPair>,
    /// Fichier du projet ouvert (voir `rack/projets.rs`).
    pub projet: projets::EtatProjet,
    /// Un autre projet a été ouvert depuis le lancement.
    projet_change: bool,
    /// Gestes à annuler et à rétablir (voir `rack/retour.rs`).
    retour: retour::Retour,
}

/// Un Micro Windows installé et son lien avec le moteur.
pub struct MicroLive {
    pub info: Micro,
    pub lien: Option<Arc<Lien>>,
    /// Alimenté par le thread audio.
    pub branche: bool,
    pub erreur: Option<String>,
    /// Une appli est en train de l'écouter.
    pub ecoute: bool,
    vu: (u64, Instant),
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -60.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// « 1 rack vide ajouté », « 3 racks vides ajoutés ».
fn compte(n: usize, un: &str, des: &str) -> String {
    format!("{n} {}", if n > 1 { des } else { un })
}

/// La même phrase, au milieu d'une autre.
fn minuscule(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// Cette commande vise-t-elle ce rack, ou un de ses plugins ?
fn of_rack(t: Target, id: u64, uids: &[u64]) -> bool {
    match t {
        Target::Bypass(u) => uids.contains(&u),
        Target::RackOn(r) | Target::RackMute(r) | Target::RackSolo(r) => r == id,
        _ => false,
    }
}

fn plural(n: usize) -> &'static str {
    if n > 1 {
        "s"
    } else {
        ""
    }
}

/// Un échec, montré jusqu'à ce qu'on le ferme ou qu'il soit réglé.
pub struct Failure {
    pub text: String,
    pub cure: Option<Cure>,
    /// Un avertissement : rien n'a échoué, mais c'est à régler avant de jouer.
    pub soft: bool,
    /// Autres échecs arrivés avant, à lire dans le journal.
    pub more: usize,
}

/// Où se règle un échec.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cure {
    Audio,
    Midi,
    Outputs,
    Projects,
    /// Rien à régler d'un clic : le journal dit tout.
    Journal,
}

/// Faut-il recharger l'état d'un plugin pour qu'il corresponde à la scène ?
/// Un état vide dans la scène ne change rien (le plugin ne l'a pas fourni à la capture).
pub fn needs_reload(scene_comp: &[u8], scene_ctrl: &[u8], cur_comp: &[u8], cur_ctrl: &[u8]) -> bool {
    (!scene_comp.is_empty() && scene_comp != cur_comp) || (!scene_ctrl.is_empty() && scene_ctrl != cur_ctrl)
}

/// Retards d'alignement : chaque sortie de rack est retardée pour arriver en même temps
/// que le rack le plus lent branché sur les mêmes canaux. `lat[k]` : latence du rack k.
pub fn alignment(lat: &[u32], outs: &[&[OutPair]], align: bool) -> Vec<[u32; MAX_OUTS]> {
    let mut slowest: std::collections::HashMap<usize, u32> = Default::default();
    for (k, o) in outs.iter().enumerate() {
        for p in o.iter() {
            for c in [p.l, p.r] {
                let e = slowest.entry(c).or_default();
                *e = (*e).max(lat[k]);
            }
        }
    }
    outs.iter()
        .enumerate()
        .map(|(k, o)| {
            let mut d = [0u32; MAX_OUTS];
            if align {
                for (j, p) in o.iter().take(MAX_OUTS).enumerate() {
                    let target = slowest[&p.l].max(slowest[&p.r]);
                    d[j] = (target - lat[k]).min(MAX_DELAY as u32);
                }
            }
            d
        })
        .collect()
}

/// Nom lisible d'une paire de canaux (« 3-4 », ou « 5 » en mono).
pub fn pair_label(l: usize, r: usize) -> String {
    if l == crate::session::NO_INPUT || r == crate::session::NO_INPUT {
        "—".to_string()
    } else if l == r {
        format!("{}", l + 1)
    } else {
        format!("{}-{}", l + 1, r + 1)
    }
}

/// Une place de la chaîne, dans l'ordre affiché : un plugin chargé (rang dans `plugins`), ou un
/// plugin introuvable sur cet ordinateur (rang dans `missing`), dont la place est gardée.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Plugin(usize),
    Missing(usize),
}

impl Chain {
    /// Toute la chaîne, dans l'ordre affiché et enregistré.
    pub fn places(&self) -> Vec<Place> {
        let mut v: Vec<Place> = (0..self.plugins.len()).map(Place::Plugin).collect();
        for (j, (at, _)) in self.missing.iter().enumerate() {
            v.insert((*at).min(v.len()), Place::Missing(j));
        }
        v
    }

    pub fn uid_at(&self, p: Place) -> u64 {
        match p {
            Place::Plugin(i) => self.plugins[i].uid,
            Place::Missing(j) => self.missing[j].1.uid,
        }
    }

    /// Réglages gardés d'un plugin introuvable.
    pub fn missing(&self, j: usize) -> &SlotConfig {
        &self.missing[j].1
    }

    /// Toute la chaîne telle qu'elle s'enregistre, réglages compris.
    fn slots(&self) -> Vec<SlotConfig> {
        let mut v: Vec<SlotConfig> = self.plugins.iter().map(slot_of).collect();
        for (at, m) in &self.missing {
            v.insert((*at).min(v.len()), m.clone());
        }
        v
    }

    /// Son fichier est sur cet ordinateur, mais Rack Live ne l'a pas chargé cette fois.
    pub fn is_aside(&self, uid: u64) -> bool {
        self.aside.contains(&uid)
    }

    /// Nouvel ordre : chaque place actuelle une fois et une seule.
    fn reorder(&mut self, order: &[Place]) {
        let mut plugins: Vec<Option<PluginInstance>> = std::mem::take(&mut self.plugins).into_iter().map(Some).collect();
        let mut missing: Vec<Option<SlotConfig>> = std::mem::take(&mut self.missing).into_iter().map(|(_, m)| Some(m)).collect();
        for (at, p) in order.iter().enumerate() {
            match *p {
                Place::Plugin(i) => self.plugins.extend(plugins[i].take()),
                Place::Missing(j) => self.missing.extend(missing[j].take().map(|m| (at, m))),
            }
        }
        debug_assert!(plugins.iter().all(Option::is_none) && missing.iter().all(Option::is_none), "un plugin perdu en route");
    }
}

impl Rack {
    pub fn new(session: Session) -> Rack {
        let mut r = Rack {
            engine: Engine::new(),
            chains: Vec::new(),
            session,
            log: Vec::new(),
            failure: None,
            journal: Default::default(),
            cuts_logged: 0,
            last_cuts_note: Instant::now(),
            zombies: Vec::new(),
            last_restart_try: None,
            stopped: false,
            retry_delay: Duration::from_secs(3),
            last_autosave: Instant::now(),
            last_edit: Instant::now(),
            dirty: false,
            save_failed: false,
            audio_wanted: false,
            had_crash: false,
            restore_queue: Default::default(),
            restore_total: 0,
            micros: Vec::new(),
            strips: Vec::new(),
            projet: Default::default(),
            projet_change: false,
            retour: Default::default(),
        };
        r.preparer();
        r.relire_micros();
        // Projet neuf, ou travail pas encore dans son fichier : à enregistrer dès le chargement fini.
        r.dirty = !r.projet_a_jour();
        r.projet.enregistre = r.session.projet.as_ref().filter(|p| p.confirmee.is_some()).map(|p| crate::projet::instant(p.ecrit_le));
        r
    }

    /// Met la session en ordre et prépare un rack vide de plugins pour chacun des siens.
    fn preparer(&mut self) {
        let s = &mut self.session;
        s.adopt_single_chain();
        s.fill_base_racks();
        s.dedup_bindings();
        s.current_rack = s.current_rack.min(s.racks.len() - 1);
        self.chains = s.racks.iter().map(|r| Chain::new(r.id)).collect();
        self.strips = self.session.strips();
        for k in 0..self.chains.len() {
            self.apply_rack_controls(k);
        }
    }

    /// Message affiché en bas de l'écran et noté dans le journal.
    pub fn info(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        let (date, time) = crate::journal::now();
        crate::journal::append(&date, &time, &m);
        self.journal.push_back((time, m.clone()));
        if self.journal.len() > 500 {
            self.journal.pop_front();
        }
        self.status(m);
    }

    /// Un geste a échoué : dit en rouge en bas de l'écran, jusqu'à ce qu'on l'ait lu.
    pub fn fail(&mut self, msg: impl Into<String>) {
        self.failed(None, msg.into(), false);
    }

    /// Un échec qui se règle dans une page : son bouton y mène.
    pub fn fail_at(&mut self, cure: Cure, msg: impl Into<String>) {
        self.failed(Some(cure), msg.into(), false);
    }

    /// Rien n'a échoué, mais c'est à régler avant de jouer (une pédale que personne n'écoute).
    pub fn warn_at(&mut self, cure: Cure, msg: impl Into<String>) {
        self.failed(Some(cure), msg.into(), true);
    }

    fn failed(&mut self, cure: Option<Cure>, text: String, soft: bool) {
        self.info(text.clone());
        self.failure = Some(match self.failure.take() {
            // Le même : rien de neuf à compter.
            Some(f) if f.text == text => f,
            // Le même avertissement, mis à jour.
            Some(f) if soft && f.soft && f.cure == cure => Failure { text, ..f },
            // Un avertissement ne prend pas la place d'un vrai échec.
            Some(f) if soft && !f.soft => Failure { more: f.more + 1, ..f },
            Some(f) => Failure { text, cure, soft, more: f.more + 1 },
            None => Failure { text, cure, soft, more: 0 },
        });
    }

    /// Ce qui n'allait pas est réglé : l'échec n'a plus rien à dire.
    pub fn cured(&mut self, cure: Cure) {
        if self.failure.as_ref().is_some_and(|f| f.cure == Some(cure)) {
            self.failure = None;
        }
    }

    /// Message passager (progression) : affiché, mais pas noté dans le journal.
    pub fn status(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        log::info!("{m}");
        self.log.push((Instant::now(), m));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    // -----------------------------------------------------------------------
    // Accès
    // -----------------------------------------------------------------------

    /// Rack affiché à l'écran Rack.
    pub fn cur(&self) -> usize {
        self.session.current_rack.min(self.chains.len().saturating_sub(1))
    }

    pub fn all_plugins(&self) -> impl Iterator<Item = &PluginInstance> {
        self.chains.iter().flat_map(|c| c.plugins.iter())
    }

    /// Rack et position d'un plugin.
    pub fn locate(&self, uid: u64) -> Option<(usize, usize)> {
        self.chains.iter().enumerate().find_map(|(k, c)| c.plugins.iter().position(|p| p.uid == uid).map(|i| (k, i)))
    }

    pub fn plugin(&self, uid: u64) -> Option<&PluginInstance> {
        self.locate(uid).map(|(k, i)| &self.chains[k].plugins[i])
    }

    pub fn rack_index(&self, id: u64) -> Option<usize> {
        self.chains.iter().position(|c| c.id == id)
    }

    fn next_uid(&mut self) -> u64 {
        let used: Vec<u64> = self
            .chains
            .iter()
            .flat_map(|c| c.plugins.iter().map(|p| p.uid).chain(c.missing.iter().map(|(_, m)| m.uid)))
            .chain(self.zombies.iter().map(|z| z.uid))
            .collect();
        let mut u = self.session.next_uid.max(1);
        while used.contains(&u) {
            u += 1;
        }
        self.session.next_uid = u + 1;
        u
    }

    /// Recopie gains, ON, coupure et solo du rack `k` vers le thread audio.
    pub fn apply_rack_controls(&mut self, k: usize) {
        let (Some(cfg), Some(ch)) = (self.session.racks.get(k), self.chains.get(k)) else { return };
        let c = &ch.controls;
        let sign = if cfg.invert { -1.0 } else { 1.0 };
        c.in_gain.store((sign * db_to_gain(cfg.in_gain_db)).to_bits(), Ordering::Relaxed);
        for (j, o) in cfg.outs.iter().enumerate().take(MAX_OUTS) {
            c.send[j].store(db_to_gain(cfg.out_db(o)).to_bits(), Ordering::Relaxed);
        }
        c.out_gain.store(db_to_gain(cfg.out_gain_db).to_bits(), Ordering::Relaxed);
        c.on.store(cfg.on, Ordering::Relaxed);
        c.mute.store(cfg.mute, Ordering::Relaxed);
        c.solo.store(cfg.solo, Ordering::Relaxed);
    }

    fn route_of(&self, k: usize) -> Route {
        let cfg = &self.session.racks[k];
        let outs: Vec<(usize, usize)> = cfg.outs.iter().map(|o| (o.l, o.r)).collect();
        Route::new(cfg.in_l, cfg.in_r, &outs)
    }

    /// Canaux d'entrée et de sortie demandés par l'ensemble des racks.
    fn channels_needed(&self) -> (usize, usize) {
        let need_in = self.session.racks.iter().filter(|r| r.has_input()).map(|r| r.in_l.max(r.in_r) + 1).max().unwrap_or(1);
        let need_out = self.session.racks.iter().flat_map(|r| r.outs.iter().filter(|o| o.micro_place().is_none()).map(|o| o.l.max(o.r) + 1)).max().unwrap_or(2);
        (need_in, need_out.max(2))
    }

    /// Le moteur en marche a-t-il ouvert assez de canaux pour ce rack ?
    fn fits_running(&self, k: usize) -> bool {
        let Some(n) = &self.engine.running else { return true };
        let cfg = &self.session.racks[k];
        let in_ok = n.in_device.is_none() || !cfg.has_input() || cfg.in_l.max(cfg.in_r) < n.in_channels as usize;
        let out_ok = cfg.outs.iter().all(|o| o.micro_place().is_some() || o.l.max(o.r) < n.out_channels as usize);
        in_ok && out_ok
    }

    // -----------------------------------------------------------------------
    // Session
    // -----------------------------------------------------------------------

    /// Prépare le rechargement des chaînes enregistrées (un plugin par appel de `restore_step`).
    pub fn begin_restore(&mut self) {
        self.apply_outputs();
        self.restore_queue = self.session.racks.iter().flat_map(|r| r.slots.iter().map(move |s| (r.id, s.clone()))).collect();
        self.restore_total = self.restore_queue.len();
    }

    pub fn is_restoring(&self) -> bool {
        !self.restore_queue.is_empty()
    }

    /// Garde un plugin dans la session, à sa place, sans le charger.
    pub fn set_aside(&mut self, k: usize, sc: SlotConfig) {
        let ch = &mut self.chains[k];
        if sc.entry.path.exists() {
            ch.aside.push(sc.uid);
        }
        ch.missing.push((ch.plugins.len() + ch.missing.len(), sc));
    }

    /// Recharge le plugin suivant. Renvoie le nombre restant.
    pub fn restore_step(&mut self) -> usize {
        if let Some((rack_id, sc)) = self.restore_queue.pop_front() {
            // Rack retiré pendant le chargement : ses plugins partent avec lui.
            let rack = self.rack_index(rack_id);
            // Les identifiants de la séance interrompue sont ceux de son projet, pas d'un autre.
            let uid = if self.projet_change { u64::MAX } else { sc.uid };
            let aside = crate::gardien::previous().is_some_and(|r| r.sets_aside(uid, &sc.entry.path));
            crate::gardien::update(|d| d.plugin = Some(sc.uid));
            let absent = sc.entry.path.as_os_str().is_empty();
            let load = || if absent { Err(anyhow!("absent de cet ordinateur")) } else { PluginInstance::load(&sc.entry, sc.uid) };
            let loaded = rack.map(|k| (k, if aside { None } else { Some(load()) }));
            match loaded {
                None => {}
                Some((k, None)) => {
                    self.info(format!("{} mis de côté pour cette fois : il reviendra au prochain lancement", sc.entry.name));
                    self.set_aside(k, sc);
                }
                Some((k, Some(Ok(inst)))) => {
                    inst.flags.bypass.store(sc.bypass, Ordering::Relaxed);
                    inst.set_mix(sc.mix);
                    inst.set_states(&unb64(&sc.comp), &unb64(&sc.ctrl));
                    self.chains[k].plugins.push(inst);
                }
                Some((k, Some(Err(_)))) if absent => {
                    self.info(format!("{} absent de cet ordinateur : sa place et ses réglages sont gardés", sc.entry.name));
                    self.set_aside(k, sc);
                }
                Some((k, Some(Err(e)))) => {
                    self.info(format!("{} ne s'ouvre pas : {}. Sa place et ses réglages sont gardés", sc.entry.name, minuscule(&crate::vst::scan::plain_reason(&format!("{e:#}")))));
                    self.set_aside(k, sc);
                }
            }
            crate::gardien::update(|d| d.plugin = None);
            if self.restore_queue.is_empty() {
                let max_uid = self
                    .chains
                    .iter()
                    .flat_map(|c| c.plugins.iter().map(|p| p.uid).chain(c.missing.iter().map(|(_, m)| m.uid)))
                    .max();
                self.session.next_uid = self.session.next_uid.max(max_uid.map_or(1, |u| u + 1));
            }
        }
        self.restore_queue.len()
    }

    /// Recharge toutes les chaînes d'un coup (tests).
    #[cfg(test)]
    pub fn restore(&mut self) {
        self.begin_restore();
        while self.restore_step() > 0 {}
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Ctrl+S : enregistre tout de suite, et le dit.
    pub fn save_now(&mut self) {
        self.save();
        if !self.dirty && !self.is_restoring() {
            self.info(format!("« {} » enregistré", self.nom_projet()));
        }
    }

    pub fn save(&mut self) {
        if self.is_restoring() {
            // Session pas encore entièrement rechargée : on n'écrase rien.
            return;
        }
        for (k, ch) in self.chains.iter_mut().enumerate() {
            self.session.racks[k].slots = ch.slots();
            ch.plugins.iter_mut().for_each(|p| p.moved = false);
        }
        self.session.slots.clear();
        self.etablir_projet();
        // Échec (disque plein…) : l'ancienne session reste, et on réessaie toutes les 5 secondes.
        let failed = session::write_json(&session::session_path(), &self.session).err();
        self.dirty = failed.is_some();
        match (failed, self.save_failed) {
            (Some(e), false) => self.fail(format!("Échec de la sauvegarde : {e:#}. Rack Live réessaie")),
            (None, true) => self.info("Sauvegarde rétablie"),
            _ => {}
        }
        self.save_failed = self.dirty;
        self.last_autosave = Instant::now();
        self.suivre_projet();
    }

    // -----------------------------------------------------------------------
    // Audio
    // -----------------------------------------------------------------------

    pub fn start_audio(&mut self) -> Result<()> {
        self.stop_audio();
        self.stopped = false;
        let settings = self.session.audio.clone();
        // Si le pilote refuse la taille de tampon demandée, on réessaie avec la sienne.
        let mut attempts = vec![settings.clone()];
        if settings.buffer != 0 {
            attempts.push(AudioSettings { buffer: 0, ..settings.clone() });
        }
        let mut last_err = anyhow!("aucun essai");
        // Tous les canaux de la carte ; si le pilote ne veut pas, seulement ceux des racks.
        for few in [false, true] {
            if few && !self.engine.extra_channels {
                break;
            }
            self.engine.few_channels = few;
            for (k, s) in attempts.iter().enumerate() {
                match self.try_start(s) {
                    Ok(()) => {
                        if few {
                            self.info("Le pilote a refusé d'ouvrir tous ses canaux : seuls ceux des racks sont ouverts");
                        }
                        if k > 0 {
                            self.info("Le pilote a refusé la taille de buffer demandée : buffer automatique utilisé");
                        }
                        return Ok(());
                    }
                    Err(e) => last_err = e,
                }
            }
        }
        Err(last_err)
    }

    fn try_start(&mut self, settings: &AudioSettings) -> Result<()> {
        let (need_in, need_out) = self.channels_needed();
        let neg = self.engine.negotiate(settings, need_in, need_out)?;
        for note in neg.notes.clone() {
            self.info(note);
        }
        let mut dsps = Vec::new();
        let mut errors = Vec::new();
        for k in 0..self.chains.len() {
            let route = self.route_of(k);
            let ch = &mut self.chains[k];
            let mut slots: Vec<Box<AudioSlot>> = Vec::new();
            for p in ch.plugins.iter_mut().take(MAX_CHAIN) {
                match p.activate(neg.sample_rate as f64, neg.max_block) {
                    Ok(s) => slots.push(Box::new(s)),
                    Err(e) => errors.push(format!("{} : {e:#}", p.entry.name)),
                }
            }
            ch.sent = None;
            dsps.push(RackDsp::new(ch.id, ch.controls.clone(), route, slots, neg.max_block));
        }
        for e in errors {
            self.fail(format!("Plugin non activé : {e}"));
        }
        let desc = format!(
            "Audio démarré : {} vers {} · {} Hz · buffer {}",
            neg.in_device.clone().unwrap_or_else(|| "(pas d'entrée)".into()),
            neg.out_device,
            neg.sample_rate,
            match neg.buffer {
                cpal::BufferSize::Fixed(b) => b.to_string(),
                cpal::BufferSize::Default => "auto".into(),
            }
        );
        let brut = self
            .micros
            .iter()
            .find(|m| m.info.etat == EtatMicro::Pret && neg.in_endpoint.as_deref() == Some(&m.info.id))
            .and_then(|m| m.lien.clone());
        if brut.is_some() {
            self.info("Cette entrée porte aussi une sortie Windows : Rack Live y lit le micro brut");
        }
        let micros = self.ouvrir_micros(neg.sample_rate);
        if let Err(e) = self.engine.start(neg, settings, dsps, micros, brut) {
            self.micros.iter_mut().for_each(|m| m.branche = false);
            for ch in self.chains.iter_mut() {
                for p in ch.plugins.iter_mut() {
                    p.deactivate();
                }
            }
            return Err(e);
        }
        for k in 0..self.chains.len() {
            self.send_order(k);
        }
        self.update_alignment();
        self.info(desc);
        Ok(())
    }

    /// Pourquoi rien ne sort, si l'audio ne tourne pas (bandeau rouge). Rien pendant le chargement.
    pub fn audio_off(&self) -> Option<AudioOff> {
        if self.engine.is_running() || self.audio_wanted {
            None
        } else if self.last_restart_try.is_some() {
            Some(AudioOff::Retrying)
        } else if self.stopped {
            Some(AudioOff::ByUser)
        } else {
            Some(AudioOff::NotStarted)
        }
    }

    /// Arrêt demandé par l'utilisateur : plus aucun redémarrage automatique.
    pub fn stop_by_user(&mut self) {
        self.session.audio.autostart = false;
        self.last_restart_try = None;
        self.stopped = true;
        self.stop_audio();
    }

    pub fn stop_audio(&mut self) {
        let was = self.engine.is_running();
        self.engine.stop();
        self.micros.iter_mut().for_each(|m| m.branche = false);
        for ch in self.chains.iter_mut() {
            for p in ch.plugins.iter_mut() {
                p.deactivate();
            }
        }
        // Une fois le moteur arrêté, plus aucun slot n'est utilisé.
        self.zombies.clear();
        if was {
            self.info("Audio arrêté");
        }
    }

    // -----------------------------------------------------------------------
    // Micros Windows
    // -----------------------------------------------------------------------

    /// Relit les Micros Windows installés et branche ceux qui viennent d'apparaître.
    pub fn relire_micros(&mut self) {
        let mut avant = std::mem::take(&mut self.micros);
        self.micros = gaudio_micro::installation::micros()
            .into_iter()
            .map(|info| {
                // Même micro, toujours en état : on garde sa liaison ouverte.
                if let Some(i) = avant.iter().position(|m| m.info.id == info.id && m.lien.is_some() && info.etat == EtatMicro::Pret) {
                    return MicroLive { info, ..avant.swap_remove(i) };
                }
                let (lien, erreur) = match info.etat {
                    EtatMicro::Pret => match Lien::ouvrir(&gaudio_micro::lien::chemin(&info.id)) {
                        Ok(l) => (Some(l), None),
                        Err(e) => (None, Some(format!("liaison illisible : {e}"))),
                    },
                    _ => (None, None),
                };
                MicroLive { info, lien, branche: false, erreur, ecoute: false, vu: (0, Instant::now()) }
            })
            .collect();
        let Some(rate) = self.engine.running.as_ref().map(|n| n.sample_rate) else { return };
        for m in avant.iter().filter(|m| m.branche) {
            let _ = self.engine.send(Command::Micro(m.info.place, None));
        }
        for (k, e) in self.ouvrir_micros(rate).into_iter().enumerate() {
            if e.is_some() && self.engine.send(Command::Micro(k, e)).is_err() {
                self.micros.iter_mut().filter(|m| m.info.place == k).for_each(|m| m.branche = false);
            }
        }
    }

    /// Lâche la liaison d'un micro qu'on va retirer (sinon son fichier resterait pris).
    /// Si le retrait est refusé, `relire_micros` la rouvre.
    pub fn liberer_micro(&mut self, id: &str) {
        let Some(m) = self.micros.iter_mut().find(|m| m.info.id == id) else { return };
        m.lien = None;
        if std::mem::take(&mut m.branche) {
            let place = m.info.place;
            let _ = self.engine.send(Command::Micro(place, None));
        }
    }

    /// Prépare l'envoi vers chaque Micro Windows pas encore branché.
    fn ouvrir_micros(&mut self, rate: u32) -> Micros {
        let mut v = Micros::default();
        for m in self.micros.iter_mut().filter(|m| !m.branche) {
            let Some(l) = &m.lien else { continue };
            match Emetteur::exclusif(l.clone(), rate) {
                Ok(e) => {
                    v[m.info.place] = Some(Box::new(e));
                    m.branche = true;
                    m.erreur = None;
                }
                Err(e) => m.erreur = Some(e.to_string()),
            }
        }
        v
    }

    /// Nom d'une sortie de rack : « 3-4 » pour la carte, le nom du micro sinon.
    pub fn out_label(&self, o: &OutPair) -> String {
        match o.micro_place() {
            None => pair_label(o.l, o.r),
            // « Sortie Windows » tout court ; numérotée s'il y en a plusieurs.
            Some(k) => {
                let mut places: Vec<usize> = self.micros.iter().map(|m| m.info.place).collect();
                places.sort_unstable();
                match places.iter().position(|p| *p == k) {
                    Some(_) if places.len() == 1 => "Sortie Windows".into(),
                    Some(i) => format!("Sortie Windows {}", i + 1),
                    None => "Sortie Windows absente".into(),
                }
            }
        }
    }

    /// Envoie aussi le rack `k` vers le Micro Windows `place`.
    pub fn send_rack_to_micro(&mut self, k: usize, place: usize) {
        let Some(cfg) = self.session.racks.get(k) else { return };
        let o = OutPair::micro(place);
        if !cfg.outs.contains(&o) && cfg.outs.len() < MAX_OUTS {
            let (input, mut outs) = ((cfg.in_l, cfg.in_r), cfg.outs.clone());
            outs.push(o);
            self.set_rack_route(k, input, outs);
        }
    }

    pub fn set_audio_settings(&mut self, s: AudioSettings) -> Result<()> {
        self.session.audio = s;
        self.mark_dirty();
        self.start_audio()
    }

    /// Combien de commandes MIDI visent ce rack ou ses plugins : elles partent avec lui.
    pub fn midi_of_rack(&self, k: usize) -> usize {
        let (Some(ch), Some(cfg)) = (self.chains.get(k), self.session.racks.get(k)) else { return 0 };
        let uids: Vec<u64> = ch.places().iter().map(|p| ch.uid_at(*p)).collect();
        self.session.midi_bindings.iter().filter(|b| of_rack(b.target, cfg.id, &uids)).count()
    }

    fn send_order(&mut self, k: usize) {
        let ch = &self.chains[k];
        let mut arr = [0u64; MAX_CHAIN];
        let n = ch.plugins.len().min(MAX_CHAIN);
        for (i, p) in ch.plugins.iter().take(n).enumerate() {
            arr[i] = p.uid;
        }
        let id = ch.id;
        let _ = self.engine.send(Command::Order(id, arr, n));
    }

    /// Retire un slot du thread audio et attend qu'il revienne.
    fn pull_from_audio(&mut self, uid: u64) -> bool {
        if !self.engine.is_running() {
            return true;
        }
        if self.engine.send(Command::Remove(uid)).is_err() {
            return false;
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(1000) {
            let (g, _) = self.engine.collect_garbage();
            let uids: Vec<u64> = g.iter().map(|s| s.uid).collect();
            drop(g);
            self.zombies.retain(|z| z.uid == uid || !uids.contains(&z.uid));
            if uids.contains(&uid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    /// Recalcule la latence de chaque rack et les retards d'alignement ; envoie ceux qui ont changé.
    fn update_alignment(&mut self) {
        self.sync_outputs();
        let lat: Vec<u32> = self
            .chains
            .iter()
            .zip(&self.session.racks)
            .map(|(ch, cfg)| {
                if !cfg.on {
                    return 0;
                }
                ch.plugins
                    .iter()
                    .filter(|p| !p.flags.bypass.load(Ordering::Relaxed) && !p.flags.faulted.load(Ordering::Relaxed))
                    .map(|p| p.latency)
                    .sum()
            })
            .collect();
        let outs: Vec<&[OutPair]> = self.session.racks.iter().map(|r| r.outs.as_slice()).collect();
        let delays = alignment(&lat, &outs, self.session.align_outputs);
        let running = self.engine.is_running();
        for (k, d) in delays.into_iter().enumerate() {
            self.chains[k].latency = lat[k];
            self.chains[k].delays = d;
            if running && self.chains[k].sent != Some(d) {
                let id = self.chains[k].id;
                if self.engine.send(Command::Delays(id, d)).is_ok() {
                    self.chains[k].sent = Some(d);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Racks
    // -----------------------------------------------------------------------

    pub fn set_current(&mut self, k: usize) {
        if k < self.chains.len() && k != self.session.current_rack {
            self.session.current_rack = k;
            self.mark_dirty();
        }
    }

    /// Prépare un rack : première entrée libre, mêmes sorties que le rack affiché, allumé.
    /// Le premier rack vide de base sert d'abord ; sans rack vide, un rack est ajouté en fin de liste.
    pub fn add_rack(&mut self) -> Result<usize> {
        let used: Vec<usize> = self.session.racks.iter().filter(|r| r.has_input()).flat_map(|r| [r.in_l, r.in_r]).collect();
        let max_in = self.engine.running.as_ref().filter(|r| r.in_device.is_some()).map(|r| r.in_channels as usize).unwrap_or(usize::MAX).max(1);
        let free = (0..max_in.min(64)).find(|c| !used.contains(c)).unwrap_or(0);
        let outs = self.session.racks.get(self.cur()).map(|r| r.outs.clone()).unwrap_or_else(|| vec![OutPair { l: 0, r: 1 }]);
        if let Some(k) = (0..self.chains.len()).find(|k| self.is_empty_rack(*k)) {
            self.session.current_rack = k;
            let step = self.route_step(k);
            self.remember("Rack ajouté", step);
            self.set_rack_route(k, (free, free), outs);
            return Ok(k);
        }
        if self.chains.len() >= MAX_RACKS {
            return Err(anyhow!("{MAX_RACKS} racks au plus"));
        }
        let id = self.session.racks.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let mut n = self.chains.len() + 1;
        while self.session.racks.iter().any(|r| r.name == format!("Rack {n}")) {
            n += 1;
        }
        let color = self.chains.len() % RACK_COLORS;
        let cfg = RackConfig::new(id, format!("Rack {n}"), color, (free, free), outs);
        let k = self.insert_rack(cfg, Vec::new());
        self.remember("Rack ajouté", Step::RemoveRack(id));
        Ok(k)
    }

    /// Range un rack (avec ses plugins déjà chargés) en fin de liste et le branche dans le moteur.
    fn insert_rack(&mut self, cfg: RackConfig, plugins: Vec<PluginInstance>) -> usize {
        self.insert_rack_with(cfg, plugins, true)
    }

    /// Rack vide : ni entrée, ni plugin (chargé, introuvable ou encore à charger).
    pub fn is_empty_rack(&self, k: usize) -> bool {
        let ch = &self.chains[k];
        self.session.racks[k].is_unused() && ch.plugins.is_empty() && ch.missing.is_empty()
    }

    /// Nombre de racks du projet (Réglages) : ajoute des racks vides, ou retire des racks vides en
    /// partant de la fin (jamais un rack qui a un plugin ou une entrée). Renvoie le nombre de racks.
    pub fn set_base_racks(&mut self, n: usize) -> usize {
        let n = n.clamp(1, MAX_RACKS);
        self.session.base_racks = n;
        let cur = self.chains[self.cur()].id;
        let before = self.chains.len();
        self.quiet_steps(true);
        let mut added = 0;
        while self.chains.len() < n {
            let cfg = self.session.empty_rack();
            self.insert_rack_with(cfg, Vec::new(), false);
            added += 1;
        }
        let mut removed = 0;
        while self.chains.len() > n {
            let Some(k) = (0..self.chains.len()).rfind(|k| self.is_empty_rack(*k)) else { break };
            if self.remove_rack(k).is_err() {
                break;
            }
            removed += 1;
        }
        // Le rack choisi le reste ; s'il était vide et retiré, le dernier de la liste.
        self.session.current_rack = self.rack_index(cur).unwrap_or(self.chains.len() - 1);
        let total = self.chains.len();
        self.quiet_steps(false);
        if total != before {
            self.remember("Nombre de racks", Step::Racks(before));
        }
        if added > 0 {
            self.info(format!("{} : {total} racks", compte(added, "rack vide ajouté", "racks vides ajoutés")));
        } else if removed > 0 && total > n {
            self.info(format!("{} : {total} racks gardés, ils servent", compte(removed, "rack vide retiré", "racks vides retirés")));
        } else if removed > 0 {
            self.info(format!("{} : {total} rack{}", compte(removed, "rack vide retiré", "racks vides retirés"), if total > 1 { "s" } else { "" }));
        } else if total > n {
            self.info(format!("{total} racks gardés : ils servent (un plugin ou une entrée)"));
        }
        self.mark_dirty();
        self.save();
        total
    }

    fn insert_rack_with(&mut self, cfg: RackConfig, mut plugins: Vec<PluginInstance>, select: bool) -> usize {
        let mut ch = Chain::new(cfg.id);
        self.session.racks.push(cfg);
        let k = self.session.racks.len() - 1;
        if let Some(n) = self.engine.running.clone() {
            let mut slots = Vec::new();
            for p in plugins.iter_mut() {
                match p.activate(n.sample_rate as f64, n.max_block) {
                    Ok(s) => slots.push(Box::new(s)),
                    Err(e) => self.fail(format!("{} ne démarre pas : {e:#}", p.entry.name)),
                }
            }
            let dsp = RackDsp::new(ch.id, ch.controls.clone(), self.route_of(k), slots, n.max_block);
            if self.engine.send(Command::AddRack(dsp)).is_err() {
                self.info("Le moteur audio est saturé : rack ajouté, il sonnera au prochain démarrage");
            }
        }
        ch.plugins = plugins;
        self.chains.push(ch);
        self.apply_rack_controls(k);
        let order_needed = !self.chains[k].plugins.is_empty();
        if order_needed {
            self.send_order(k);
        }
        if !self.fits_running(k) {
            self.restart_for_channels();
        }
        self.update_alignment();
        if select {
            self.show_new_rack(k);
        }
        k
    }

    fn show_new_rack(&mut self, k: usize) {
        self.session.current_rack = k;
        self.info(format!("{} ajouté", self.session.racks[k].name));
        self.mark_dirty();
        self.save();
    }

    /// Copie d'un rack : mêmes branchements, mêmes plugins avec les mêmes réglages.
    pub fn duplicate_rack(&mut self, k: usize) -> Result<usize> {
        if k >= self.chains.len() {
            return Err(anyhow!("rack inconnu"));
        }
        if self.chains.len() >= MAX_RACKS {
            return Err(anyhow!("{MAX_RACKS} racks au plus"));
        }
        let mut cfg = self.session.racks[k].clone();
        cfg.id = self.session.racks.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        cfg.name = format!("{} (copie)", cfg.name);
        cfg.color = (cfg.color + 1) % RACK_COLORS;
        cfg.slots.clear();
        cfg.solo = false;
        let sources: Vec<(ClassEntry, Vec<u8>, Vec<u8>, bool, f32)> = self.chains[k]
            .plugins
            .iter()
            .map(|p| {
                let (c, s) = p.get_states();
                (p.entry.clone(), c, s, p.flags.bypass.load(Ordering::Relaxed), p.mix())
            })
            .collect();
        let mut plugins = Vec::new();
        for (entry, c, s, bypass, mix) in sources {
            let uid = self.next_uid();
            match PluginInstance::load(&entry, uid) {
                Ok(inst) => {
                    inst.set_states(&c, &s);
                    inst.flags.bypass.store(bypass, Ordering::Relaxed);
                    inst.set_mix(mix);
                    plugins.push(inst);
                }
                Err(e) => self.fail(format!("{} non dupliqué : {e:#}", entry.name)),
            }
        }
        // Les introuvables suivent, à leur place, sous un nouvel identifiant.
        let mut missing = self.chains[k].missing.clone();
        let mut aside = Vec::new();
        for (_, m) in missing.iter_mut() {
            let uid = self.next_uid();
            if self.chains[k].is_aside(m.uid) {
                aside.push(uid);
            }
            m.uid = uid;
        }
        let c = self.insert_rack_with(cfg, plugins, false);
        self.chains[c].missing = missing;
        self.chains[c].aside = aside;
        self.show_new_rack(c);
        let (id, label) = (self.chains[c].id, format!("Rack « {} » dupliqué", self.session.racks[k].name));
        self.remember(label, Step::RemoveRack(id));
        Ok(c)
    }

    /// Retire un rack et ses plugins. Le dernier rack ne se retire pas.
    pub fn remove_rack(&mut self, k: usize) -> Result<()> {
        if self.chains.len() <= 1 {
            return Err(anyhow!("il faut garder au moins un rack"));
        }
        if k >= self.chains.len() {
            return Err(anyhow!("rack inconnu"));
        }
        let id = self.chains[k].id;
        let step = {
            let ch = &self.chains[k];
            let mut cfg = Box::new(self.session.racks[k].clone());
            cfg.slots = ch.slots();
            let uids: Vec<u64> = cfg.slots.iter().map(|s| s.uid).collect();
            let left = ch.missing.iter().map(|(_, m)| m.uid).collect();
            Step::PutRack { at: k, cfg, left, base: self.session.base_racks, kept: self.kept_of(&uids, Some(id)) }
        };
        for p in self.chains[k].plugins.iter_mut() {
            p.editor = None;
        }
        // Le thread audio rend le rack entier (avec ses slots) avant qu'on libère les plugins.
        let mut back = !self.engine.is_running();
        if !back && self.engine.send(Command::RemoveRack(id)).is_ok() {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_millis(1000) {
                let (slots, racks) = self.engine.collect_garbage();
                drop(slots);
                if racks.contains(&id) {
                    back = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let mut ch = self.chains.remove(k);
        let cfg = self.session.racks.remove(k);
        let uids: Vec<u64> = ch.places().iter().map(|p| ch.uid_at(*p)).collect();
        if back {
            for p in ch.plugins.iter_mut() {
                p.deactivate();
            }
        } else {
            // Pas encore rendu par le thread audio : gardé de côté, coupé.
            ch.controls.mute.store(true, Ordering::Relaxed);
            self.zombies.append(&mut ch.plugins);
        }
        drop(ch);
        self.session.recall_safe.retain(|u| !uids.contains(u));
        self.session.midi_bindings.retain(|b| !of_rack(b.target, id, &uids));
        if self.session.current_rack >= k && self.session.current_rack > 0 {
            self.session.current_rack -= 1;
        }
        // Un rack retiré ne revient pas à la prochaine ouverture : huit racks, c'est le départ, pas un minimum.
        self.session.base_racks = self.session.base_racks.min(self.chains.len());
        self.update_alignment();
        self.info(format!("{} retiré", cfg.name));
        self.remember(format!("Rack « {} » retiré", cfg.name), step);
        self.say_undo();
        self.mark_dirty();
        self.save();
        Ok(())
    }

    pub fn move_rack(&mut self, from: usize, to: usize) {
        let n = self.chains.len();
        if from >= n || to >= n || from == to {
            return;
        }
        let cur_id = self.chains[self.cur()].id;
        let c = self.chains.remove(from);
        self.chains.insert(to, c);
        let r = self.session.racks.remove(from);
        let (rack, label) = (r.id, format!("Rack « {} » déplacé", r.name));
        self.session.racks.insert(to, r);
        self.remember(label, Step::MoveRack { rack, to: from });
        self.session.current_rack = self.rack_index(cur_id).unwrap_or(0);
        self.mark_dirty();
    }

    pub fn rename_rack(&mut self, k: usize, name: &str) {
        let t = name.trim();
        if let (false, Some(r)) = (t.is_empty(), self.session.racks.get(k)) {
            self.write(Words::Rack(r.id), t);
        }
    }

    /// Change les branchements d'un rack. En marche : appliqué sans couper le son, sauf
    /// si un canal n'est pas encore ouvert (la carte est alors rouverte).
    pub fn set_rack_route(&mut self, k: usize, input: (usize, usize), mut outs: Vec<OutPair>) {
        let Some(cfg) = self.session.racks.get_mut(k) else { return };
        // Un rack vide de base (sans entrée, éteint) s'allume quand on lui donne une entrée,
        // et part vers la sortie 1-2 de la carte s'il n'avait pas de sortie.
        let wake = !cfg.has_input() && input.0 != crate::session::NO_INPUT && !cfg.on;
        if wake {
            cfg.on = true;
            if outs.is_empty() {
                outs.push(OutPair { l: 0, r: 1 });
            }
        }
        let name = cfg.name.clone();
        cfg.in_l = input.0;
        cfg.in_r = input.1;
        cfg.set_outs(outs.into_iter().take(MAX_OUTS).collect());
        self.apply_rack_controls(k);
        self.sync_outputs();
        self.mark_dirty();
        if wake {
            self.update_alignment();
            self.info(format!("{name} allumé : il reçoit maintenant l'entrée {}", pair_label(input.0, input.1)));
        }
        if self.engine.is_running() {
            if self.fits_running(k) {
                let id = self.chains[k].id;
                let route = self.route_of(k);
                if self.engine.send(Command::Route(id, route)).is_err() {
                    self.restart_for_channels();
                }
            } else {
                self.restart_for_channels();
            }
        }
        self.update_alignment();
    }

    fn restart_for_channels(&mut self) {
        self.info("Nouveaux canaux de la carte : redémarrage de l'audio");
        if let Err(e) = self.start_audio() {
            self.fail_at(Cure::Audio, format!("Démarrage audio impossible : {}", crate::engine::plain(&e)));
            self.schedule_restart();
        }
    }

    /// Inverse la phase de l'entrée du rack.
    pub fn set_rack_invert(&mut self, k: usize, invert: bool) {
        let Some(cfg) = self.session.racks.get_mut(k) else { return };
        cfg.invert = invert;
        self.apply_rack_controls(k);
        self.mark_dirty();
    }

    /// Après un changement de branchement : les tranches de sortie qui changent de forme gardent
    /// leur volume et leur coupure.
    fn sync_outputs(&mut self) {
        let now = self.session.strips();
        if now != self.strips {
            let before = std::mem::replace(&mut self.strips, now);
            self.session.carry_outputs(&before);
            self.apply_outputs();
        }
    }

    /// Envoie au moteur le volume général et celui de chaque sortie réglée.
    pub fn apply_outputs(&self) {
        let c = &self.engine.controls;
        c.master_db.store(self.session.master_db.to_bits(), Ordering::Relaxed);
        for s in 0..crate::engine::BUS_SLOTS {
            c.bus_db[s].store(0.0f32.to_bits(), Ordering::Relaxed);
            c.bus_mute[s].store(false, Ordering::Relaxed);
        }
        // Seules comptent les sorties utilisées : un ancien réglage de la paire 5-6 n'agit pas sur la 5 en mono.
        for o in self.session.strips().iter().filter_map(|o| o.level(&self.session.outputs)) {
            for ch in [o.l, o.r] {
                if let Some(s) = crate::engine::bus_slot(ch) {
                    c.bus_db[s].store(o.db.to_bits(), Ordering::Relaxed);
                    c.bus_mute[s].store(o.mute, Ordering::Relaxed);
                }
            }
        }
    }

    /// Volume général (maître).
    pub fn set_master_db(&mut self, db: f32) {
        self.session.master_db = db.clamp(-60.0, 12.0);
        self.apply_outputs();
        self.mark_dirty();
    }

    fn output_entry(&mut self, o: OutPair) -> &mut crate::session::OutputLevel {
        let i = match self.session.outputs.iter().position(|x| x.l == o.l && x.r == o.r) {
            Some(i) => i,
            None => {
                self.session.outputs.push(crate::session::OutputLevel { l: o.l, r: o.r, db: 0.0, mute: false });
                self.session.outputs.len() - 1
            }
        };
        &mut self.session.outputs[i]
    }

    /// Volume d'une sortie (tranche de sortie de la Console).
    pub fn set_output_db(&mut self, o: OutPair, db: f32) {
        self.output_entry(o).db = db.clamp(-60.0, 12.0);
        self.apply_outputs();
        self.mark_dirty();
    }

    /// Coupe ou rétablit une sortie.
    pub fn set_output_mute(&mut self, o: OutPair, mute: bool) {
        self.output_entry(o).mute = mute;
        self.apply_outputs();
        self.mark_dirty();
    }

    /// Niveau envoyé par le rack `k` vers la sortie `o` (dB, -60 = rien).
    pub fn set_out_level(&mut self, k: usize, o: OutPair, db: f32) {
        let Some(cfg) = self.session.racks.get_mut(k) else { return };
        cfg.set_out_db(o, db.clamp(-60.0, 12.0));
        self.apply_rack_controls(k);
        self.mark_dirty();
    }

    /// Dosage d'un plugin (1 = tout traité, 0 = son direct).
    pub fn set_plugin_mix(&mut self, uid: u64, mix: f32) {
        if let Some(p) = self.plugin(uid) {
            p.set_mix(mix);
            self.mark_dirty();
        }
    }

    pub fn set_rack_on(&mut self, k: usize, on: bool) {
        if let Some(r) = self.session.racks.get_mut(k) {
            r.on = on;
            self.apply_rack_controls(k);
            self.update_alignment();
            self.mark_dirty();
        }
    }

    pub fn set_rack_mute(&mut self, k: usize, mute: bool) {
        if let Some(r) = self.session.racks.get_mut(k) {
            r.mute = mute;
            self.apply_rack_controls(k);
            self.mark_dirty();
        }
    }

    pub fn set_rack_solo(&mut self, k: usize, solo: bool) {
        if let Some(r) = self.session.racks.get_mut(k) {
            r.solo = solo;
            self.apply_rack_controls(k);
            self.mark_dirty();
        }
    }

    pub fn set_align(&mut self, on: bool) {
        if self.session.align_outputs == on {
            return;
        }
        self.remember("Alignement des sorties", retour::Step::Align(!on));
        self.session.align_outputs = on;
        self.update_alignment();
        self.mark_dirty();
        self.info(if on { "Sorties alignées : les racks rapides attendent le plus lent" } else { "Sorties non alignées : chaque rack sort au plus tôt" });
    }

    // -----------------------------------------------------------------------
    // Chaîne d'un rack
    // -----------------------------------------------------------------------

    /// Ajoute un plugin en bout de chaîne du rack affiché. Renvoie son identifiant.
    #[cfg(test)]
    pub fn add_plugin(&mut self, entry: &ClassEntry) -> Result<u64> {
        self.add_plugin_at(entry, usize::MAX)
    }

    /// Ajoute un plugin au rack affiché, à la place `at` de la chaîne affichée (au bout si elle est plus courte).
    pub fn add_plugin_at(&mut self, entry: &ClassEntry, at: usize) -> Result<u64> {
        let k = self.cur();
        if self.chains[k].plugins.len() >= MAX_CHAIN {
            return Err(anyhow!("rack plein ({MAX_CHAIN} plugins)"));
        }
        let uid = self.next_uid();
        let inst = PluginInstance::load(entry, uid)?;
        self.insert_plugin(k, inst, at)?;
        self.info(format!("Ajouté : {}", entry.name));
        let rack = self.chains[k].id;
        self.remember(format!("{} ajouté", entry.name), Step::RemovePlugin { rack, uid });
        self.save();
        Ok(uid)
    }

    /// Range un plugin chargé à cette place de la chaîne affichée, et le branche dans le moteur.
    fn insert_plugin(&mut self, k: usize, mut inst: PluginInstance, at: usize) -> Result<()> {
        if let Some(n) = self.engine.running.clone() {
            let slot = inst.activate(n.sample_rate as f64, n.max_block)?;
            let id = self.chains[k].id;
            if let Err(Command::Insert(_, s)) = self.engine.send(Command::Insert(id, Box::new(slot))) {
                drop(s);
                inst.deactivate();
                return Err(anyhow!("le moteur audio est saturé, réessaie"));
            }
        }
        let ch = &mut self.chains[k];
        let mut order = ch.places();
        ch.plugins.push(inst);
        order.insert(at.min(order.len()), Place::Plugin(ch.plugins.len() - 1));
        ch.reorder(&order);
        self.send_order(k);
        self.update_alignment();
        self.mark_dirty();
        Ok(())
    }

    pub fn remove_plugin(&mut self, k: usize, i: usize) {
        if k >= self.chains.len() || i >= self.chains[k].plugins.len() {
            return;
        }
        let step = {
            let ch = &self.chains[k];
            let at = ch.places().iter().position(|p| *p == Place::Plugin(i)).unwrap_or(usize::MAX);
            let slot = Box::new(slot_of(&ch.plugins[i]));
            let kept = self.kept_of(&[slot.uid], None);
            Step::PutPlugin { rack: ch.id, at, slot, aside: false, kept }
        };
        let ch = &mut self.chains[k];
        // En dernier, puis retiré : les introuvables gardent leur rang parmi ceux qui restent.
        let mut order = ch.places();
        order.retain(|p| *p != Place::Plugin(i));
        order.push(Place::Plugin(i));
        ch.reorder(&order);
        let Some(mut inst) = ch.plugins.pop() else { return };
        inst.editor = None;
        let name = inst.entry.name.clone();
        let uid = inst.uid;
        if inst.is_active() && !self.pull_from_audio(inst.uid) {
            // Le thread audio ne l'a pas encore rendu : on le garde de côté.
            inst.flags.bypass.store(true, Ordering::Relaxed);
            self.zombies.push(inst);
        } else {
            drop(inst);
        }
        self.forget_plugin(uid);
        self.update_alignment();
        self.info(format!("Retiré : {name}"));
        self.remember(format!("{name} retiré"), step);
        self.say_undo();
        self.mark_dirty();
        self.save();
    }

    /// Retire un plugin introuvable : sa place et ses réglages ne sont plus gardés.
    pub fn remove_missing(&mut self, k: usize, uid: u64) {
        let kept = self.kept_of(&[uid], None);
        let Some(ch) = self.chains.get_mut(k) else { return };
        let Some(j) = ch.missing.iter().position(|(_, m)| m.uid == uid) else { return };
        let mut order = ch.places();
        let at = order.iter().position(|p| *p == Place::Missing(j)).unwrap_or(usize::MAX);
        let rack = ch.id;
        order.retain(|p| *p != Place::Missing(j));
        order.push(Place::Missing(j));
        ch.reorder(&order);
        let Some((_, m)) = ch.missing.pop() else { return };
        self.forget_plugin(uid);
        self.info(format!("Retiré : {}", m.entry.name));
        self.remember(format!("{} retiré", m.entry.name), Step::PutPlugin { rack, at, slot: Box::new(m), aside: true, kept });
        self.say_undo();
        self.mark_dirty();
        self.save();
    }

    /// Un plugin retiré emporte sa protection et sa commande MIDI.
    fn forget_plugin(&mut self, uid: u64) {
        self.session.recall_safe.retain(|u| *u != uid);
        self.session.midi_bindings.retain(|b| b.target != Target::Bypass(uid));
    }

    /// Déplace un plugin, chargé ou introuvable, à la place `to` de la chaîne affichée.
    pub fn move_to(&mut self, k: usize, uid: u64, to: usize) {
        let Some(ch) = self.chains.get_mut(k) else { return };
        let mut order = ch.places();
        let Some(from) = order.iter().position(|p| ch.uid_at(*p) == uid) else { return };
        if to >= order.len() || from == to {
            return;
        }
        let p = order.remove(from);
        order.insert(to, p);
        ch.reorder(&order);
        let rack = ch.id;
        let name = ch.plugins.iter().find(|p| p.uid == uid).map(|p| p.entry.name.clone()).or_else(|| ch.missing.iter().find(|(_, m)| m.uid == uid).map(|(_, m)| m.entry.name.clone()));
        self.remember(format!("{} déplacé", name.unwrap_or_default()), Step::MovePlugin { rack, uid, to: from });
        self.send_order(k);
        self.mark_dirty();
    }

    pub fn set_bypass(&mut self, k: usize, i: usize, b: bool) {
        if let Some(p) = self.chains.get(k).and_then(|c| c.plugins.get(i)) {
            p.flags.bypass.store(b, Ordering::Relaxed);
            self.update_alignment();
            self.mark_dirty();
        }
    }

    /// RÉESSAYER : un plugin en erreur est rappelé ; un plugin qui a planté est rechargé à neuf.
    pub fn reset_fault(&mut self, k: usize, i: usize) {
        if let Some(p) = self.chains.get(k).and_then(|c| c.plugins.get(i)) {
            if p.flags.crashed() {
                return self.reload_crashed(k, i);
            }
            p.flags.faulted.store(false, Ordering::Relaxed);
            p.flags.nan_events.store(0, Ordering::Relaxed);
        }
    }

    /// Ferme l'interface d'un plugin.
    pub fn close_editor(&mut self, k: usize, i: usize) {
        if let Some(p) = self.chains.get_mut(k).and_then(|c| c.plugins.get_mut(i)) {
            p.editor = None;
        }
    }

    /// Ouvre l'interface d'un plugin, ou la ramène devant si elle est déjà ouverte.
    pub fn open_editor(&mut self, k: usize, i: usize, owner: Option<isize>) {
        let rack_name = self.session.racks.get(k).map(|r| r.name.clone()).unwrap_or_default();
        let several = self.chains.len() > 1;
        let Some(p) = self.chains.get_mut(k).and_then(|c| c.plugins.get_mut(i)) else { return };
        if let Some(ed) = &p.editor {
            if !ed.is_closed() {
                ed.focus();
                return;
            }
        }
        p.editor = None;
        let title = if several {
            format!("{} — {rack_name} — Gaudio Rack Live", p.entry.name)
        } else {
            format!("{} — Gaudio Rack Live", p.entry.name)
        };
        let res = match p.controller() {
            Some(c) => crate::editor::EditorWindow::open(c, &p.flags, &title, owner),
            None => Err(anyhow!("ce plugin n'a pas d'interface")),
        };
        match res {
            Ok(ed) => p.editor = Some(ed),
            Err(e) => {
                let n = p.entry.name.clone();
                self.fail(format!("L'interface de {n} ne s'ouvre pas ({e:#})"));
            }
        }
    }

    /// Exécute `f` pendant que le slot audio du plugin est suspendu
    /// (le plugin n'est pas appelé en même temps depuis le thread audio).
    fn with_suspended(&self, k: usize, i: usize, f: impl FnOnce(&PluginInstance)) {
        let p = &self.chains[k].plugins[i];
        if self.engine.is_running() && p.is_active() {
            p.flags.suspend_req.store(true, Ordering::Release);
            let t0 = Instant::now();
            while !p.flags.suspend_ack.load(Ordering::Acquire) && t0.elapsed() < Duration::from_millis(300) {
                std::thread::sleep(Duration::from_millis(1));
            }
            f(p);
            p.flags.suspend_req.store(false, Ordering::Release);
        } else {
            f(p);
        }
    }

    // -----------------------------------------------------------------------
    // Snapshots (toutes les chaînes : les plugins sont repérés par leur identifiant)
    // -----------------------------------------------------------------------

    fn capture_one(p: &PluginInstance, scope: Scope) -> SnapEntry {
        let (c, k) = p.get_states();
        let (comp, ctrl) = (b64(&c), b64(&k));
        *p.from_scene.lock() = Some((comp.clone(), ctrl.clone()));
        SnapEntry { uid: p.uid, bypass: p.flags.bypass.load(Ordering::Relaxed), comp, ctrl, scope, mix: p.mix() }
    }

    fn capture(&self) -> Vec<SnapEntry> {
        self.all_plugins().map(|p| Self::capture_one(p, Scope::Full)).collect()
    }

    pub fn snapshot_new(&mut self) {
        let n = self.session.snapshots.len() + 1;
        let entries = self.capture();
        let step = Step::RemoveScene { at: n - 1, active: self.session.active_snapshot, resume: self.session.resume_snapshot };
        self.remember(format!("Scène {n} capturée"), step);
        self.session.snapshots.push(Snapshot { name: format!("Scène {n}"), entries, note: String::new() });
        self.set_current_scene(self.session.snapshots.len() - 1);
        self.info(format!("Scène {n} capturée"));
        self.save();
    }

    pub fn snapshot_update(&mut self, idx: usize) {
        let mut entries = self.capture();
        if let Some(s) = self.session.snapshots.get_mut(idx) {
            // La portée choisie pour chaque plugin est gardée ; les nouveaux plugins entrent en entier.
            for e in entries.iter_mut() {
                if let Some(old) = s.entries.iter().find(|o| o.uid == e.uid) {
                    e.scope = old.scope;
                }
            }
            let old = std::mem::replace(&mut s.entries, entries);
            let name = s.name.clone();
            let step = Step::SceneContent { at: idx, entries: old, active: self.session.active_snapshot, resume: self.session.resume_snapshot };
            self.set_current_scene(idx);
            self.info(format!("Scène « {name} » remplacée par les réglages actuels"));
            self.remember(format!("Scène « {name} » remplacée"), step);
            self.say_undo();
            self.save();
        }
    }

    fn set_current_scene(&mut self, idx: usize) {
        self.session.active_snapshot = Some(idx);
        self.session.resume_snapshot = None;
    }

    /// Scène en cours.
    pub fn current_scene(&self) -> Option<usize> {
        self.session.active_snapshot.filter(|a| *a < self.session.snapshots.len())
    }

    /// Scène que rappellera GO.
    pub fn next_scene(&self) -> Option<usize> {
        let n = self.session.snapshots.len();
        match (self.current_scene(), self.session.resume_snapshot) {
            (None, Some(k)) => Some(k).filter(|k| *k < n),
            (active, _) => control::next_scene(active, n),
        }
    }

    pub fn previous_scene(&self) -> Option<usize> {
        let n = self.session.snapshots.len();
        match (self.current_scene(), self.session.resume_snapshot) {
            (None, Some(k)) => k.min(n).checked_sub(1),
            (active, _) => control::previous_scene(active, n),
        }
    }

    /// La scène en cours ne correspond plus à ce qu'on entend : un plugin qu'elle règle a bougé depuis.
    pub fn scene_modified(&self) -> bool {
        let Some(a) = self.current_scene() else { return false };
        self.session.snapshots[a].entries.iter().any(|e| {
            let Some((k, i)) = self.locate(e.uid) else { return false };
            if e.scope == Scope::Ignore || self.session.recall_safe.contains(&e.uid) {
                return false;
            }
            self.chains[k].plugins[i].flags.bypass.load(Ordering::Relaxed) != e.bypass || (e.scope == Scope::Full && self.changes_settings(e))
        })
    }

    /// La scène changera-t-elle les réglages de ce plugin, vu ce qu'on entend maintenant ?
    pub fn changes_settings(&self, e: &SnapEntry) -> bool {
        let Some((k, i)) = self.locate(e.uid) else { return false };
        let p = &self.chains[k].plugins[i];
        if (p.mix() - e.mix).abs() > 0.004 {
            return true;
        }
        let differs = |c: &str, s: &str| (!e.comp.is_empty() && c != e.comp) || (!e.ctrl.is_empty() && s != e.ctrl);
        if let Some((c, s)) = &*p.from_scene.lock() {
            return differs(c, s);
        }
        // Un bouton vient de tourner, pas encore sauvegardé : ça a bougé, sans relire le plugin.
        if p.moved {
            return true;
        }
        // Sinon, les réglages de la dernière sauvegarde, faite toute seule après chaque geste.
        self.session.racks.iter().flat_map(|r| &r.slots).find(|x| x.uid == e.uid).is_some_and(|x| differs(&x.comp, &x.ctrl))
    }

    /// Retire une scène. Si c'est celle en cours, GO reprend à celle qui la suivait. Sa commande MIDI
    /// part avec elle ; les autres gardent la leur.
    pub fn snapshot_delete(&mut self, idx: usize) {
        if idx >= self.session.snapshots.len() {
            return;
        }
        let was = self.session.active_snapshot;
        let midi = self.session.midi_bindings.iter().copied().filter(|b| b.target == Target::Scene(idx)).collect();
        let scene = Box::new(self.session.snapshots.remove(idx));
        self.remember(format!("Scène « {} » supprimée", scene.name), Step::PutScene { at: idx, scene, was, midi });
        self.say_undo();
        let after = |k: usize| if k > idx { k - 1 } else { k };
        if self.session.active_snapshot == Some(idx) {
            self.session.active_snapshot = None;
            self.session.resume_snapshot = Some(idx);
        } else {
            self.session.active_snapshot = self.session.active_snapshot.map(after);
            self.session.resume_snapshot = self.session.resume_snapshot.map(after);
        }
        self.session.midi_bindings.retain(|b| b.target != Target::Scene(idx));
        for b in &mut self.session.midi_bindings {
            if let Target::Scene(k) = b.target {
                b.target = Target::Scene(after(k));
            }
        }
        self.save();
    }

    /// Change une scène de place. « En cours » et les commandes MIDI suivent leur scène.
    pub fn snapshot_move(&mut self, from: usize, to: usize) {
        let n = self.session.snapshots.len();
        if from >= n || to >= n || from == to {
            return;
        }
        let s = self.session.snapshots.remove(from);
        self.remember(format!("Scène « {} » déplacée", s.name), Step::MoveScene(to, from));
        self.session.snapshots.insert(to, s);
        self.session.active_snapshot = self.session.active_snapshot.map(|k| control::moved(k, from, to));
        // GO reprend entre deux scènes : celle qui passe devant ou derrière décale cette place.
        self.session.resume_snapshot = self.session.resume_snapshot.map(|k| match (from < k, to < k) {
            (true, false) => k - 1,
            (false, true) => k + 1,
            _ => k,
        });
        for b in &mut self.session.midi_bindings {
            if let Target::Scene(k) = b.target {
                b.target = Target::Scene(control::moved(k, from, to));
            }
        }
        self.save();
    }

    /// Rappel d'une scène. Seuls les plugins dans sa portée et non protégés changent.
    /// Rappel léger : un plugin dont les réglages sont déjà ceux de la scène n'est pas
    /// rechargé (pas de suspension, rien d'audible) ; seul son bypass est appliqué.
    pub fn snapshot_recall(&mut self, idx: usize) {
        let Some(snap) = self.session.snapshots.get(idx).cloned() else { return };
        let t0 = Instant::now();
        let (mut reloaded, mut protected) = (0usize, 0usize);
        // Ce qui va être remplacé : Annuler le rend, même jamais enregistré dans une scène.
        let mut before = Vec::new();
        for e in &snap.entries {
            if e.scope == Scope::Ignore {
                continue;
            }
            let Some((k, i)) = self.locate(e.uid) else { continue };
            if self.session.recall_safe.contains(&e.uid) {
                protected += 1;
                continue;
            }
            let p = &self.chains[k].plugins[i];
            let mut was = Before { uid: e.uid, bypass: p.flags.bypass.load(Ordering::Relaxed), mix: p.mix(), states: None };
            if e.scope == Scope::Full {
                let (c, s) = (unb64(&e.comp), unb64(&e.ctrl));
                let (cur_c, cur_s) = self.chains[k].plugins[i].get_states();
                if needs_reload(&c, &s, &cur_c, &cur_s) {
                    self.with_suspended(k, i, |p| p.set_states(&c, &s));
                    was.states = Some((cur_c, cur_s));
                    reloaded += 1;
                }
                self.chains[k].plugins[i].set_mix(e.mix);
                *self.chains[k].plugins[i].from_scene.lock() = Some((e.comp.clone(), e.ctrl.clone()));
            }
            self.chains[k].plugins[i].flags.bypass.store(e.bypass, Ordering::Relaxed);
            if was.states.is_some() || was.bypass != e.bypass || (e.scope == Scope::Full && was.mix != e.mix) {
                before.push(was);
            }
        }
        let (active, resume) = (self.session.active_snapshot, self.session.resume_snapshot);
        if !before.is_empty() || active != Some(idx) {
            self.remember(format!("Scène « {} » rappelée", snap.name), Step::Recall { plugins: before, active, resume });
        }
        self.set_current_scene(idx);
        self.update_alignment();
        self.mark_dirty();
        let mut msg = format!("Scène {} « {} » rappelée en {} ms", idx + 1, snap.name, t0.elapsed().as_millis());
        if reloaded > 0 {
            msg += &format!(", {reloaded} plugin{} rechargé{}", plural(reloaded), plural(reloaded));
        }
        if protected > 0 {
            msg += &format!(", {protected} en safe");
        }
        self.info(msg);
    }

    /// GO : scène suivante (jamais de retour automatique au début).
    pub fn scene_next(&mut self) {
        let n = self.session.snapshots.len();
        match self.next_scene() {
            Some(k) => self.snapshot_recall(k),
            None if n == 0 => self.info("Aucune scène à rappeler"),
            None => self.info("Dernière scène : pas de suivante"),
        }
    }

    pub fn scene_previous(&mut self) {
        match self.previous_scene() {
            Some(k) => self.snapshot_recall(k),
            None => self.info("Pas de scène précédente"),
        }
    }

    /// Change ce qu'une scène modifie sur un plugin. Un plugin absent de la scène
    /// y entre avec ses réglages actuels.
    pub fn snapshot_set_scope(&mut self, idx: usize, uid: u64, scope: Scope) {
        self.change_scopes(&self.scope_label(idx), &[(idx, uid, Some(scope))], &[]);
    }

    /// Même choix pour tous les plugins d'un rack, sauf ceux qui sont protégés.
    pub fn snapshot_set_rack_scope(&mut self, idx: usize, rack: u64, scope: Scope) {
        let Some(k) = self.rack_index(rack) else { return };
        let all: Vec<_> = self.chains[k].plugins.iter().map(|p| p.uid).filter(|u| !self.is_recall_safe(*u)).map(|u| (idx, u, Some(scope))).collect();
        self.change_scopes(&self.scope_label(idx), &all, &[]);
    }

    /// Même choix pour ce plugin dans toutes les scènes ; il n'est plus protégé.
    pub fn snapshot_set_scope_all(&mut self, uid: u64, scope: Scope) {
        let Some(name) = self.plugin(uid).map(|p| p.entry.name.clone()) else { return };
        let of = |s: &Snapshot| s.entries.iter().find(|e| e.uid == uid).map(|e| e.scope);
        let first = self.session.snapshots.first().and_then(of);
        let varied = self.session.snapshots.iter().any(|s| of(s) != first);
        let all: Vec<_> = (0..self.session.snapshots.len()).map(|s| (s, uid, Some(scope))).collect();
        self.change_scopes(&format!("{name} : même choix dans toutes les scènes"), &all, &[(uid, false)]);
        if varied {
            self.say_undo();
        }
    }

    fn scope_label(&self, idx: usize) -> String {
        format!("Ce que la scène « {} » modifie", self.session.snapshots.get(idx).map_or("", |s| &s.name))
    }

    /// Change des choix de scènes et des protections, en un seul geste.
    fn change_scopes(&mut self, label: &str, scopes: &[(usize, u64, Option<Scope>)], safe: &[(u64, bool)]) {
        let (mut old, mut was) = (Vec::new(), Vec::new());
        for &(idx, uid, scope) in scopes {
            let Some(at) = self.session.snapshots.get(idx).map(|s| s.entries.iter().position(|e| e.uid == uid)) else { continue };
            let now = at.map(|i| self.session.snapshots[idx].entries[i].scope);
            if now == scope || (now.is_none() && scope == Some(Scope::Ignore)) {
                continue;
            }
            // Une scène capturée avant l'arrivée du plugin : il y entre avec ses réglages de maintenant.
            let fresh = if now.is_none() { self.plugin(uid).zip(scope).map(|(p, s)| Self::capture_one(p, s)) } else { None };
            let entries = &mut self.session.snapshots[idx].entries;
            match (at, scope) {
                (Some(i), Some(s)) => entries[i].scope = s,
                (Some(i), None) => {
                    entries.remove(i);
                }
                (None, _) => entries.extend(fresh),
            }
            old.push((idx, uid, now));
        }
        for &(uid, on) in safe {
            let now = self.is_recall_safe(uid);
            if now != on {
                self.session.recall_safe.retain(|u| *u != uid);
                if on {
                    self.session.recall_safe.push(uid);
                }
                was.push((uid, now));
            }
        }
        if !old.is_empty() || !was.is_empty() {
            self.remember(label, Step::Scopes(old, was));
            self.mark_dirty();
        }
    }

    pub fn is_recall_safe(&self, uid: u64) -> bool {
        self.session.recall_safe.contains(&uid)
    }

    /// Protège un plugin : plus aucune scène ne le modifie (limiteur de sortie…).
    pub fn set_recall_safe(&mut self, uid: u64, safe: bool) {
        let Some(name) = self.plugin(uid).map(|p| p.entry.name.clone()) else { return };
        let msg = if safe { format!("{name} en safe : les scènes ne le modifient plus") } else { format!("{name} n'est plus en safe") };
        self.change_scopes(&msg, &[], &[(uid, safe)]);
        self.info(msg);
    }

    pub fn toggle_mute(&mut self) {
        let m = !self.engine.controls.mute.load(Ordering::Relaxed);
        self.engine.controls.mute.store(m, Ordering::Relaxed);
        self.info(if m { "MUTE ALL : rien ne sort" } else { "MUTE ALL relâché : le son repart" });
    }

    /// Exécute une commande (touche, pédale MIDI).
    pub fn run(&mut self, target: Target) {
        match target {
            Target::Next => self.scene_next(),
            Target::Previous => self.scene_previous(),
            Target::Scene(k) if k < self.session.snapshots.len() => self.snapshot_recall(k),
            Target::Scene(k) => self.info(format!("Scène {} : elle n'existe pas", k + 1)),
            Target::Mute => self.toggle_mute(),
            Target::Bypass(uid) => {
                if let Some((k, i)) = self.locate(uid) {
                    let b = !self.chains[k].plugins[i].flags.bypass.load(Ordering::Relaxed);
                    self.set_bypass(k, i, b);
                    let name = self.chains[k].plugins[i].entry.name.clone();
                    self.info(format!("{name} : {}", if b { "bypass, le son passe sans lui" } else { "rallumé" }));
                }
            }
            Target::RackOn(id) => {
                if let Some(k) = self.rack_index(id) {
                    let on = !self.session.racks[k].on;
                    self.set_rack_on(k, on);
                    let name = self.session.racks[k].name.clone();
                    self.info(format!("{name} : {}", if on { "rallumé" } else { "bypass, le son passe sans les plugins" }));
                }
            }
            Target::RackMute(id) => {
                if let Some(k) = self.rack_index(id) {
                    let m = !self.session.racks[k].mute;
                    self.set_rack_mute(k, m);
                    let name = self.session.racks[k].name.clone();
                    self.info(format!("{name} {}", if m { "en mute" } else { "n'est plus en mute" }));
                }
            }
            Target::RackSolo(id) => {
                if let Some(k) = self.rack_index(id) {
                    let s = !self.session.racks[k].solo;
                    self.set_rack_solo(k, s);
                    let name = self.session.racks[k].name.clone();
                    self.info(format!("{name} {}", if s { "en solo" } else { "sorti du solo" }));
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Boucle d'entretien (appelée à chaque image de l'interface)
    // -----------------------------------------------------------------------

    pub fn tick(&mut self) {
        let sound = self.engine.is_running() || self.audio_wanted || self.last_restart_try.is_some();
        crate::gardien::update(|d| d.audio = sound);

        // Slots revenus du thread audio : on peut les libérer ici.
        let (garbage, _) = self.engine.collect_garbage();
        if !garbage.is_empty() {
            let uids: Vec<u64> = garbage.iter().map(|s| s.uid).collect();
            drop(garbage);
            self.zombies.retain(|z| !uids.contains(&z.uid));
        }

        // Fenêtres fermées, paramètres de sortie, demandes de redémarrage.
        let mut reload = Vec::new();
        let mut crashed = Vec::new();
        let mut latency_changed = false;
        for (k, ch) in self.chains.iter_mut().enumerate() {
            for (i, p) in ch.plugins.iter_mut().enumerate() {
                if p.editor.as_ref().map(|e| e.is_closed()).unwrap_or(false) {
                    p.editor = None;
                }
                if p.flags.crashed() {
                    if !std::mem::replace(&mut p.crash_told, true) {
                        p.editor = None;
                        crashed.push(format!(
                            "{} a planté ({}) : mis en bypass, le son continue. RÉESSAYER le recharge",
                            p.entry.name,
                            p.flags.crash_reason()
                        ));
                    }
                    continue;
                }
                if p.new_edits() {
                    self.dirty = true;
                    self.last_edit = Instant::now();
                    p.moved = true;
                    *p.from_scene.lock() = None;
                }
                let flags = p.poll();
                if flags & (RestartFlags_::kLatencyChanged as i32) != 0 {
                    p.refresh_latency();
                    latency_changed = true;
                }
                if flags & ((RestartFlags_::kReloadComponent | RestartFlags_::kIoChanged) as i32) != 0 {
                    reload.push((k, i));
                }
            }
        }
        self.had_crash |= !crashed.is_empty();
        for msg in crashed {
            self.info(msg);
        }
        for (k, i) in reload {
            self.reactivate(k, i);
        }
        // Un plugin peut aussi passer en défaut tout seul : l'alignement suit.
        let _ = latency_changed;
        self.update_alignment();

        for m in self.micros.iter_mut() {
            if m.vu.1.elapsed() > Duration::from_millis(700) {
                let n = m.lien.as_ref().map_or(0, |l| l.passages());
                m.ecoute = n != m.vu.0;
                m.vu = (n, Instant::now());
            }
        }

        // Erreur de périphérique (interface USB débranchée…) : nouvel essai régulier.
        // Seules les vraies pannes arrivent ici (les micro-coupures sont juste comptées).
        let mut err = self.engine.error.lock().take();
        if self.engine.meters.broken.load(Ordering::Acquire) {
            err = Some("une erreur de Rack Live, notée dans le journal".into());
        }
        if let Some(e) = err {
            self.info(format!("Le son s'est coupé : {e}. Rack Live le relance"));
            self.stop_audio();
            // Le son tournait : il doit revenir, même si le démarrage automatique est décoché.
            self.last_restart_try = Some(Instant::now());
            self.retry_delay = Duration::from_millis(500);
        }
        if !self.engine.is_running()
            && self.last_restart_try.is_some_and(|t| t.elapsed() > self.retry_delay)
        {
            self.last_restart_try = Some(Instant::now());
            self.engine.exact_device = true;
            let started = self.start_audio();
            self.engine.exact_device = false;
            match started {
                Ok(()) => self.last_restart_try = None,
                Err(e) => {
                    // Périphérique absent : on réessaie plus calmement. Noté une seule fois.
                    let msg = format!("Le son ne revient pas encore : {}", crate::engine::plain(&e));
                    if self.retry_delay < Duration::from_secs(3) {
                        self.info(msg);
                    } else {
                        self.status(msg);
                    }
                    self.retry_delay = Duration::from_secs(3);
                }
            }
        }

        // Coupures audio : notées dans le journal, regroupées (au plus une ligne toutes les 10 s).
        let m = &self.engine.meters;
        let cuts = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
        if cuts < self.cuts_logged {
            self.cuts_logged = 0; // compteurs remis à zéro (redémarrage audio)
        }
        if cuts > self.cuts_logged && self.last_cuts_note.elapsed() > Duration::from_secs(10) {
            let new = cuts - self.cuts_logged;
            self.cuts_logged = cuts;
            self.last_cuts_note = Instant::now();
            let (date, time) = crate::journal::now();
            let msg = format!("{new} dropout{} (total {cuts})", plural(new as usize));
            crate::journal::append(&date, &time, &msg);
            self.journal.push_back((time, msg));
        }

        // Pas pendant qu'un bouton tourne : relire tous les plugins à chaque instant les gênerait.
        let still = self.last_edit.elapsed() > Duration::from_millis(1500);
        let since = self.last_autosave.elapsed();
        if self.dirty && (still && since > Duration::from_secs(5) || since > Duration::from_secs(60)) {
            self.save();
        }
        self.suivre_projet();
    }

    pub fn schedule_restart(&mut self) {
        self.retry_delay = Duration::from_secs(3);
        self.last_restart_try = Some(Instant::now());
    }

    /// Remplace un plugin planté par un neuf, avec ses derniers réglages connus et le même
    /// identifiant (les scènes et le MIDI le retrouvent). L'ancien reste abandonné en mémoire.
    fn reload_crashed(&mut self, k: usize, i: usize) {
        let old = &self.chains[k].plugins[i];
        let (uid, entry, active) = (old.uid, old.entry.clone(), old.is_active());
        let (bypass, mix) = (old.flags.bypass.load(Ordering::Relaxed), old.mix());
        let (comp, ctrl) = old.get_states();
        if active && !self.pull_from_audio(uid) {
            self.info(format!("{} : le moteur audio ne répond pas, réessaie", entry.name));
            return;
        }
        let inst = PluginInstance::load(&entry, uid).and_then(|mut inst| {
            inst.set_states(&comp, &ctrl);
            inst.flags.bypass.store(bypass, Ordering::Relaxed);
            inst.set_mix(mix);
            let slot = match &self.engine.running {
                Some(n) => Some(inst.activate(n.sample_rate as f64, n.max_block)?),
                None => None,
            };
            Ok((inst, slot))
        });
        match inst {
            Ok((inst, slot)) => {
                self.chains[k].plugins[i] = inst;
                if let Some(s) = slot {
                    let _ = self.engine.send(Command::Insert(self.chains[k].id, Box::new(s)));
                    self.send_order(k);
                }
                self.update_alignment();
                self.info(format!("{} rechargé avec ses réglages", entry.name));
            }
            Err(e) => self.fail(format!("{} ne se recharge pas ({e:#}) : ses réglages sont gardés", entry.name)),
        }
    }

    fn reactivate(&mut self, k: usize, i: usize) {
        let Some(n) = self.engine.running.clone() else { return };
        let uid = self.chains[k].plugins[i].uid;
        if !self.pull_from_audio(uid) {
            return;
        }
        let id = self.chains[k].id;
        let p = &mut self.chains[k].plugins[i];
        p.deactivate();
        match p.activate(n.sample_rate as f64, n.max_block) {
            Ok(slot) => {
                let _ = self.engine.send(Command::Insert(id, Box::new(slot)));
                self.send_order(k);
            }
            Err(e) => {
                let name = p.entry.name.clone();
                self.fail(format!("Réactivation de {name} impossible : {e:#}"));
            }
        }
    }

    /// Fermeture : sauvegarde, coupe l'audio, ferme les fenêtres.
    pub fn shutdown(&mut self) {
        self.save();
        for ch in self.chains.iter_mut() {
            for p in ch.plugins.iter_mut() {
                p.editor = None;
            }
        }
        self.stop_audio();
        // Le fichier du projet sur une clé lente : on l'attend, mais pas indéfiniment.
        if !self.attendre_projet(Duration::from_secs(8)) {
            self.info(format!("« {} » n'était pas enregistré dans son fichier : il le sera au prochain lancement", self.nom_projet()));
        }
        self.info(crate::journal::CLOSED);
    }
}

#[cfg(test)]
mod reload_tests {
    use super::needs_reload;

    #[test]
    fn light_recall_only_when_states_match() {
        assert!(!needs_reload(b"abc", b"", b"abc", b"xyz"), "contrôleur absent de la scène : ignoré");
        assert!(needs_reload(b"abc", b"", b"abd", b""));
        assert!(needs_reload(b"abc", b"k1", b"abc", b"k2"));
        assert!(!needs_reload(b"", b"", b"abc", b"k"), "scène sans état : rien à recharger");
    }
}

#[cfg(test)]
mod rack_tests {
    use super::*;

    fn pair(l: usize, r: usize) -> OutPair {
        OutPair { l, r }
    }

    #[test]
    fn fast_racks_wait_for_the_slowest_on_the_same_output() {
        // Rack 0 : 512 échantillons de latence vers 3-4 ; rack 1 : 64 vers 3-4 et 1-2 ;
        // rack 2 : rien vers 5 (mono), seul sur sa sortie.
        let outs_a = [pair(2, 3)];
        let outs_b = [pair(2, 3), pair(0, 1)];
        let outs_c = [pair(4, 4)];
        let outs: Vec<&[OutPair]> = vec![&outs_a, &outs_b, &outs_c];
        let d = alignment(&[512, 64, 0], &outs, true);
        assert_eq!(d[0][0], 0, "le plus lent n'attend personne");
        assert_eq!(d[1][0], 448, "aligné sur le plus lent de 3-4");
        assert_eq!(d[1][1], 0, "seul sur 1-2 : pas de retard");
        assert_eq!(d[2][0], 0);
        // Décoché : chaque rack sort au plus tôt.
        assert!(alignment(&[512, 64, 0], &outs, false).iter().all(|x| x.iter().all(|v| *v == 0)));
        // Une sortie qui chevauche une autre (canal partagé) compte aussi.
        let o1 = [pair(2, 3)];
        let o2 = [pair(3, 3)];
        let d = alignment(&[10, 0], &[&o1, &o2], true);
        assert_eq!(d[1][0], 10);
    }

    /// Un rack envoyé vers un Micro Windows ne demande aucun canal de plus à la carte.
    #[test]
    fn windows_mic_needs_no_card_channel() {
        let mut rack = Rack::new(Session::default());
        rack.set_rack_route(0, (0, 0), vec![pair(0, 1)]);
        rack.send_rack_to_micro(0, 2);
        rack.send_rack_to_micro(0, 2);
        assert_eq!(rack.session.racks[0].outs, vec![pair(0, 1), OutPair::micro(2)], "ajouté une seule fois");
        assert_eq!(rack.channels_needed(), (1, 2));
        assert_eq!((OutPair::micro(2).micro_place(), pair(4, 5).micro_place()), (Some(2), None));
        let back: Session = serde_json::from_str(&serde_json::to_string(&rack.session).unwrap()).unwrap();
        assert_eq!(back.racks[0].outs[1], OutPair::micro(2));
    }

    #[test]
    fn racks_are_added_routed_and_removed() {
        let mut rack = Rack::new(Session::default());
        assert_eq!(rack.chains.len(), 8, "une session neuve a 8 racks");
        assert_eq!(rack.session.racks[0].name, "Rack 1");
        assert!(rack.session.racks[0].has_input() && rack.session.racks[0].on, "le premier rack sert");
        assert!(rack.session.racks[1..].iter().all(|r| r.is_unused() && !r.on), "les autres attendent, éteints");
        assert_eq!(rack.channels_needed(), (1, 2), "un rack sans entrée ne demande aucun canal");
        // + RACK : le premier rack vide sert, allumé, sur la première entrée libre.
        let k = rack.add_rack().unwrap();
        assert_eq!((k, rack.cur(), rack.chains.len()), (1, 1, 8), "Rack 2 sert, rien n'est ajouté");
        assert_eq!(rack.session.racks[1].name, "Rack 2");
        assert_ne!(rack.session.racks[0].id, rack.session.racks[1].id);
        assert_eq!(rack.session.racks[1].in_l, 1, "première entrée libre");
        assert!(rack.session.racks[1].on, "allumé");
        assert_eq!(rack.session.racks[1].outs, rack.session.racks[0].outs, "mêmes sorties que le rack affiché");
        // Donner une entrée à un rack vide l'allume, vers la sortie 1-2.
        assert!(rack.session.racks[4].outs.is_empty(), "un rack vide n'a pas de sortie");
        rack.set_rack_route(4, (3, 3), Vec::new());
        assert!(rack.session.racks[4].on && !rack.session.racks[4].is_unused());
        assert_eq!(rack.session.racks[4].outs, vec![pair(0, 1)]);
        rack.set_rack_route(4, (session::NO_INPUT, session::NO_INPUT), vec![pair(0, 1)]);
        assert!(rack.session.racks[4].is_unused(), "Aucune entrée : redevient vide");
        assert_eq!(rack.route_of(4).in_l, session::NO_INPUT);
        rack.set_rack_route(1, (6, 7), vec![pair(4, 5), pair(0, 1)]);
        assert_eq!(rack.route_of(1), Route::new(6, 7, &[(4, 5), (0, 1)]));
        assert_eq!(rack.channels_needed(), (8, 6));
        // Nombre de racks : 16, puis 8 ; un rack qui sert reste, où qu'il soit.
        assert_eq!(rack.set_base_racks(16), 16);
        assert!(rack.session.racks[8..].iter().all(|r| r.is_unused() && !r.on));
        rack.set_rack_route(12, (2, 2), vec![pair(0, 1)]);
        rack.set_current(12);
        let (kept, chosen) = (rack.session.racks[12].name.clone(), rack.session.racks[12].id);
        assert_eq!(rack.set_base_racks(8), 8, "les racks vides partent, à partir de la fin");
        assert_eq!(rack.session.racks[7].name, kept, "le rack 13 sert : il reste");
        assert_eq!(rack.session.racks[rack.cur()].id, chosen, "et il reste le rack choisi");
        let used = (0..8).filter(|k| !rack.is_empty_rack(*k)).count();
        assert_eq!(rack.set_base_racks(1), used, "jamais un rack qui sert");
        assert_eq!(rack.set_base_racks(4), 4);
        rack.set_rack_route(used - 1, (session::NO_INPUT, session::NO_INPUT), vec![pair(0, 1)]);
        assert_eq!(rack.set_base_racks(8), 8);
        assert_eq!(rack.session.base_racks, 8);
        let mut ids: Vec<u64> = rack.session.racks.iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 8, "identifiants uniques");
        rack.set_current(1);
        rack.move_rack(1, 0);
        assert_eq!(rack.session.racks[0].name, "Rack 2");
        assert_eq!(rack.cur(), 0, "le rack affiché suit le déplacement");
        // Rouvrir le projet : autant de racks qu'à la fermeture, même moins de huit.
        let reopened = |rack: &Rack| {
            let mut s: Session = serde_json::from_str(&serde_json::to_string(&rack.session).unwrap()).unwrap();
            s.fill_base_racks();
            s.racks.len()
        };
        assert_eq!(reopened(&rack), 8);
        while rack.chains.len() > 1 {
            assert!(rack.remove_rack(0).is_ok());
            assert_eq!(reopened(&rack), rack.chains.len(), "les racks retirés ne reviennent pas");
        }
        assert!(rack.remove_rack(0).is_err(), "le dernier rack reste");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_capture_and_recall() {
        let entry = crate::vst::essai::gain();
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&entry).unwrap();
        rack.add_plugin(&entry).unwrap();
        let gain = |r: &Rack, i: usize| f64::from_le_bytes(r.chains[0].plugins[i].get_states().0[..8].try_into().unwrap());

        assert_eq!(gain(&rack, 0), 1.0);
        rack.snapshot_new(); // A : 1.0 / 1.0
        rack.chains[0].plugins[0].set_states(&0.3f64.to_le_bytes(), &[]);
        rack.set_bypass(0, 1, true);
        rack.snapshot_new(); // B : 0.3 / 1.0 (bypass)
        assert_eq!(rack.session.snapshots.len(), 2);

        rack.snapshot_recall(0);
        assert_eq!(gain(&rack, 0), 1.0);
        assert!(!rack.chains[0].plugins[1].flags.bypass.load(Ordering::Relaxed));
        rack.snapshot_recall(1);
        assert!((gain(&rack, 0) - 0.3).abs() < 1e-12);
        assert!(rack.chains[0].plugins[1].flags.bypass.load(Ordering::Relaxed));

        // Réordonnancement puis rappel : les snapshots suivent les plugins, pas les positions.
        let first = rack.chains[0].plugins[0].uid;
        rack.move_to(0, first, 1);
        rack.snapshot_recall(0);
        assert_eq!(gain(&rack, 1), 1.0);

        // Les scènes suivent aussi un plugin d'un autre rack.
        rack.add_rack().unwrap();
        rack.add_plugin(&entry).unwrap();
        rack.snapshot_new();
        rack.chains[1].plugins[0].set_states(&0.7f64.to_le_bytes(), &[]);
        rack.snapshot_recall(2);
        assert_eq!(f64::from_le_bytes(rack.chains[1].plugins[0].get_states().0[..8].try_into().unwrap()), 1.0);
        rack.remove_rack(1).unwrap();

        // Suppression d'un plugin : le rappel ignore l'entrée manquante.
        rack.remove_plugin(0, 0);
        rack.snapshot_recall(1);
        assert_eq!(rack.chains[0].plugins.len(), 1);

        // Un plugin introuvable au rechargement reste dans la session.
        rack.save();
        let mut ghost = rack.session.racks[0].slots.first().cloned().unwrap();
        ghost.uid = 999;
        ghost.entry.path = "/nulle/part/Absent.vst3".into();
        let mut with_ghost = rack.session.clone();
        with_ghost.racks[0].slots.push(ghost);
        let mut r3 = Rack::new(with_ghost);
        r3.restore();
        r3.save();
        assert!(r3.session.racks[0].slots.iter().any(|s| s.uid == 999), "plugin manquant effacé de la session");
        assert!(r3.next_uid() > 999, "identifiant réutilisé");
        drop(r3);

        // Sauvegarde puis rechargement complet de la session.
        rack.save();
        let saved = rack.session.clone();
        drop(rack);
        let mut rack2 = Rack::new(saved);
        rack2.restore();
        assert_eq!(rack2.chains[0].plugins.len(), 1);
        assert!((gain(&rack2, 0) - 0.3).abs() < 1e-12);
    }
}

#[cfg(test)]
mod conducteur {
    use super::*;
    use crate::control::{Binding, Trigger, ANY_DEVICE};

    /// Quatre scènes A, B, C, D ; `active` vient d'être rappelée.
    fn rack_abcd(active: usize) -> Rack {
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&crate::vst::essai::gain()).unwrap();
        for name in ["A", "B", "C", "D"] {
            rack.snapshot_new();
            rack.session.snapshots.last_mut().unwrap().name = name.into();
        }
        rack.snapshot_recall(active);
        rack
    }

    fn current(rack: &Rack) -> Option<&str> {
        rack.session.active_snapshot.map(|k| rack.session.snapshots[k].name.as_str())
    }

    fn order(rack: &Rack) -> String {
        rack.session.snapshots.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn moving_scenes_never_loses_the_current_one() {
        // (scène en cours, déplacement, ordre obtenu, scène que GO rappelle ensuite)
        for (active, from, to, after, go) in [
            (1, 1, 3, "ACDB", None),
            (1, 1, 2, "ACBD", Some("D")),
            (1, 3, 0, "DABC", Some("C")),
            (1, 0, 3, "BCDA", Some("C")),
            (1, 3, 2, "ABDC", Some("D")),
            (2, 0, 1, "BACD", Some("D")),
        ] {
            let mut rack = rack_abcd(active);
            let was = current(&rack).unwrap().to_string();
            rack.snapshot_move(from, to);
            assert_eq!(order(&rack), after);
            assert_eq!(current(&rack), Some(was.as_str()), "{active} {from}->{to}");
            rack.scene_next();
            assert_eq!(current(&rack), go.or(Some(was.as_str())), "GO après {from}->{to}");
        }
    }

    #[test]
    fn after_deleting_the_current_scene_go_calls_the_one_that_followed() {
        for (active, go, previous) in [(0, Some("B"), None), (1, Some("C"), Some("A")), (3, None, Some("C"))] {
            let mut rack = rack_abcd(active);
            rack.snapshot_delete(active);
            assert_eq!(current(&rack), None, "les racks ne sont plus ceux d'une scène du conducteur");
            rack.scene_next();
            assert_eq!(current(&rack), go, "GO, scène {active} supprimée");
            let mut rack = rack_abcd(active);
            rack.snapshot_delete(active);
            rack.scene_previous();
            assert_eq!(current(&rack), previous, "Précédente, scène {active} supprimée");
        }
        // La place est gardée quand le conducteur bouge encore avant le GO.
        let mut rack = rack_abcd(1);
        rack.snapshot_delete(1); // A | C D
        rack.snapshot_delete(0); // | C D
        rack.snapshot_move(1, 0); // | D C
        rack.scene_next();
        assert_eq!(current(&rack), Some("D"));
    }

    #[test]
    fn one_click_sets_what_a_scene_changes_on_a_whole_rack() {
        let mut rack = rack_abcd(0);
        let entry = crate::vst::essai::gain();
        rack.add_plugin(&entry).unwrap(); // absent de la scène
        rack.add_plugin(&entry).unwrap(); // protégé
        rack.add_rack().unwrap();
        rack.add_plugin(&entry).unwrap();
        rack.snapshot_update(1);
        rack.set_recall_safe(rack.chains[0].plugins[2].uid, true);
        rack.snapshot_set_rack_scope(0, rack.chains[0].id, Scope::BypassOnly);
        let scopes = |rack: &Rack, idx: usize| -> Vec<Option<Scope>> {
            let s = &rack.session.snapshots[idx];
            rack.all_plugins().map(|p| s.entries.iter().find(|e| e.uid == p.uid).map(|e| e.scope)).collect()
        };
        assert_eq!(scopes(&rack, 0), [Some(Scope::BypassOnly), Some(Scope::BypassOnly), None, None]);
        assert_eq!(scopes(&rack, 1), [Some(Scope::Full); 4], "les autres scènes ne bougent pas");
        rack.snapshot_set_rack_scope(1, rack.chains[0].id, Scope::Ignore);
        assert_eq!(scopes(&rack, 1), [Some(Scope::Ignore), Some(Scope::Ignore), Some(Scope::Full), Some(Scope::Full)]);
    }

    #[test]
    fn what_go_changes_is_known_even_when_no_scene_is_current() {
        let mut rack = rack_abcd(0);
        rack.chains[0].plugins[0].set_states(&0.3f64.to_le_bytes(), &[]);
        rack.snapshot_update(1); // B : 0.3, en cours
        let changes = |rack: &Rack, idx: usize| rack.changes_settings(&rack.session.snapshots[idx].entries[0]);
        assert_eq!((changes(&rack, 1), changes(&rack, 2)), (false, true));
        rack.snapshot_delete(1);
        assert!(changes(&rack, 1), "C remet le gain à 1.0");
        rack.chains[0].plugins[0].set_states(&1.0f64.to_le_bytes(), &[]);
        rack.save();
        assert!(!changes(&rack, 1), "déjà à 1.0");
    }

    /// « Au GO, ça change » et « Modifiée » partent de ce qu'on entend, pas de la scène enregistrée.
    #[test]
    fn what_go_changes_follows_the_knob_that_was_turned() {
        use vst3::Steinberg::Vst::IComponentHandlerTrait;
        let mut rack = rack_abcd(0); // A, B, C, D : les mêmes réglages
        let changes = |rack: &Rack, idx: usize| rack.changes_settings(&rack.session.snapshots[idx].entries[0]);
        assert!(!changes(&rack, 1) && !rack.scene_modified());
        // Un bouton tourné dans la fenêtre du plugin.
        let shared = rack.chains[0].plugins[0].shared.clone();
        unsafe { crate::vst::host_objects::ComponentHandler { shared }.performEdit(0, 0.25) };
        rack.chains[0].plugins[0].set_states(&0.25f64.to_le_bytes(), &[]);
        rack.tick();
        assert!(changes(&rack, 1) && rack.scene_modified(), "tout de suite, sans attendre la sauvegarde");
        rack.save();
        assert!(changes(&rack, 1) && rack.scene_modified());
        // Rappelée : comme enregistrée. Le mélange et le bypass comptent aussi.
        rack.snapshot_recall(0);
        assert!(!changes(&rack, 1) && !rack.scene_modified());
        let uid = rack.chains[0].plugins[0].uid;
        rack.set_gain(Gain::Mix(uid), 0.5);
        assert!(changes(&rack, 1) && rack.scene_modified());
        rack.snapshot_update(0);
        assert!(changes(&rack, 1) && !rack.scene_modified(), "remplacée");
        rack.chains[0].plugins[0].flags.bypass.store(true, Ordering::Relaxed);
        assert!(rack.scene_modified());
        // Un plugin protégé, ou que la scène ignore, ne la modifie pas.
        rack.session.recall_safe.push(uid);
        assert!(!rack.scene_modified());
    }

    #[test]
    fn a_learnt_command_follows_its_scene() {
        let cc = |cc: u8, target: Target| Binding { trigger: Trigger::Cc { ch: 0, cc }, target, dev: ANY_DEVICE };
        let called = |rack: &Rack, cc: u8| match control::find(&rack.session.midi_bindings, 7, Trigger::Cc { ch: 0, cc }) {
            Some(Target::Scene(k)) => rack.session.snapshots.get(k).map(|s| s.name.clone()),
            _ => None,
        };
        let mut rack = rack_abcd(0);
        rack.session.midi_bindings = vec![cc(30, Target::Scene(1)), cc(31, Target::Scene(3)), cc(80, Target::Next)];
        rack.snapshot_move(3, 0);
        assert_eq!((called(&rack, 30).as_deref(), called(&rack, 31).as_deref()), (Some("B"), Some("D")));
        rack.snapshot_delete(2); // B
        assert_eq!((called(&rack, 30), called(&rack, 31).as_deref()), (None, Some("D")), "la commande d'une scène supprimée ne rappelle pas sa voisine");
        assert_eq!(rack.session.midi_bindings.len(), 2, "GO garde la sienne");
    }
}

#[cfg(test)]
mod cid_tests {
    use crate::vst::plugin::PluginInstance;

    /// moduleinfo.json peut écrire l'identifiant dans l'ordre « COM » :
    /// le plugin doit se charger dans les deux cas.
    #[test]
    fn loads_with_raw_or_com_ordered_cid() {
        let mut e = crate::vst::essai::gain();
        assert!(PluginInstance::load(&e, 1).is_ok());
        let raw = crate::vst::hex_to_tuid(&e.cid).unwrap();
        e.cid = crate::vst::tuid_to_hex(&crate::vst::com_swapped(&raw));
        assert!(PluginInstance::load(&e, 2).is_ok(), "ordre COM refusé");
    }
}

#[cfg(test)]
mod stress {
    use super::*;
    use crate::vst::essai;
    use std::sync::atomic::Ordering;

    /// Générateur pseudo-aléatoire déterministe (rejouable à l'identique).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n.max(1)
        }
    }

    impl Rack {
        pub(super) fn start_fake(&mut self) {
            let mut dsps = Vec::new();
            for k in 0..self.chains.len() {
                let route = self.route_of(k);
                let ch = &mut self.chains[k];
                let slots = ch.plugins.iter_mut().map(|p| Box::new(p.activate(48_000.0, 4096).unwrap())).collect();
                dsps.push(RackDsp::new(ch.id, ch.controls.clone(), route, slots, 4096));
            }
            self.engine.start_fake(48_000, 128, dsps);
            for k in 0..self.chains.len() {
                self.send_order(k);
            }
        }
    }

    /// Des milliers d'opérations aléatoires pendant que le thread audio tourne.
    #[test]
    fn random_operations_while_audio_runs() {
        let ops: usize = std::env::var("RACKLIVE_STRESS_OPS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
        let seed: u64 = std::env::var("RACKLIVE_STRESS_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(42);
        let entry = crate::vst::essai::gain();
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&entry).unwrap();
        rack.start_fake();
        let mut rng = Lcg(seed);
        let mut counts = [0usize; 11];
        for _ in 0..ops {
            let k = rack.cur();
            let n = rack.chains[k].plugins.len();
            let op = rng.next(11);
            counts[op] += 1;
            match op {
                0 if n < 12 => {
                    rack.add_plugin_at(&entry, rng.next(n + 1)).unwrap();
                }
                1 if n > 0 => rack.remove_plugin(k, rng.next(n)),
                2 if n > 1 => {
                    let uid = rack.chains[k].plugins[rng.next(n)].uid;
                    rack.move_to(k, uid, rng.next(n));
                }
                3 if n > 0 => {
                    let i = rng.next(n);
                    let b = rack.chains[k].plugins[i].flags.bypass.load(Ordering::Relaxed);
                    rack.set_bypass(k, i, !b);
                }
                4 => rack.snapshot_new(),
                5 if !rack.session.snapshots.is_empty() => {
                    let s = rng.next(rack.session.snapshots.len());
                    rack.snapshot_recall(s)
                }
                6 if n > 0 => {
                    // Bouton tourné dans l'interface d'un plugin.
                    let i = rng.next(n);
                    let v = rng.next(1000) as f64 / 1000.0;
                    let _ = rack.chains[k].plugins[i].shared.to_audio.lock().push((0, v));
                }
                7 if rack.session.snapshots.len() > 3 => {
                    let s = rng.next(rack.session.snapshots.len());
                    rack.snapshot_delete(s)
                }
                // Racks : ajout, retrait, changement de rack affiché, éteint/allumé.
                8 if rack.chains.len() < 4 => {
                    rack.add_rack().unwrap();
                }
                9 if rack.chains.len() > 1 => rack.remove_rack(rng.next(rack.chains.len())).unwrap(),
                10 => {
                    let r = rng.next(rack.chains.len());
                    rack.set_current(r);
                    let on = !rack.session.racks[r].on;
                    rack.set_rack_on(r, on);
                }
                _ => rack.tick(),
            }
            // Invariants : identifiants uniques, aucun plugin bloqué hors du thread audio.
            let mut uids: Vec<u64> = rack.all_plugins().map(|p| p.uid).collect();
            let total = uids.len();
            uids.sort();
            uids.dedup();
            assert_eq!(uids.len(), total, "identifiant en double");
            assert_eq!(rack.chains.len(), rack.session.racks.len());
        }
        rack.tick();
        assert!(rack.zombies.is_empty(), "{} plugin(s) jamais rendu(s) par le thread audio", rack.zombies.len());
        let cbs = rack.engine.meters.callbacks.load(Ordering::Relaxed);
        assert!(cbs > 100, "le thread audio n'a presque pas tourné ({cbs} callbacks)");
        assert!(rack.engine.stop_fake(), "sortie audio invalide (NaN/infini)");
        for ch in rack.chains.iter_mut() {
            for p in ch.plugins.iter_mut() {
                p.deactivate();
            }
        }
        eprintln!("graine {seed} : opérations {counts:?}, {cbs} callbacks audio, racks à la fin : {}", rack.chains.len());
    }
    // --- Accidents ---

    fn saved_state(rack: &Rack, i: usize) -> f64 {
        f64::from_le_bytes(unb64(&rack.session.racks[0].slots[i].comp)[..8].try_into().unwrap())
    }

    /// Un plugin plante pendant la sauvegarde : ses derniers réglages restent, les autres sont sauvés.
    #[test]
    fn crash_while_saving_loses_nothing() {
        let entry = essai::gain();
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&entry).unwrap();
        rack.add_plugin(&entry).unwrap();
        rack.chains[0].plugins[0].set_states(&essai::state(0.7, essai::ON_GET_STATE), &[]);
        rack.chains[0].plugins[1].set_states(&essai::state(0.2, 0), &[]);
        for _ in 0..2 {
            rack.save();
            assert_eq!((saved_state(&rack, 0), saved_state(&rack, 1)), (0.7, 0.2));
        }
        assert!(rack.chains[0].plugins[0].flags.crashed());
        rack.tick();
        assert!(rack.journal.iter().any(|(_, m)| m.contains("a planté (accès mémoire interdit)")), "noté dans le journal");
        // Une scène rappelée pendant ce temps garde ses réglages pour le rechargement.
        rack.chains[0].plugins[0].set_states(&essai::state(0.4, 0), &[]);
        rack.save();
        assert_eq!(saved_state(&rack, 0), 0.4);
        drop(rack);
        assert_eq!(essai::calls_after_crash(), 0);
    }

    /// Un plugin qui plante au chargement est mis de côté, sans bloquer la session.
    #[test]
    fn crash_on_load_is_set_aside_and_kept_in_the_session() {
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&essai::gain()).unwrap();
        assert!(rack.add_plugin(&essai::crash_on_load()).is_err(), "à l'ajout : refusé avec un message");
        let mut slots = rack.session.racks[0].slots.clone();
        slots.insert(0, SlotConfig { uid: 77, entry: essai::crash_on_load(), ..slots[0].clone() });
        let mut session = rack.session.clone();
        session.racks[0].slots = slots;
        let mut rack = Rack::new(session);
        rack.restore();
        assert_eq!(rack.chains[0].plugins.len(), 1, "l'autre est bien là");
        rack.save();
        assert_eq!(rack.session.racks[0].slots[0].uid, 77, "celui qui plante reste dans la session, à sa place");
        assert_eq!(rack.session.racks[0].slots.len(), 2);
    }

    /// RÉESSAYER : le plugin mis de côté reprend sa place et ses réglages ; s'il échoue encore, il y reste.
    #[test]
    fn a_plugin_set_aside_can_be_tried_again() {
        let (mut rack, ids) = with_a_missing_one();
        rack.chains[0].aside.push(ids[1]);
        rack.reload_aside(ids[1]);
        assert!(rack.chains[0].is_aside(ids[1]) && rack.failure.is_some(), "il plante encore : gardé de côté, et on le dit");
        rack.chains[0].missing[0].1.entry = essai::gain();
        rack.chains[0].missing[0].1.mix = 0.4;
        rack.reload_aside(ids[1]);
        assert!(rack.chains[0].missing.is_empty() && !rack.chains[0].is_aside(ids[1]));
        assert_eq!(shown(&rack), ids, "à sa place");
        assert!((rack.chains[0].plugins[1].mix() - 0.4).abs() < 1e-4, "avec ses réglages");
        assert_eq!(kept(&mut rack), ids);
    }

    /// Un rack « a, b, c » où b est introuvable, et l'identifiant de chacun.
    fn with_a_missing_one() -> (Rack, [u64; 3]) {
        let mut rack = Rack::new(Session::default());
        for _ in 0..3 {
            rack.add_plugin(&essai::gain()).unwrap();
        }
        let ids = [0, 1, 2].map(|i| rack.chains[0].plugins[i].uid);
        let mut session = rack.session.clone();
        session.racks[0].slots[1].entry = essai::crash_on_load();
        let mut rack = Rack::new(session);
        rack.restore();
        assert_eq!((rack.chains[0].plugins.len(), rack.chains[0].missing.len()), (2, 1));
        (rack, ids)
    }

    fn shown(rack: &Rack) -> Vec<u64> {
        rack.chains[0].places().iter().map(|p| rack.chains[0].uid_at(*p)).collect()
    }

    fn kept(rack: &mut Rack) -> Vec<u64> {
        rack.save();
        rack.session.racks[0].slots.iter().map(|s| s.uid).collect()
    }

    /// Glissé depuis la bibliothèque : le plugin se monte à la place choisie, et le son suit cet ordre.
    #[test]
    fn a_plugin_is_added_at_the_chosen_place() {
        let mut rack = Rack::new(Session::default());
        let a = rack.add_plugin(&essai::gain()).unwrap();
        let b = rack.add_plugin(&essai::gain()).unwrap();
        let first = rack.add_plugin_at(&essai::gain(), 0).unwrap();
        let mid = rack.add_plugin_at(&essai::gain(), 2).unwrap();
        let last = rack.add_plugin_at(&essai::gain(), 99).unwrap();
        assert_eq!(shown(&rack), [first, a, mid, b, last]);
        assert_eq!(kept(&mut rack), [first, a, mid, b, last]);
    }

    /// Un plugin introuvable se voit à sa place et n'en bouge pas quand on ajoute, déplace ou retire les autres.
    #[test]
    fn a_missing_plugin_keeps_its_place_among_the_others() {
        let (mut rack, [a, b, c]) = with_a_missing_one();
        assert_eq!(shown(&rack), [a, b, c]);
        let d = rack.add_plugin_at(&essai::gain(), 1).unwrap();
        assert_eq!(shown(&rack), [a, d, b, c]);
        let e = rack.add_plugin_at(&essai::gain(), 3).unwrap();
        assert_eq!(shown(&rack), [a, d, b, e, c]);
        rack.remove_plugin(0, 0);
        assert_eq!(shown(&rack), [d, b, e, c]);
        rack.move_to(0, c, 0);
        assert_eq!(shown(&rack), [c, d, b, e]);
        // Juste au-dessus de l'introuvable : l'ordre du son ne change pas, celui de l'écran si.
        rack.move_to(0, e, 2);
        assert_eq!(shown(&rack), [c, d, e, b]);
        rack.move_to(0, b, 0);
        assert_eq!(shown(&rack), [b, c, d, e]);
        rack.move_to(0, e, 1);
        assert_eq!(shown(&rack), [b, e, c, d]);
        assert_eq!(kept(&mut rack), [b, e, c, d]);
    }

    /// RETIRER sur un introuvable : il quitte la session, avec sa commande MIDI et sa protection.
    #[test]
    fn a_missing_plugin_can_be_removed() {
        let (mut rack, [a, b, c]) = with_a_missing_one();
        rack.set_recall_safe(b, true);
        rack.session.midi_bindings = vec![crate::control::Binding { trigger: crate::control::Trigger::Key('G'), target: Target::Bypass(b), dev: 0 }];
        rack.remove_missing(0, b);
        assert_eq!(shown(&rack), [a, c]);
        assert_eq!(kept(&mut rack), [a, c]);
        assert!(!rack.is_recall_safe(b) && rack.session.midi_bindings.is_empty());
        rack.remove_missing(0, a);
        assert_eq!(shown(&rack), [a, c], "un plugin chargé ne se retire pas par là");
    }

    /// COPIER un rack : un plugin mis de côté l'est aussi dans la copie, sinon l'analyse le rechargerait.
    #[test]
    fn copying_a_rack_keeps_a_plugin_left_out() {
        let (mut rack, [_, b, _]) = with_a_missing_one();
        rack.chains[0].aside.push(b);
        let c = rack.duplicate_rack(0).unwrap();
        let ch = &rack.chains[c];
        assert!(ch.is_aside(ch.missing[0].1.uid));
    }

    /// COPIER un rack : la copie garde aussi l'introuvable, à sa place, sous un autre identifiant.
    #[test]
    fn copying_a_rack_copies_its_missing_plugins() {
        let (mut rack, ids) = with_a_missing_one();
        let k = rack.duplicate_rack(0).unwrap();
        let ch = &rack.chains[k];
        assert!(matches!(ch.places()[..], [Place::Plugin(0), Place::Missing(0), Place::Plugin(1)]));
        assert!(!ids.contains(&ch.missing[0].1.uid));
        let mut all: Vec<u64> = ch.places().iter().map(|p| ch.uid_at(*p)).collect();
        all.dedup();
        assert_eq!(all.len(), 3);
    }

    /// RÉESSAYER sur un plugin planté : il est rechargé à neuf, avec ses réglages, et rejoue.
    #[test]
    fn retry_reloads_a_crashed_plugin_with_its_settings() {
        let entry = essai::gain();
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&entry).unwrap();
        rack.add_plugin(&entry).unwrap();
        rack.chains[0].plugins[0].set_states(&essai::state(0.3, 0), &[]);
        rack.start_fake();
        rack.save();
        let uid = rack.chains[0].plugins[0].uid;
        let _ = rack.chains[0].plugins[0].shared.to_audio.lock().push((essai::TRAP_PARAM, essai::trap_value(essai::NULL_READ)));
        let wait = |what: &str, f: &dyn Fn() -> bool| {
            let t0 = Instant::now();
            while !f() {
                assert!(t0.elapsed() < Duration::from_secs(5), "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let flags = rack.chains[0].plugins[0].flags.clone();
        wait("le plugin aurait dû planter", &|| flags.crashed());
        rack.tick();
        rack.reset_fault(0, 0);
        let p = &rack.chains[0].plugins[0];
        assert_eq!(p.uid, uid, "les scènes et le MIDI le retrouvent");
        assert!(!p.flags.crashed() && !p.flags.faulted.load(Ordering::Relaxed));
        assert_eq!(f64::from_le_bytes(p.get_states().0[..8].try_into().unwrap()), 0.3);
        let flags = p.flags.clone();
        wait("il devrait rejouer", &|| flags.process_calls.load(Ordering::Relaxed) > 5);
        assert!(rack.engine.stop_fake());
    }

    /// Un bouton tourné dans la fenêtre d'un plugin est sauvegardé tout seul.
    #[test]
    fn a_knob_turned_in_a_plugin_window_is_saved() {
        use vst3::Steinberg::Vst::IComponentHandlerTrait;
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&essai::gain()).unwrap();
        rack.tick();
        assert!(!rack.dirty);
        let shared = rack.chains[0].plugins[0].shared.clone();
        unsafe { crate::vst::host_objects::ComponentHandler { shared }.performEdit(0, 0.25) };
        rack.last_autosave = Instant::now() - Duration::from_secs(30);
        rack.tick();
        assert!(rack.dirty, "à sauver, mais pas pendant que le bouton tourne");
        rack.last_edit = Instant::now() - Duration::from_secs(3);
        rack.tick();
        assert!(!rack.dirty, "sauvé dès que ça ne bouge plus");
    }
    /// Carte débranchée en plein concert, démarrage automatique ou non : Rack Live réessaie
    /// jusqu'à son retour. L'utilisateur qui arrête le son lui-même n'est pas contredit.
    #[test]
    fn a_lost_card_is_retried_until_the_user_stops() {
        for internal in [false, true] {
            let mut rack = Rack::new(Session::default());
            rack.session.audio.host = "Carte d'essai".into(); // aucun vrai pilote ne s'ouvre
            rack.session.audio.autostart = false;
            rack.add_plugin(&essai::gain()).unwrap();
            rack.start_fake();
            if internal {
                rack.engine.meters.broken.store(true, Ordering::Release);
            } else {
                *rack.engine.error.lock() = Some("débranchée".into());
            }
            rack.tick();
            assert!(!rack.engine.is_running());
            assert!(rack.journal.iter().any(|(_, m)| m.starts_with("Le son s'est coupé")));
            for _ in 0..3 {
                assert!(rack.last_restart_try.is_some(), "un nouvel essai est prévu");
                rack.last_restart_try = Some(Instant::now() - Duration::from_secs(10));
                rack.tick();
            }
            assert_eq!(rack.retry_delay, Duration::from_secs(3));
            assert!(!rack.engine.meters.broken.load(Ordering::Relaxed), "remis à zéro");
            assert_eq!(rack.audio_off(), Some(AudioOff::Retrying));
            rack.stop_by_user();
            assert!(rack.last_restart_try.is_none());
            assert_eq!(rack.audio_off(), Some(AudioOff::ByUser));
            rack.start_fake();
            assert_eq!(rack.audio_off(), None);
        }
    }
    /// Un plugin gèle Rack Live en se chargeant, l'utilisateur finit la tâche et rouvre : sans
    /// cela, le même plugin regèlerait tout, et Rack Live ne s'ouvrirait plus jamais.
    #[test]
    fn a_plugin_that_froze_the_loading_is_left_out_at_the_next_launch() {
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&essai::gain()).unwrap();
        rack.add_plugin(&essai::gain()).unwrap();
        let (frozen, fine) = (rack.chains[0].plugins[0].uid, rack.chains[0].plugins[1].uid);
        rack.save();
        let saved = rack.session.clone();
        crate::gardien::pretend(Some(crate::gardien::Resume {
            count: 0,
            doing: crate::gardien::Doing { plugin: Some(frozen), ..Default::default() },
            crash: None,
        }));
        let mut again = Rack::new(saved);
        again.begin_restore();
        while again.restore_step() > 0 {}
        crate::gardien::pretend(None);
        assert_eq!(again.chains[0].plugins.iter().map(|p| p.uid).collect::<Vec<_>>(), [fine], "l'autre plugin est là");
        assert!(again.journal.iter().any(|(_, m)| m.contains("mis de côté")));
        again.save();
        assert_eq!(again.session.racks[0].slots.iter().map(|s| s.uid).collect::<Vec<_>>(), [frozen, fine], "gardé dans la session, à sa place");
    }

    /// Disque plein ou dossier refusé : l'ancienne session reste, et Rack Live réessaie.
    #[test]
    fn a_failed_save_is_retried() {
        let mut rack = Rack::new(Session::default());
        rack.save();
        let p = session::session_path();
        let before = std::fs::read(&p).unwrap();
        let wall = p.with_extension("json.tmp");
        std::fs::create_dir(&wall).unwrap(); // un dossier à la place du fichier : écriture impossible
        rack.session.racks[0].name = "Chant".into();
        for _ in 0..3 {
            rack.save();
        }
        assert_eq!(std::fs::read(&p).unwrap(), before, "l'ancienne session est intacte");
        let told = rack.journal.iter().filter(|(_, m)| m.starts_with("Échec de la sauvegarde")).count();
        assert_eq!(told, 1, "dit une fois, pas à chaque essai");
        std::fs::remove_dir(&wall).unwrap();
        rack.last_edit = Instant::now() - Duration::from_secs(60);
        rack.last_autosave = Instant::now() - Duration::from_secs(20);
        rack.tick();
        assert_eq!(session::read_json::<Session>(&p).unwrap().racks[0].name, "Chant", "sauvé dès que c'est possible");
    }

    /// À lancer seul (`--ignored`) : un plugin qui ne rend jamais la main est repéré.
    #[test]
    #[ignore]
    fn a_plugin_that_never_returns_is_seen() {
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&essai::gain()).unwrap();
        rack.start_fake();
        let uid = rack.chains[0].plugins[0].uid;
        assert_eq!(crate::gardien::watch_for(Duration::from_millis(500)), None, "tout va bien");
        let _ = rack.chains[0].plugins[0].shared.to_audio.lock().push((essai::TRAP_PARAM, essai::trap_value(essai::STUCK)));
        assert_eq!(crate::gardien::watch_for(Duration::from_secs(8)), Some(uid));
        essai::release_stuck();
        assert!(rack.engine.stop_fake());
    }
}
