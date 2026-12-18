//! Le « rack » : la chaîne de plugins, le moteur audio, les snapshots et la
//! sauvegarde. Toute la logique est ici ; l'interface ne fait qu'appeler ces méthodes.

use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};

use crate::engine::{AudioSettings, Command, Engine, MAX_CHAIN};
use crate::control::{self, Target};
use crate::session::{self, b64, unb64, Scope, Session, SlotConfig, SnapEntry, Snapshot};
use crate::vst::module::ClassEntry;
use crate::vst::plugin::{AudioSlot, PluginInstance};

use std::sync::atomic::Ordering;
use vst3::Steinberg::Vst::RestartFlags_;

pub struct Rack {
    pub engine: Engine,
    pub plugins: Vec<PluginInstance>,
    pub session: Session,
    pub log: Vec<(Instant, String)>,
    /// Événements datés (heure, message), aussi écrits dans journal.txt.
    pub journal: std::collections::VecDeque<(String, String)>,
    /// Coupures audio déjà notées dans le journal.
    cuts_logged: u32,
    last_cuts_note: Instant,
    /// Plugins retirés dont le slot audio n'est pas encore revenu.
    zombies: Vec<PluginInstance>,
    last_restart_try: Option<Instant>,
    retry_delay: Duration,
    last_autosave: Instant,
    dirty: bool,
    /// Plugins de la session encore à recharger (rechargement progressif au démarrage).
    restore_queue: std::collections::VecDeque<SlotConfig>,
    pub restore_total: usize,
    /// Plugins introuvables au démarrage : gardés dans la session, jamais effacés.
    missing: Vec<SlotConfig>,
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -60.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

fn plural(n: usize) -> &'static str {
    if n > 1 {
        "s"
    } else {
        ""
    }
}

/// Faut-il recharger l'état d'un plugin pour qu'il corresponde à la scène ?
/// Un état vide dans la scène ne change rien (le plugin ne l'a pas fourni à la capture).
pub fn needs_reload(scene_comp: &[u8], scene_ctrl: &[u8], cur_comp: &[u8], cur_ctrl: &[u8]) -> bool {
    (!scene_comp.is_empty() && scene_comp != cur_comp) || (!scene_ctrl.is_empty() && scene_ctrl != cur_ctrl)
}

impl Rack {
    pub fn new(session: Session) -> Rack {
        let mut r = Rack {
            engine: Engine::new(),
            plugins: Vec::new(),
            session,
            log: Vec::new(),
            journal: Default::default(),
            cuts_logged: 0,
            last_cuts_note: Instant::now(),
            zombies: Vec::new(),
            last_restart_try: None,
            retry_delay: Duration::from_secs(3),
            last_autosave: Instant::now(),
            dirty: false,
            restore_queue: Default::default(),
            restore_total: 0,
            missing: Vec::new(),
        };
        r.apply_gains();
        r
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

    /// Message passager (progression) : affiché, mais pas noté dans le journal.
    pub fn status(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        log::info!("{m}");
        self.log.push((Instant::now(), m));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    fn next_uid(&mut self) -> u64 {
        let used: Vec<u64> = self.plugins.iter().map(|p| p.uid).chain(self.missing.iter().map(|m| m.uid)).collect();
        let mut u = self.session.next_uid.max(1);
        while used.contains(&u) {
            u += 1;
        }
        self.session.next_uid = u + 1;
        u
    }

    pub fn apply_gains(&mut self) {
        let c = &self.engine.controls;
        c.in_gain.store(db_to_gain(self.session.in_gain_db).to_bits(), Ordering::Relaxed);
        c.out_gain.store(db_to_gain(self.session.out_gain_db).to_bits(), Ordering::Relaxed);
    }

    // -----------------------------------------------------------------------
    // Session
    // -----------------------------------------------------------------------

    /// Prépare le rechargement de la chaîne enregistrée (un plugin par appel de `restore_step`).
    pub fn begin_restore(&mut self) {
        self.restore_queue = self.session.slots.clone().into();
        self.restore_total = self.restore_queue.len();
    }

    pub fn is_restoring(&self) -> bool {
        !self.restore_queue.is_empty()
    }

    /// Recharge le plugin suivant. Renvoie le nombre restant.
    pub fn restore_step(&mut self) -> usize {
        if let Some(sc) = self.restore_queue.pop_front() {
            match PluginInstance::load(&sc.entry, sc.uid) {
                Ok(inst) => {
                    inst.flags.bypass.store(sc.bypass, Ordering::Relaxed);
                    inst.set_states(&unb64(&sc.comp), &unb64(&sc.ctrl));
                    self.plugins.push(inst);
                }
                Err(e) => {
                    self.info(format!("{} introuvable ({e:#}) : gardé dans la session", sc.entry.name));
                    self.missing.push(sc);
                }
            }
            if self.restore_queue.is_empty() {
                let max_uid = self.plugins.iter().map(|p| p.uid).chain(self.missing.iter().map(|m| m.uid)).max();
                self.session.next_uid = self.session.next_uid.max(max_uid.map_or(1, |u| u + 1));
            }
        }
        self.restore_queue.len()
    }

    /// Recharge toute la chaîne d'un coup (tests).
    #[cfg(test)]
    pub fn restore(&mut self) {
        self.begin_restore();
        while self.restore_step() > 0 {}
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn save(&mut self) {
        if self.is_restoring() {
            // Session pas encore entièrement rechargée : on n'écrase rien.
            return;
        }
        self.session.slots = self
            .plugins
            .iter()
            .map(|p| {
                let (c, k) = p.get_states();
                SlotConfig {
                    uid: p.uid,
                    entry: p.entry.clone(),
                    bypass: p.flags.bypass.load(Ordering::Relaxed),
                    comp: b64(&c),
                    ctrl: b64(&k),
                }
            })
            .chain(self.missing.iter().cloned())
            .collect();
        if let Err(e) = session::write_json(&session::session_path(), &self.session) {
            self.info(format!("Échec de la sauvegarde : {e:#}"));
        }
        self.dirty = false;
        self.last_autosave = Instant::now();
    }

    // -----------------------------------------------------------------------
    // Audio
    // -----------------------------------------------------------------------

    pub fn start_audio(&mut self) -> Result<()> {
        self.stop_audio();
        let settings = self.session.audio.clone();
        // Si le pilote refuse la taille de tampon demandée, on réessaie avec la sienne.
        let mut attempts = vec![settings.clone()];
        if settings.buffer != 0 {
            attempts.push(AudioSettings { buffer: 0, ..settings.clone() });
        }
        let mut last_err = anyhow!("aucun essai");
        for (k, s) in attempts.into_iter().enumerate() {
            match self.try_start(&s) {
                Ok(()) => {
                    if k > 0 {
                        self.info("Le pilote a refusé la taille de tampon demandée : tampon automatique utilisé");
                    }
                    return Ok(());
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn try_start(&mut self, settings: &AudioSettings) -> Result<()> {
        let neg = self.engine.negotiate(settings)?;
        for note in neg.notes.clone() {
            self.info(note);
        }
        let mut slots: Vec<Box<AudioSlot>> = Vec::new();
        let mut errors = Vec::new();
        for p in self.plugins.iter_mut().take(MAX_CHAIN) {
            match p.activate(neg.sample_rate as f64, neg.max_block) {
                Ok(s) => slots.push(Box::new(s)),
                Err(e) => errors.push(format!("{} : {e:#}", p.entry.name)),
            }
        }
        for e in errors {
            self.info(format!("Plugin non activé — {e}"));
        }
        let desc = format!(
            "Audio démarré : {} vers {} · {} Hz · tampon {}",
            neg.in_device.clone().unwrap_or_else(|| "(pas d'entrée)".into()),
            neg.out_device,
            neg.sample_rate,
            match neg.buffer {
                cpal::BufferSize::Fixed(b) => b.to_string(),
                cpal::BufferSize::Default => "auto".into(),
            }
        );
        if let Err(e) = self.engine.start(neg, settings, slots) {
            for p in self.plugins.iter_mut() {
                p.deactivate();
            }
            return Err(e);
        }
        self.send_order();
        self.info(desc);
        Ok(())
    }

    pub fn stop_audio(&mut self) {
        let was = self.engine.is_running();
        self.engine.stop();
        for p in self.plugins.iter_mut() {
            p.deactivate();
        }
        // Une fois le moteur arrêté, plus aucun slot n'est utilisé.
        self.zombies.clear();
        if was {
            self.info("Audio arrêté");
        }
    }

    pub fn set_audio_settings(&mut self, s: AudioSettings) -> Result<()> {
        self.session.audio = s;
        self.mark_dirty();
        self.start_audio()
    }

    fn send_order(&mut self) {
        let mut arr = [0u64; MAX_CHAIN];
        let n = self.plugins.len().min(MAX_CHAIN);
        for (i, p) in self.plugins.iter().take(n).enumerate() {
            arr[i] = p.uid;
        }
        let _ = self.engine.send(Command::Order(arr, n));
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
            let g = self.engine.collect_garbage();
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

    // -----------------------------------------------------------------------
    // Chaîne
    // -----------------------------------------------------------------------

    pub fn add_plugin(&mut self, entry: &ClassEntry) -> Result<()> {
        if self.plugins.len() >= MAX_CHAIN {
            return Err(anyhow!("chaîne pleine ({MAX_CHAIN} plugins)"));
        }
        let uid = self.next_uid();
        let mut inst = PluginInstance::load(entry, uid)?;
        if let Some(n) = self.engine.running.clone() {
            let slot = inst.activate(n.sample_rate as f64, n.max_block)?;
            if let Err(Command::Insert(s)) = self.engine.send(Command::Insert(Box::new(slot))) {
                drop(s);
                inst.deactivate();
                return Err(anyhow!("le moteur audio est saturé, réessaie"));
            }
        }
        self.info(format!("Ajouté : {}", entry.name));
        self.plugins.push(inst);
        self.send_order();
        self.mark_dirty();
        self.save();
        Ok(())
    }

    pub fn remove_plugin(&mut self, i: usize) {
        if i >= self.plugins.len() {
            return;
        }
        let mut inst = self.plugins.remove(i);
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
        self.session.recall_safe.retain(|u| *u != uid);
        self.session.midi_bindings.retain(|b| b.target != Target::Bypass(uid));
        self.info(format!("Retiré : {name}"));
        self.mark_dirty();
        self.save();
    }

    pub fn move_plugin(&mut self, from: usize, to: usize) {
        if from >= self.plugins.len() || to >= self.plugins.len() || from == to {
            return;
        }
        let p = self.plugins.remove(from);
        self.plugins.insert(to, p);
        self.send_order();
        self.mark_dirty();
    }

    pub fn set_bypass(&mut self, i: usize, b: bool) {
        if let Some(p) = self.plugins.get(i) {
            p.flags.bypass.store(b, Ordering::Relaxed);
            self.mark_dirty();
        }
    }

    pub fn reset_fault(&mut self, i: usize) {
        if let Some(p) = self.plugins.get(i) {
            p.flags.faulted.store(false, Ordering::Relaxed);
            p.flags.nan_events.store(0, Ordering::Relaxed);
        }
    }

    pub fn toggle_editor(&mut self, i: usize, owner: Option<isize>) {
        let Some(p) = self.plugins.get_mut(i) else { return };
        if let Some(ed) = &p.editor {
            if !ed.is_closed() {
                ed.focus();
                return;
            }
        }
        p.editor = None;
        let title = format!("{} — Gaudio Rack Live", p.entry.name);
        let res = match p.controller() {
            Some(c) => crate::editor::EditorWindow::open(c, &title, owner),
            None => Err(anyhow!("ce plugin n'a pas d'interface")),
        };
        match res {
            Ok(ed) => p.editor = Some(ed),
            Err(e) => {
                let n = p.entry.name.clone();
                self.info(format!("Interface de {n} : {e:#}"));
            }
        }
    }

    /// Exécute `f` pendant que le slot audio du plugin `i` est suspendu
    /// (le plugin n'est pas appelé en même temps depuis le thread audio).
    fn with_suspended(&self, i: usize, f: impl FnOnce(&PluginInstance)) {
        let p = &self.plugins[i];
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
    // Snapshots
    // -----------------------------------------------------------------------

    fn capture_one(p: &PluginInstance, scope: Scope) -> SnapEntry {
        let (c, k) = p.get_states();
        SnapEntry { uid: p.uid, bypass: p.flags.bypass.load(Ordering::Relaxed), comp: b64(&c), ctrl: b64(&k), scope }
    }

    fn capture(&self) -> Vec<SnapEntry> {
        self.plugins.iter().map(|p| Self::capture_one(p, Scope::Full)).collect()
    }

    pub fn snapshot_new(&mut self) {
        let n = self.session.snapshots.len() + 1;
        let entries = self.capture();
        self.session.snapshots.push(Snapshot { name: format!("Scène {n}"), entries, note: String::new() });
        self.session.active_snapshot = Some(self.session.snapshots.len() - 1);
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
            s.entries = entries;
            let name = s.name.clone();
            self.session.active_snapshot = Some(idx);
            self.info(format!("Scène « {name} » remplacée par les réglages actuels"));
            self.save();
        }
    }

    pub fn snapshot_delete(&mut self, idx: usize) {
        if idx < self.session.snapshots.len() {
            self.session.snapshots.remove(idx);
            self.session.active_snapshot = match self.session.active_snapshot {
                Some(a) if a == idx => None,
                Some(a) if a > idx => Some(a - 1),
                other => other,
            };
            self.save();
        }
    }

    pub fn snapshot_move(&mut self, from: usize, to: usize) {
        let n = self.session.snapshots.len();
        if from < n && to < n && from != to {
            let s = self.session.snapshots.remove(from);
            self.session.snapshots.insert(to, s);
            self.session.active_snapshot = None;
            self.save();
        }
    }

    /// Rappel d'une scène. Seuls les plugins dans sa portée et non protégés changent.
    /// Rappel léger : un plugin dont les réglages sont déjà ceux de la scène n'est pas
    /// rechargé (pas de suspension, rien d'audible) ; seul son bypass est appliqué.
    pub fn snapshot_recall(&mut self, idx: usize) {
        let Some(snap) = self.session.snapshots.get(idx).cloned() else { return };
        let t0 = Instant::now();
        let (mut reloaded, mut protected) = (0usize, 0usize);
        for e in &snap.entries {
            if e.scope == Scope::Ignore {
                continue;
            }
            let Some(i) = self.plugins.iter().position(|p| p.uid == e.uid) else { continue };
            if self.session.recall_safe.contains(&e.uid) {
                protected += 1;
                continue;
            }
            if e.scope == Scope::Full {
                let (c, k) = (unb64(&e.comp), unb64(&e.ctrl));
                let (cur_c, cur_k) = self.plugins[i].get_states();
                if needs_reload(&c, &k, &cur_c, &cur_k) {
                    self.with_suspended(i, |p| p.set_states(&c, &k));
                    reloaded += 1;
                }
            }
            self.plugins[i].flags.bypass.store(e.bypass, Ordering::Relaxed);
        }
        self.session.active_snapshot = Some(idx);
        self.mark_dirty();
        let mut msg = format!("Scène {} « {} » rappelée en {} ms", idx + 1, snap.name, t0.elapsed().as_millis());
        if reloaded > 0 {
            msg += &format!(", {reloaded} plugin{} rechargé{}", plural(reloaded), plural(reloaded));
        }
        if protected > 0 {
            msg += &format!(", {protected} protégé{}", plural(protected));
        }
        self.info(msg);
    }

    /// GO : scène suivante (jamais de retour automatique au début).
    pub fn scene_next(&mut self) {
        let n = self.session.snapshots.len();
        match control::next_scene(self.session.active_snapshot, n) {
            Some(k) => self.snapshot_recall(k),
            None if n == 0 => self.info("Aucune scène à rappeler"),
            None => self.info("Dernière scène : pas de suivante"),
        }
    }

    pub fn scene_previous(&mut self) {
        match control::previous_scene(self.session.active_snapshot, self.session.snapshots.len()) {
            Some(k) => self.snapshot_recall(k),
            None => self.info("Pas de scène précédente"),
        }
    }

    /// Change ce qu'une scène modifie sur un plugin. Un plugin absent de la scène
    /// y entre avec ses réglages actuels.
    pub fn snapshot_set_scope(&mut self, idx: usize, uid: u64, scope: Scope) {
        let Some(p) = self.plugins.iter().find(|p| p.uid == uid) else { return };
        let Some(s) = self.session.snapshots.get_mut(idx) else { return };
        match s.entries.iter_mut().find(|e| e.uid == uid) {
            Some(e) => e.scope = scope,
            None if scope != Scope::Ignore => s.entries.push(Self::capture_one(p, scope)),
            None => {}
        }
        self.mark_dirty();
    }

    pub fn is_recall_safe(&self, uid: u64) -> bool {
        self.session.recall_safe.contains(&uid)
    }

    /// Protège un plugin : plus aucune scène ne le modifie (limiteur de sortie…).
    pub fn set_recall_safe(&mut self, uid: u64, safe: bool) {
        self.session.recall_safe.retain(|u| *u != uid);
        if safe {
            self.session.recall_safe.push(uid);
        }
        if let Some(p) = self.plugins.iter().find(|p| p.uid == uid) {
            let name = p.entry.name.clone();
            self.info(if safe { format!("{name} protégé : les scènes ne le modifient plus") } else { format!("{name} n'est plus protégé") });
        }
        self.mark_dirty();
    }

    pub fn toggle_mute(&mut self) {
        let m = !self.engine.controls.mute.load(Ordering::Relaxed);
        self.engine.controls.mute.store(m, Ordering::Relaxed);
        self.info(if m { "Sortie coupée" } else { "Sortie rétablie" });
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
                if let Some(i) = self.plugins.iter().position(|p| p.uid == uid) {
                    let b = !self.plugins[i].flags.bypass.load(Ordering::Relaxed);
                    self.set_bypass(i, b);
                    let name = self.plugins[i].entry.name.clone();
                    self.info(format!("{name} {}", if b { "contourné" } else { "réactivé" }));
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Boucle d'entretien (appelée à chaque image de l'interface)
    // -----------------------------------------------------------------------

    pub fn tick(&mut self) {
        // Slots revenus du thread audio : on peut les libérer ici.
        let garbage = self.engine.collect_garbage();
        if !garbage.is_empty() {
            let uids: Vec<u64> = garbage.iter().map(|s| s.uid).collect();
            drop(garbage);
            self.zombies.retain(|z| !uids.contains(&z.uid));
        }

        // Fenêtres fermées, paramètres de sortie, demandes de redémarrage.
        let mut reload = Vec::new();
        for (i, p) in self.plugins.iter_mut().enumerate() {
            if p.editor.as_ref().map(|e| e.is_closed()).unwrap_or(false) {
                p.editor = None;
            }
            let flags = p.poll();
            if flags & (RestartFlags_::kLatencyChanged as i32) != 0 {
                p.refresh_latency();
            }
            if flags & ((RestartFlags_::kReloadComponent | RestartFlags_::kIoChanged) as i32) != 0 {
                reload.push(i);
            }
        }
        for i in reload {
            self.reactivate(i);
        }

        // Erreur de périphérique (interface USB débranchée…) : nouvel essai régulier.
        // Seules les vraies pannes arrivent ici (les micro-coupures sont juste comptées).
        let err = self.engine.error.lock().take();
        if let Some(e) = err {
            self.info(format!("Flux audio interrompu ({e}) : redémarrage"));
            self.stop_audio();
            if self.session.audio.autostart {
                self.last_restart_try = Some(Instant::now());
                self.retry_delay = Duration::from_millis(500);
            }
        }
        if !self.engine.is_running()
            && self.session.audio.autostart
            && self.last_restart_try.is_some_and(|t| t.elapsed() > self.retry_delay)
        {
            self.last_restart_try = Some(Instant::now());
            match self.start_audio() {
                Ok(()) => self.last_restart_try = None,
                Err(e) => {
                    // Périphérique absent : on réessaie plus calmement.
                    self.retry_delay = Duration::from_secs(3);
                    log::warn!("redémarrage audio impossible : {e:#}");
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
            let msg = format!("{new} coupure{} audio (total {cuts})", plural(new as usize));
            crate::journal::append(&date, &time, &msg);
            self.journal.push_back((time, msg));
        }

        if self.dirty && self.last_autosave.elapsed() > Duration::from_secs(5) {
            self.save();
        }
    }

    pub fn schedule_restart(&mut self) {
        self.retry_delay = Duration::from_secs(3);
        self.last_restart_try = Some(Instant::now());
    }

    fn reactivate(&mut self, i: usize) {
        let Some(n) = self.engine.running.clone() else { return };
        let uid = self.plugins[i].uid;
        if !self.pull_from_audio(uid) {
            return;
        }
        let p = &mut self.plugins[i];
        p.deactivate();
        match p.activate(n.sample_rate as f64, n.max_block) {
            Ok(slot) => {
                let _ = self.engine.send(Command::Insert(Box::new(slot)));
                self.send_order();
            }
            Err(e) => {
                let name = p.entry.name.clone();
                self.info(format!("Réactivation de {name} impossible : {e:#}"));
            }
        }
    }

    /// Fermeture : sauvegarde, coupe l'audio, ferme les fenêtres.
    pub fn shutdown(&mut self) {
        self.save();
        for p in self.plugins.iter_mut() {
            p.editor = None;
        }
        self.stop_audio();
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
mod tests {
    use super::*;
    use crate::vst::module;

    #[test]
    fn snapshots_capture_and_recall() {
        let Ok(p) = std::env::var("RACKLIVE_TEST_PLUGIN") else { return };
        let entry = module::load(std::path::Path::new(&p)).unwrap().classes().remove(0);
        let mut rack = Rack::new(Session::default());
        // Pas de sauvegarde disque pendant le test.
        std::env::set_var("XDG_CONFIG_HOME", std::env::temp_dir().join("racklive-test"));
        rack.add_plugin(&entry).unwrap();
        rack.add_plugin(&entry).unwrap();
        let gain = |r: &Rack, i: usize| f64::from_le_bytes(r.plugins[i].get_states().0[..8].try_into().unwrap());

        assert_eq!(gain(&rack, 0), 1.0);
        rack.snapshot_new(); // A : 1.0 / 1.0
        rack.plugins[0].set_states(&0.3f64.to_le_bytes(), &[]);
        rack.set_bypass(1, true);
        rack.snapshot_new(); // B : 0.3 / 1.0 (bypass)
        assert_eq!(rack.session.snapshots.len(), 2);

        rack.snapshot_recall(0);
        assert_eq!(gain(&rack, 0), 1.0);
        assert!(!rack.plugins[1].flags.bypass.load(Ordering::Relaxed));
        rack.snapshot_recall(1);
        assert!((gain(&rack, 0) - 0.3).abs() < 1e-12);
        assert!(rack.plugins[1].flags.bypass.load(Ordering::Relaxed));

        // Réordonnancement puis rappel : les snapshots suivent les plugins, pas les positions.
        rack.move_plugin(0, 1);
        rack.snapshot_recall(0);
        assert_eq!(gain(&rack, 1), 1.0);

        // Suppression d'un plugin : le rappel ignore l'entrée manquante.
        rack.remove_plugin(0);
        rack.snapshot_recall(1);
        assert_eq!(rack.plugins.len(), 1);

        // Un plugin introuvable au rechargement reste dans la session.
        let mut ghost = rack.session.slots.first().cloned().unwrap_or_else(|| SlotConfig {
            uid: 0,
            entry: entry.clone(),
            bypass: false,
            comp: String::new(),
            ctrl: String::new(),
        });
        rack.save();
        ghost.uid = 999;
        ghost.entry.path = "/nulle/part/Absent.vst3".into();
        let mut with_ghost = rack.session.clone();
        with_ghost.slots.push(ghost);
        let mut r3 = Rack::new(with_ghost);
        r3.restore();
        r3.save();
        assert!(r3.session.slots.iter().any(|s| s.uid == 999), "plugin manquant effacé de la session");
        assert!(r3.next_uid() > 999, "identifiant réutilisé");
        drop(r3);

        // Sauvegarde puis rechargement complet de la session.
        rack.save();
        let saved = rack.session.clone();
        drop(rack);
        let mut rack2 = Rack::new(saved);
        rack2.restore();
        assert_eq!(rack2.plugins.len(), 1);
        assert!((gain(&rack2, 0) - 0.3).abs() < 1e-12);
    }
}

#[cfg(test)]
mod cid_tests {
    use crate::vst::module;
    use crate::vst::plugin::PluginInstance;

    /// moduleinfo.json peut écrire l'identifiant dans l'ordre « COM » :
    /// le plugin doit se charger dans les deux cas.
    #[test]
    fn loads_with_raw_or_com_ordered_cid() {
        let Ok(p) = std::env::var("RACKLIVE_TEST_PLUGIN") else { return };
        let mut e = module::load(std::path::Path::new(&p)).unwrap().classes().remove(0);
        assert!(PluginInstance::load(&e, 1).is_ok());
        let raw = crate::vst::hex_to_tuid(&e.cid).unwrap();
        e.cid = crate::vst::tuid_to_hex(&crate::vst::com_swapped(&raw));
        assert!(PluginInstance::load(&e, 2).is_ok(), "ordre COM refusé");
    }
}

#[cfg(test)]
mod stress {
    use super::*;
    use crate::vst::module;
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
        fn start_fake(&mut self) {
            let mut slots = Vec::new();
            for p in self.plugins.iter_mut() {
                slots.push(Box::new(p.activate(48_000.0, 4096).unwrap()));
            }
            self.engine.start_fake(48_000, 128, slots);
            self.send_order();
        }
    }

    /// Des milliers d'opérations aléatoires pendant que le thread audio tourne.
    #[test]
    fn random_operations_while_audio_runs() {
        let Ok(p) = std::env::var("RACKLIVE_TEST_PLUGIN") else { return };
        let ops: usize = std::env::var("RACKLIVE_STRESS_OPS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
        let seed: u64 = std::env::var("RACKLIVE_STRESS_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(42);
        std::env::set_var("XDG_CONFIG_HOME", std::env::temp_dir().join(format!("racklive-stress-{seed}")));
        let entry = module::load(std::path::Path::new(&p)).unwrap().classes().remove(0);
        let mut rack = Rack::new(Session::default());
        rack.add_plugin(&entry).unwrap();
        rack.start_fake();
        let mut rng = Lcg(seed);
        let mut counts = [0usize; 9];
        let rss = || {
            std::fs::read_to_string("/proc/self/statm")
                .ok()
                .and_then(|t| t.split_whitespace().nth(1).and_then(|v| v.parse::<usize>().ok()))
                .map(|pages| pages * 4)
                .unwrap_or(0)
        };
        let mut rss_warm = 0;
        for k in 0..ops {
            if k == ops / 5 {
                rss_warm = rss();
            }
            let n = rack.plugins.len();
            let op = rng.next(9);
            counts[op] += 1;
            match op {
                0 if n < 12 => rack.add_plugin(&entry).unwrap(),
                1 if n > 0 => rack.remove_plugin(rng.next(n)),
                2 if n > 1 => rack.move_plugin(rng.next(n), rng.next(n)),
                3 if n > 0 => {
                    let i = rng.next(n);
                    let b = rack.plugins[i].flags.bypass.load(Ordering::Relaxed);
                    rack.set_bypass(i, !b);
                }
                4 => rack.snapshot_new(),
                5 if !rack.session.snapshots.is_empty() => {
                    let k = rng.next(rack.session.snapshots.len());
                    rack.snapshot_recall(k)
                }
                6 if n > 0 => {
                    // Bouton tourné dans l'interface d'un plugin.
                    let i = rng.next(n);
                    let v = rng.next(1000) as f64 / 1000.0;
                    let _ = rack.plugins[i].shared.to_audio.lock().push((0, v));
                }
                7 if rack.session.snapshots.len() > 3 => {
                    let k = rng.next(rack.session.snapshots.len());
                    rack.snapshot_delete(k)
                }
                _ => rack.tick(),
            }
            // Invariants : identifiants uniques, aucun plugin bloqué hors du thread audio.
            let mut uids: Vec<u64> = rack.plugins.iter().map(|p| p.uid).collect();
            uids.sort();
            uids.dedup();
            assert_eq!(uids.len(), rack.plugins.len(), "identifiant en double");
        }
        rack.tick();
        assert!(rack.zombies.is_empty(), "{} plugin(s) jamais rendu(s) par le thread audio", rack.zombies.len());
        let cbs = rack.engine.meters.callbacks.load(Ordering::Relaxed);
        assert!(cbs > 100, "le thread audio n'a presque pas tourné ({cbs} callbacks)");
        assert!(rack.engine.stop_fake(), "sortie audio invalide (NaN/infini)");
        for p in rack.plugins.iter_mut() {
            p.deactivate();
        }
        eprintln!("mémoire : {rss_warm} Ko après échauffement, {} Ko à la fin", rss());
        eprintln!(
            "graine {seed} : opérations {counts:?}, {cbs} callbacks audio, plugins à la fin : {}, snapshots : {}",
            rack.plugins.len(),
            rack.session.snapshots.len()
        );
    }
}
