//! Annuler et rétablir (Ctrl+Z, Ctrl+Y) : chaque geste qui retire, remplace ou déplace note son
//! contraire. Rejouer ce contraire note à son tour le geste d'origine, et ainsi de suite.

use super::*;
use crate::control::Binding;

/// Gestes gardés, du plus ancien au plus récent.
pub(super) const MAX_STEPS: usize = 100;
/// Réglages de plugins gardés pour annuler des rappels de scène, en tout : au-delà, les plus vieux gestes s'oublient.
const MAX_BYTES: usize = 64 << 20;
/// Un volume qui bouge encore, ou un nom qui s'écrit, dans ce délai : c'est le même geste.
const SAME_MOVE: Duration = Duration::from_millis(1200);

/// Contraire d'un geste : ce qu'il faut faire pour revenir juste avant.
pub(super) enum Step {
    /// `left` : ses plugins introuvables, qu'on ne tente pas de recharger.
    PutRack { at: usize, cfg: Box<RackConfig>, left: Vec<u64>, base: usize, kept: Kept },
    RemoveRack(u64),
    PutPlugin { rack: u64, at: usize, slot: Box<SlotConfig>, aside: bool, kept: Kept },
    RemovePlugin { rack: u64, uid: u64 },
    MovePlugin { rack: u64, uid: u64, to: usize },
    MoveRack { rack: u64, to: usize },
    Route { rack: u64, input: (usize, usize), outs: Vec<OutPair>, levels: Vec<(OutPair, f32)>, on: bool },
    /// Nombre de racks du projet.
    Racks(usize),
    PutScene { at: usize, scene: Box<Snapshot>, was: Option<usize>, midi: Vec<Binding> },
    /// Scène capturée, et la scène en cours juste avant.
    RemoveScene { at: usize, active: Option<usize>, resume: Option<usize> },
    SceneContent { at: usize, entries: Vec<SnapEntry>, active: Option<usize>, resume: Option<usize> },
    MoveScene(usize, usize),
    /// Ce que des scènes changent sur des plugins (scène, plugin, choix ; aucun : absent de la scène), et les protections.
    Scopes(Vec<(usize, u64, Option<Scope>)>, Vec<(u64, bool)>),
    Bindings(Vec<Binding>),
    Gain(Gain, f32),
    /// Ce qu'une scène rappelée a remplacé, et la scène en cours juste avant.
    Recall { plugins: Vec<Before>, active: Option<usize>, resume: Option<usize> },
    Switch(Switch, bool),
    Text(Words, String),
    Color(u64, usize),
    Align(bool),
}

/// Un plugin juste avant un rappel ; `states` : ses réglages, si la scène les a changés.
pub(super) struct Before {
    pub uid: u64,
    pub bypass: bool,
    pub mix: f32,
    pub states: Option<(Vec<u8>, Vec<u8>)>,
}

/// Un bouton à deux positions, basculé à l'écran.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Switch {
    Bypass(u64),
    RackOn(u64),
    Phase(u64),
}

/// Un texte qu'on écrit : nom d'un rack, nom et pense-bête d'une scène.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Words {
    Rack(u64),
    Scene(usize),
    Note(usize),
}

/// Un mouvement ou une phrase en cours : c'est encore le même geste.
#[derive(Clone, Copy, PartialEq)]
enum Same {
    Gain(Gain),
    Text(Words),
}

/// Ce qui part avec un plugin ou un rack : ses protections et ses commandes MIDI.
#[derive(Default)]
pub(super) struct Kept {
    safe: Vec<u64>,
    midi: Vec<Binding>,
}

#[derive(Default)]
pub(super) struct Retour {
    undo: Vec<(String, Step)>,
    redo: Vec<(String, Step)>,
    /// Un contraire se joue : le geste qu'il note va ici, pas dans la liste.
    playing: bool,
    inverse: Option<Step>,
    /// Un geste en contient d'autres (nombre de racks) : seul le grand se note.
    quiet: bool,
    /// Plugin que le dernier geste vient de remettre.
    back: Option<u64>,
    /// Dernier volume bougé ou texte écrit, et quand.
    moving: Option<(Same, Instant)>,
}

/// Un niveau qu'on règle : volumes, trims, départs, mélanges.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gain {
    Trim(u64),
    Rack(u64),
    Send(u64, OutPair),
    Output(OutPair),
    Master,
    /// Mélange d'un plugin, de 0 à 1.
    Mix(u64),
}

impl Step {
    /// Place prise en mémoire par des réglages de plugins gardés.
    fn bytes(&self) -> usize {
        match self {
            Step::Recall { plugins, .. } => plugins.iter().filter_map(|b| b.states.as_ref()).map(|(c, s)| c.len() + s.len()).sum(),
            _ => 0,
        }
    }
}

impl Rack {
    /// Note le contraire du geste qui vient d'être fait. `label` le raconte (« Rack « Basse » retiré »).
    pub(super) fn remember(&mut self, label: impl Into<String>, step: Step) {
        let r = &mut self.retour;
        if r.quiet {
            return;
        }
        if r.playing {
            r.inverse = Some(step);
            return;
        }
        r.redo.clear();
        r.moving = None;
        r.undo.push((label.into(), step));
        let heavy = r.undo.iter().map(|(_, s)| s.bytes()).sum::<usize>();
        let mut over = heavy.saturating_sub(MAX_BYTES);
        while r.undo.len() > MAX_STEPS || (over > 0 && r.undo.len() > 1) {
            over = over.saturating_sub(r.undo.remove(0).1.bytes());
        }
    }

    /// Quelque chose vient de partir : dire tout de suite comment le reprendre.
    pub fn say_undo(&mut self) {
        if self.retour.playing || self.retour.quiet {
            return;
        }
        if let Some(l) = self.undo_label().map(str::to_string) {
            self.status(format!("{l} · {}+Z pour annuler", crate::app::CTRL));
        }
    }

    pub(super) fn quiet_steps(&mut self, on: bool) {
        self.retour.quiet = on;
    }

    /// Un autre projet s'ouvre : ses gestes ne sont pas ceux d'avant.
    pub(super) fn forget_steps(&mut self) {
        self.retour = Retour::default();
    }

    pub fn gain(&self, g: Gain) -> Option<f32> {
        let rack = |id: u64| self.rack_index(id).and_then(|k| self.session.racks.get(k));
        match g {
            Gain::Trim(id) => rack(id).map(|c| c.in_gain_db),
            Gain::Rack(id) => rack(id).map(|c| c.out_gain_db),
            Gain::Send(id, o) => rack(id).map(|c| c.out_db(&o)),
            Gain::Output(o) => Some(o.level(&self.session.outputs).map_or(0.0, |x| x.db)),
            Gain::Master => Some(self.session.master_db),
            Gain::Mix(uid) => self.plugin(uid).map(|p| p.mix()),
        }
    }

    /// Règle un niveau ; tout le mouvement s'annule d'un coup.
    pub fn set_gain(&mut self, g: Gain, v: f32) {
        let Some(old) = self.gain(g) else { return };
        let v = match g {
            Gain::Trim(_) => v.clamp(-24.0, 24.0),
            Gain::Mix(_) => v.clamp(0.0, 1.0),
            _ => v.clamp(-60.0, 12.0),
        };
        if v == old {
            return;
        }
        match g {
            Gain::Trim(id) | Gain::Rack(id) => {
                let Some(k) = self.rack_index(id) else { return };
                let c = &mut self.session.racks[k];
                *if matches!(g, Gain::Trim(_)) { &mut c.in_gain_db } else { &mut c.out_gain_db } = v;
                self.apply_rack_controls(k);
                self.mark_dirty();
            }
            Gain::Send(id, o) => {
                let Some(k) = self.rack_index(id) else { return };
                self.set_out_level(k, o, v);
            }
            Gain::Output(o) => self.set_output_db(o, v),
            Gain::Master => self.set_master_db(v),
            Gain::Mix(uid) => self.set_plugin_mix(uid, v),
        }
        let label = self.gain_label(g);
        self.remember_move(Same::Gain(g), label, Step::Gain(g, old));
    }

    /// Un mouvement continu : seul son départ se note.
    fn remember_move(&mut self, what: Same, label: String, step: Step) {
        let r = &mut self.retour;
        if !r.playing && r.moving.is_some_and(|(m, t)| m == what && t.elapsed() < SAME_MOVE) {
            r.moving = Some((what, Instant::now()));
            return;
        }
        self.remember(label, step);
        self.retour.moving = (!self.retour.playing).then(|| (what, Instant::now()));
    }

    /// Bascule un bouton depuis l'écran : le geste s'annule. Une pédale, elle, joue : elle ne note rien.
    pub fn switch(&mut self, s: Switch, on: bool) {
        let rack = |id: u64| self.rack_index(id);
        let (was, label) = match s {
            Switch::Bypass(uid) => {
                let Some(p) = self.plugin(uid) else { return };
                (p.flags.bypass.load(Ordering::Relaxed), format!("Bypass de {}", p.entry.name))
            }
            Switch::RackOn(id) => {
                let Some(k) = rack(id) else { return };
                (self.session.racks[k].on, format!("Marche de « {} »", self.session.racks[k].name))
            }
            Switch::Phase(id) => {
                let Some(k) = rack(id) else { return };
                (self.session.racks[k].invert, format!("Phase de « {} »", self.session.racks[k].name))
            }
        };
        if was == on {
            return;
        }
        match s {
            Switch::Bypass(uid) => {
                let Some((k, i)) = self.locate(uid) else { return };
                self.set_bypass(k, i, on);
            }
            Switch::RackOn(id) => {
                let Some(k) = rack(id) else { return };
                self.set_rack_on(k, on);
            }
            Switch::Phase(id) => {
                let Some(k) = rack(id) else { return };
                self.set_rack_invert(k, on);
            }
        }
        self.remember(label, Step::Switch(s, was));
    }

    fn words(&mut self, w: Words) -> Option<&mut String> {
        match w {
            Words::Rack(id) => self.rack_index(id).map(|k| &mut self.session.racks[k].name),
            Words::Scene(i) => self.session.snapshots.get_mut(i).map(|s| &mut s.name),
            Words::Note(i) => self.session.snapshots.get_mut(i).map(|s| &mut s.note),
        }
    }

    /// Écrit un nom ou un pense-bête ; la phrase entière s'annule d'un coup.
    pub fn write(&mut self, w: Words, text: &str) {
        let Some(t) = self.words(w).filter(|t| t.as_str() != text) else { return };
        let old = std::mem::replace(t, text.to_string());
        let label = match w {
            Words::Rack(_) => format!("Nom du rack « {old} »"),
            Words::Scene(_) => format!("Nom de la scène « {old} »"),
            Words::Note(i) => format!("Pense-bête de « {} »", self.session.snapshots[i].name),
        };
        self.mark_dirty();
        self.remember_move(Same::Text(w), label, Step::Text(w, old));
    }

    pub fn set_rack_color(&mut self, k: usize, color: usize) {
        let color = color % RACK_COLORS;
        let Some(r) = self.session.racks.get_mut(k).filter(|r| r.color != color) else { return };
        let (old, id, label) = (std::mem::replace(&mut r.color, color), r.id, format!("Couleur de « {} »", r.name));
        self.mark_dirty();
        self.remember(label, Step::Color(id, old));
    }

    fn gain_label(&self, g: Gain) -> String {
        let name = |id: u64| self.rack_index(id).map(|k| self.session.racks[k].name.clone()).unwrap_or_default();
        let out = |o: OutPair| if o.l >= 10_000 { "la sortie Windows".to_string() } else { format!("la sortie {}-{}", o.l + 1, o.r + 1) };
        match g {
            Gain::Trim(id) => format!("Trim de « {} »", name(id)),
            Gain::Rack(id) => format!("Volume de « {} »", name(id)),
            Gain::Send(id, o) => format!("Niveau de « {} » vers {}", name(id), out(o)),
            Gain::Output(o) => format!("Volume de {}", out(o)),
            Gain::Master => "Volume général".into(),
            Gain::Mix(uid) => format!("Mélange de {}", self.plugin(uid).map(|p| p.entry.name.clone()).unwrap_or_default()),
        }
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.retour.undo.last().map(|(l, _)| l.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.retour.redo.last().map(|(l, _)| l.as_str())
    }

    /// Plugin remis par le dernier Annuler ou Rétablir, à choisir à l'écran.
    pub fn take_put_back(&mut self) -> Option<u64> {
        self.retour.back.take()
    }

    /// Annule le dernier geste. Renvoie ce qui a été annulé.
    pub fn undo(&mut self) -> Option<String> {
        self.play_step(true)
    }

    /// Refait le dernier geste annulé.
    pub fn redo(&mut self) -> Option<String> {
        self.play_step(false)
    }

    fn play_step(&mut self, back: bool) -> Option<String> {
        if self.is_restoring() {
            self.status("Le projet se charge encore : réessaie dans un instant");
            return None;
        }
        let r = &mut self.retour;
        let (label, step) = if back { r.undo.pop() } else { r.redo.pop() }?;
        r.playing = true;
        let done = self.play(step);
        let r = &mut self.retour;
        r.playing = false;
        if let Some(i) = r.inverse.take() {
            if back { &mut r.redo } else { &mut r.undo }.push((label.clone(), i));
        }
        match done {
            Ok(()) => {
                self.info(format!("{} : {label}", if back { "Annulé" } else { "Rétabli" }));
                self.mark_dirty();
                Some(label)
            }
            Err(e) => {
                self.fail(format!("{} impossible ({label}) : {e:#}", if back { "Annuler" } else { "Rétablir" }));
                None
            }
        }
    }

    fn play(&mut self, step: Step) -> Result<()> {
        let gone = || anyhow!("le rack n'est plus là");
        match step {
            Step::PutRack { at, cfg, left, base, kept } => self.put_rack(at, *cfg, left, base, kept)?,
            Step::RemoveRack(id) => {
                let k = self.rack_index(id).ok_or_else(gone)?;
                self.remove_rack(k)?;
            }
            Step::PutPlugin { rack, at, slot, aside, kept } => {
                let k = self.rack_index(rack).ok_or_else(gone)?;
                self.put_plugin(k, at, *slot, aside, kept)?;
            }
            Step::RemovePlugin { rack, uid } => {
                let k = self.rack_index(rack).ok_or_else(gone)?;
                match self.chains[k].plugins.iter().position(|p| p.uid == uid) {
                    Some(i) => self.remove_plugin(k, i),
                    None => self.remove_missing(k, uid),
                }
                self.session.current_rack = k;
            }
            Step::Align(on) => self.set_align(on),
            Step::MovePlugin { rack, uid, to } => {
                let k = self.rack_index(rack).ok_or_else(gone)?;
                self.move_to(k, uid, to);
                self.session.current_rack = k;
                self.retour.back = Some(uid);
            }
            Step::MoveRack { rack, to } => {
                let k = self.rack_index(rack).ok_or_else(gone)?;
                self.move_rack(k, to);
            }
            Step::Route { rack, input, outs, levels, on } => {
                let k = self.rack_index(rack).ok_or_else(gone)?;
                self.change_route(k, input, outs);
                for (o, db) in levels {
                    self.set_out_level(k, o, db);
                }
                if self.session.racks[k].on != on {
                    self.set_rack_on(k, on);
                }
            }
            Step::Racks(n) => {
                self.set_base_racks(n);
            }
            Step::PutScene { at, scene, was, midi } => self.put_scene(at, *scene, was, midi),
            Step::RemoveScene { at, active, resume } => {
                let current = self.current_scene() == Some(at);
                self.snapshot_delete(at);
                if current {
                    (self.session.active_snapshot, self.session.resume_snapshot) = (active, resume);
                }
            }
            Step::SceneContent { at, entries, active, resume } => self.swap_scene(at, entries, active, resume),
            Step::MoveScene(from, to) => self.snapshot_move(from, to),
            Step::Scopes(scopes, safe) => {
                self.change_scopes("", &scopes, &safe);
            }
            Step::Bindings(b) => self.set_bindings("", b),
            Step::Gain(g, v) => self.set_gain(g, v),
            Step::Recall { plugins, active, resume } => self.put_before(plugins, active, resume),
            Step::Switch(s, on) => self.switch(s, on),
            Step::Text(w, t) => self.write(w, &t),
            Step::Color(id, c) => {
                let k = self.rack_index(id).ok_or_else(gone)?;
                self.set_rack_color(k, c);
            }
        }
        self.save();
        Ok(())
    }

    /// Rend à des plugins ce qu'un rappel de scène avait remplacé.
    fn put_before(&mut self, plugins: Vec<Before>, active: Option<usize>, resume: Option<usize>) {
        let mut now = Vec::with_capacity(plugins.len());
        for b in plugins {
            let Some((k, i)) = self.locate(b.uid) else { continue };
            let p = &self.chains[k].plugins[i];
            let was = Before { uid: b.uid, bypass: p.flags.bypass.load(Ordering::Relaxed), mix: p.mix(), states: b.states.is_some().then(|| p.get_states()) };
            if let Some((c, s)) = &b.states {
                self.with_suspended(k, i, |p| p.set_states(c, s));
            }
            let p = &self.chains[k].plugins[i];
            p.set_mix(b.mix);
            p.flags.bypass.store(b.bypass, Ordering::Relaxed);
            now.push(was);
        }
        let s = &mut self.session;
        let old = (std::mem::replace(&mut s.active_snapshot, active), std::mem::replace(&mut s.resume_snapshot, resume));
        self.update_alignment();
        self.remember("", Step::Recall { plugins: now, active: old.0, resume: old.1 });
    }

    // -----------------------------------------------------------------------
    // Racks et plugins
    // -----------------------------------------------------------------------

    /// Ce qui partira avec ces plugins, et avec ce rack.
    pub(super) fn kept_of(&self, uids: &[u64], rack: Option<u64>) -> Kept {
        let s = &self.session;
        Kept {
            safe: s.recall_safe.iter().copied().filter(|u| uids.contains(u)).collect(),
            midi: s
                .midi_bindings
                .iter()
                .copied()
                .filter(|b| match b.target {
                    Target::Bypass(u) => uids.contains(&u),
                    Target::RackOn(r) | Target::RackMute(r) | Target::RackSolo(r) => Some(r) == rack,
                    _ => false,
                })
                .collect(),
        }
    }

    fn put_kept(&mut self, kept: Kept) {
        self.session.recall_safe.extend(kept.safe);
        self.put_bindings(kept.midi);
    }

    /// Remet des commandes, sauf si leur touche ou leur pédale sert déjà à autre chose.
    fn put_bindings(&mut self, midi: Vec<Binding>) {
        let all = &mut self.session.midi_bindings;
        for b in midi {
            if !all.iter().any(|x| x.trigger == b.trigger && x.dev == b.dev) {
                all.push(b);
            }
        }
    }

    /// Recharge un plugin avec ses réglages.
    fn load_slot(&self, sc: &SlotConfig) -> Result<PluginInstance> {
        let inst = PluginInstance::load(&sc.entry, sc.uid)?;
        inst.flags.bypass.store(sc.bypass, Ordering::Relaxed);
        inst.set_mix(sc.mix);
        inst.set_states(&unb64(&sc.comp), &unb64(&sc.ctrl));
        Ok(inst)
    }

    fn put_rack(&mut self, at: usize, mut cfg: RackConfig, left: Vec<u64>, base: usize, kept: Kept) -> Result<()> {
        if self.chains.len() >= MAX_RACKS {
            return Err(anyhow!("{MAX_RACKS} racks au plus"));
        }
        let (mut plugins, mut missing) = (Vec::new(), Vec::new());
        for (i, sc) in std::mem::take(&mut cfg.slots).into_iter().enumerate() {
            // Introuvable ou mis de côté avant le retrait : il l'est encore.
            if left.contains(&sc.uid) {
                missing.push((i, sc));
                continue;
            }
            match self.load_slot(&sc) {
                Ok(p) => plugins.push(p),
                Err(e) => {
                    self.fail(format!("{} non rechargé ({e:#}) : sa place et ses réglages sont gardés", sc.entry.name));
                    missing.push((i, sc));
                }
            }
        }
        let id = cfg.id;
        let k = self.insert_rack_with(cfg, plugins, false);
        self.chains[k].aside = missing.iter().filter(|(_, m)| m.entry.path.exists()).map(|(_, m)| m.uid).collect();
        self.chains[k].missing = missing;
        let to = at.min(self.chains.len() - 1);
        self.quiet_steps(true);
        self.move_rack(k, to);
        self.quiet_steps(false);
        self.session.current_rack = to;
        self.session.base_racks = base;
        self.put_kept(kept);
        self.remember("", Step::RemoveRack(id));
        Ok(())
    }

    fn put_plugin(&mut self, k: usize, at: usize, slot: SlotConfig, aside: bool, kept: Kept) -> Result<()> {
        let (rack, uid) = (self.chains[k].id, slot.uid);
        if aside {
            let ch = &mut self.chains[k];
            let mut order = ch.places();
            if slot.entry.path.exists() {
                ch.aside.push(uid);
            }
            ch.missing.push((order.len(), slot));
            order.insert(at.min(order.len()), Place::Missing(ch.missing.len() - 1));
            ch.reorder(&order);
        } else {
            let inst = self.load_slot(&slot)?;
            self.insert_plugin(k, inst, at)?;
        }
        self.session.current_rack = k;
        self.put_kept(kept);
        self.retour.back = Some(uid);
        self.remember("", Step::RemovePlugin { rack, uid });
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Branchements et commandes
    // -----------------------------------------------------------------------

    /// Change les branchements d'un rack depuis l'écran : se défait avec Ctrl+Z.
    pub fn change_route(&mut self, k: usize, input: (usize, usize), outs: Vec<OutPair>) {
        let Some(c) = self.session.racks.get(k) else { return };
        if (c.in_l, c.in_r) != input || c.outs != outs {
            let step = self.route_step(k);
            let label = format!("Branchements de « {} »", c.name);
            self.remember(label, step);
        }
        self.set_rack_route(k, input, outs);
    }

    pub(super) fn route_step(&self, k: usize) -> Step {
        let c = &self.session.racks[k];
        Step::Route { rack: c.id, input: (c.in_l, c.in_r), outs: c.outs.clone(), levels: c.out_levels.clone(), on: c.on }
    }

    /// Change la liste des commandes MIDI et clavier.
    pub fn set_bindings(&mut self, label: &str, to: Vec<Binding>) {
        if to == self.session.midi_bindings {
            return;
        }
        let was = std::mem::replace(&mut self.session.midi_bindings, to);
        self.remember(label, Step::Bindings(was));
        self.mark_dirty();
    }

    // -----------------------------------------------------------------------
    // Scènes
    // -----------------------------------------------------------------------

    fn put_scene(&mut self, at: usize, scene: Snapshot, was: Option<usize>, midi: Vec<Binding>) {
        let s = &mut self.session;
        let at = at.min(s.snapshots.len());
        s.snapshots.insert(at, scene);
        let after = |k: usize| if k >= at { k + 1 } else { k };
        // Elle était en cours, et aucune autre n'a été rappelée depuis : elle l'est de nouveau.
        if was == Some(at) && s.active_snapshot.is_none() {
            s.active_snapshot = Some(at);
            s.resume_snapshot = None;
        } else {
            s.active_snapshot = s.active_snapshot.map(after);
            s.resume_snapshot = s.resume_snapshot.map(after);
        }
        for b in &mut s.midi_bindings {
            if let Target::Scene(k) = b.target {
                b.target = Target::Scene(after(k));
            }
        }
        self.put_bindings(midi);
        let s = &self.session;
        let step = Step::RemoveScene { at, active: s.active_snapshot, resume: s.resume_snapshot };
        self.remember("", step);
    }

    fn swap_scene(&mut self, at: usize, entries: Vec<SnapEntry>, active: Option<usize>, resume: Option<usize>) {
        let (a, r) = (self.session.active_snapshot, self.session.resume_snapshot);
        let Some(s) = self.session.snapshots.get_mut(at) else { return };
        let old = std::mem::replace(&mut s.entries, entries);
        if a == Some(at) || active == Some(at) {
            (self.session.active_snapshot, self.session.resume_snapshot) = (active, resume);
        }
        self.remember("", Step::SceneContent { at, entries: old, active: a, resume: r });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::Trigger;
    use crate::vst::essai;

    fn key(c: char, target: Target) -> Binding {
        Binding { trigger: Trigger::Key(c), target, dev: 0 }
    }

    fn names(r: &Rack) -> Vec<&str> {
        r.session.racks.iter().map(|x| x.name.as_str()).collect()
    }

    fn uids(r: &Rack, k: usize) -> Vec<u64> {
        r.chains[k].places().iter().map(|p| r.chains[k].uid_at(*p)).collect()
    }

    fn scenes(r: &Rack) -> String {
        r.session.snapshots.iter().map(|s| s.name.as_str()).collect()
    }

    /// Trois racks « Chant, Guitare, Basse » ; la guitare a deux plugins réglés.
    fn trois() -> Rack {
        let mut s = Session::default();
        s.base_racks = 3;
        let mut r = Rack::new(s);
        for (k, n) in ["Chant", "Guitare", "Basse"].into_iter().enumerate() {
            r.set_rack_route(k, (k, k), vec![OutPair { l: 0, r: 1 }]);
            r.rename_rack(k, n);
        }
        r.set_current(1);
        r.add_plugin(&essai::gain()).unwrap();
        r.add_plugin(&essai::gain()).unwrap();
        r.chains[1].plugins[0].set_states(&essai::state(0.3, 0), &[]);
        r.chains[1].plugins[1].set_mix(0.5);
        r.set_bypass(1, 1, true);
        r.save();
        r
    }

    #[test]
    fn undo_brings_back_a_removed_rack_with_everything_it_had() {
        let mut r = trois();
        let (id, u) = (r.chains[1].id, uids(&r, 1));
        let (comp, _) = r.chains[1].plugins[0].get_states();
        r.set_recall_safe(u[0], true);
        r.session.midi_bindings = vec![key('A', Target::RackMute(id)), key('B', Target::Next), key('C', Target::Bypass(u[1]))];
        let base = r.session.base_racks;
        r.remove_rack(1).unwrap();
        assert_eq!(names(&r), ["Chant", "Basse"]);

        assert!(r.undo().is_some());
        assert_eq!(names(&r), ["Chant", "Guitare", "Basse"]);
        assert_eq!((r.chains[1].id, uids(&r, 1)), (id, u.clone()));
        assert_eq!(r.chains[1].plugins[0].get_states().0, comp, "les réglages du plugin");
        assert!(r.chains[1].plugins[1].flags.bypass.load(Ordering::Relaxed));
        assert_eq!(r.chains[1].plugins[1].mix(), 0.5);
        assert!(r.is_recall_safe(u[0]));
        assert_eq!(r.session.midi_bindings.len(), 3);
        assert_eq!(r.session.base_racks, base);
        assert_eq!(r.cur(), 1, "le rack revenu est affiché");

        assert!(r.redo().is_some());
        assert_eq!(names(&r), ["Chant", "Basse"]);
        assert!(r.undo().is_some());
        assert_eq!(uids(&r, 1), u);
    }

    /// « Ce que les scènes changent » récrit toutes les scènes d'un coup : un seul Annuler rend à chacune son choix.
    #[test]
    fn one_undo_gives_every_scene_its_own_choice_back() {
        let mut r = quatre_scenes(0);
        let uid = r.chains[1].plugins[0].uid;
        let scopes = |r: &Rack| -> Vec<Option<Scope>> { r.session.snapshots.iter().map(|s| s.entries.iter().find(|e| e.uid == uid).map(|e| e.scope)).collect() };
        r.snapshot_set_scope(1, uid, Scope::BypassOnly);
        r.snapshot_set_scope(2, uid, Scope::Ignore);
        r.session.snapshots[3].entries.retain(|e| e.uid != uid); // monté après sa capture
        r.set_recall_safe(uid, true);
        let before = scopes(&r);
        assert_eq!(before, [Some(Scope::Full), Some(Scope::BypassOnly), Some(Scope::Ignore), None]);
        r.snapshot_set_scope_all(uid, Scope::BypassOnly);
        assert_eq!((scopes(&r), r.is_recall_safe(uid)), (vec![Some(Scope::BypassOnly); 4], false));
        assert!(r.log.last().unwrap().1.contains("+Z"), "elles différaient : dire comment revenir");
        r.undo();
        assert_eq!((scopes(&r), r.is_recall_safe(uid)), (before.clone(), true));
        r.redo();
        assert_eq!(scopes(&r), [Some(Scope::BypassOnly); 4]);
        r.undo();
        r.undo();
        assert!(!r.is_recall_safe(uid), "la protection aussi");
        r.undo();
        assert_eq!(scopes(&r)[2], Some(Scope::Full));
        // Tout un rack : un seul geste.
        let rack = r.chains[1].id;
        r.snapshot_set_rack_scope(0, rack, Scope::Ignore);
        r.undo();
        assert_eq!(scopes(&r)[0], Some(Scope::Full));
    }

    #[test]
    fn undo_puts_a_removed_plugin_back_at_its_place() {
        let mut r = trois();
        r.add_plugin(&essai::gain()).unwrap();
        let u = uids(&r, 1);
        r.session.midi_bindings = vec![key('A', Target::Bypass(u[1]))];
        r.remove_plugin(1, 1);
        assert_eq!(uids(&r, 1), [u[0], u[2]]);
        r.undo();
        assert_eq!(uids(&r, 1), u);
        let p = &r.chains[1].plugins[1];
        assert!(p.flags.bypass.load(Ordering::Relaxed) && p.mix() == 0.5);
        assert_eq!(r.session.midi_bindings.len(), 1);
        r.redo();
        assert_eq!(uids(&r, 1), [u[0], u[2]]);
    }

    #[test]
    fn undo_puts_a_missing_plugin_back_at_its_place() {
        let r = trois();
        let u = uids(&r, 1);
        let mut s = r.session.clone();
        s.racks[1].slots[0].entry = essai::crash_on_load();
        let mut r = Rack::new(s);
        r.restore();
        r.remove_missing(1, u[0]);
        assert_eq!(uids(&r, 1), [u[1]]);
        r.undo();
        assert_eq!(uids(&r, 1), u);
        assert_eq!(r.chains[1].missing.len(), 1);
    }

    /// Audio en marche : le plugin revenu joue de nouveau, à sa place.
    #[test]
    fn undo_works_while_the_audio_runs() {
        let mut r = trois();
        let u = uids(&r, 1);
        r.start_fake();
        r.remove_plugin(1, 0);
        r.undo();
        assert_eq!(uids(&r, 1), u);
        assert!(r.chains[1].plugins.iter().all(|p| p.is_active()));
        r.remove_rack(1).unwrap();
        r.undo();
        assert_eq!(uids(&r, 1), u);
        assert!(r.chains[1].plugins.iter().all(|p| p.is_active()));
        r.engine.stop_fake();
    }

    fn quatre_scenes(active: usize) -> Rack {
        let mut r = trois();
        for n in ["A", "B", "C", "D"] {
            r.snapshot_new();
            r.session.snapshots.last_mut().unwrap().name = n.into();
        }
        r.snapshot_recall(active);
        r.session.midi_bindings = vec![key('1', Target::Scene(1)), key('3', Target::Scene(3))];
        r
    }

    /// Une scène rappelée par erreur ne fait pas perdre les réglages qu'on n'avait pas enregistrés.
    #[test]
    fn undo_gives_back_the_settings_a_recall_replaced() {
        let mut r = quatre_scenes(0);
        let state = |r: &Rack| r.chains[1].plugins[0].get_states().0;
        r.chains[1].plugins[0].set_states(&essai::state(0.8, 0), &[]);
        r.set_bypass(1, 1, false);
        r.set_plugin_mix(r.chains[1].plugins[1].uid, 0.25);
        r.save();
        let mine = state(&r);
        r.snapshot_recall(2);
        assert_ne!(state(&r), mine);
        assert!(r.undo_label().unwrap().contains("« C »"), "{:?}", r.undo_label());
        r.undo();
        assert_eq!(state(&r), mine);
        assert_eq!(r.chains[1].plugins[1].mix(), 0.25);
        assert!(!r.chains[1].plugins[1].flags.bypass.load(Ordering::Relaxed));
        assert_eq!(r.current_scene(), Some(0), "la scène d'avant est de nouveau en cours");
        assert!(r.scene_modified(), "et toujours modifiée");
        r.redo();
        assert_ne!(state(&r), mine);
        assert_eq!(r.current_scene(), Some(2));
        r.undo();
        assert_eq!((state(&r), r.current_scene()), (mine, Some(0)));
    }

    /// Un long concert avec de gros plugins ne remplit pas la mémoire : les plus vieux gestes s'oublient.
    #[test]
    fn recalls_kept_for_undo_have_a_limit() {
        let mut r = quatre_scenes(0);
        r.forget_steps();
        for _ in 0..8 {
            let plugins = vec![Before { uid: 1, bypass: false, mix: 1.0, states: Some((vec![0; 10 << 20], Vec::new())) }];
            r.remember("Scène", Step::Recall { plugins, active: None, resume: None });
        }
        let kept = r.retour.undo.len();
        assert!((1..=6).contains(&kept), "{kept} gardés");
    }

    #[test]
    fn undo_gives_the_alignment_back() {
        let mut r = quatre_scenes(0);
        let was = r.session.align_outputs;
        r.set_align(!was);
        assert_eq!(r.undo().as_deref(), Some("Alignement des sorties"));
        assert_eq!(r.session.align_outputs, was);
        r.redo();
        assert_eq!(r.session.align_outputs, !was);
        r.set_align(!was);
        r.undo();
        assert_eq!(r.session.align_outputs, was, "cliquer sans rien changer ne compte pas");
    }

    #[test]
    fn an_output_plugged_back_keeps_its_level() {
        let mut r = quatre_scenes(0);
        let (input, all) = ((r.session.racks[0].in_l, r.session.racks[0].in_r), vec![OutPair { l: 0, r: 1 }, OutPair { l: 2, r: 3 }]);
        r.change_route(0, input, all.clone());
        let id = r.session.racks[0].id;
        r.session.racks[0].set_out_db(all[1], -10.0);
        r.change_route(0, input, vec![all[0]]);
        r.change_route(0, input, all.clone());
        assert_eq!(r.session.racks[0].out_db(&all[1]), -10.0, "débranchée puis rebranchée : pas de saut à 0 dB");
        assert_eq!(r.session.racks[0].id, id);
        // Un autre rack ne reprend pas ce niveau.
        r.change_route(1, input, all.clone());
        assert_eq!(r.session.racks[1].out_db(&all[1]), 0.0);
    }

    #[test]
    fn a_second_failure_does_not_hide_the_first() {
        let mut r = quatre_scenes(0);
        r.fail("Un");
        r.fail("Un");
        assert_eq!(r.failure.as_ref().map(|f| (f.text.as_str(), f.more)), Some(("Un", 0)), "le même ne compte qu'une fois");
        r.fail("Deux");
        assert_eq!(r.failure.as_ref().map(|f| (f.text.as_str(), f.more)), Some(("Deux", 1)));
        r.warn_at(crate::rack::Cure::Midi, "GO pas écouté");
        assert_eq!(r.failure.as_ref().map(|f| (f.text.as_str(), f.more, f.soft)), Some(("Deux", 2, false)), "un avertissement ne cache pas un échec");
        r.failure = None;
        r.warn_at(crate::rack::Cure::Midi, "GO pas écouté");
        r.warn_at(crate::rack::Cure::Midi, "GO et Précédente pas écoutés");
        assert_eq!(r.failure.as_ref().map(|f| (f.text.as_str(), f.more)), Some(("GO et Précédente pas écoutés", 0)), "le même avertissement, mis à jour");
    }

    #[test]
    fn undo_covers_switches_colors_and_names() {
        let mut r = quatre_scenes(0);
        let (id, uid) = (r.chains[1].id, r.chains[1].plugins[0].uid);
        let bypass = |r: &Rack| r.chains[1].plugins[0].flags.bypass.load(Ordering::Relaxed);
        r.switch(Switch::Bypass(uid), true);
        r.switch(Switch::RackOn(id), false);
        r.switch(Switch::Phase(id), true);
        r.set_rack_color(1, 5);
        r.rename_rack(1, "Nylon");
        // Le nom s'écrit lettre par lettre : un seul geste.
        for t in ["Re", "Ref", "Refrain"] {
            r.write(Words::Scene(1), t);
        }
        r.write(Words::Note(1), "Sans la caisse claire");
        let all = |r: &Rack| {
            let c = &r.session.racks[1];
            (bypass(r), c.on, c.invert, c.color, c.name.clone(), r.session.snapshots[1].name.clone(), r.session.snapshots[1].note.clone())
        };
        let after = all(&r);
        assert_eq!(after, (true, false, true, 5, "Nylon".into(), "Refrain".into(), "Sans la caisse claire".into()));
        let was_color = 1;
        for _ in 0..7 {
            r.undo().unwrap();
        }
        assert_eq!(all(&r), (false, true, false, was_color, "Guitare".into(), "B".into(), String::new()));
        for _ in 0..7 {
            r.redo().unwrap();
        }
        assert_eq!(all(&r), after);
        // Rien n'a changé : rien à annuler.
        let last = r.undo_label().map(str::to_string);
        r.rename_rack(1, "Nylon");
        r.set_rack_color(1, 5);
        r.switch(Switch::Phase(id), true);
        assert_eq!(r.undo_label().map(str::to_string), last);
    }

    #[test]
    fn undo_brings_back_a_deleted_scene_its_place_and_its_command() {
        let mut r = quatre_scenes(1);
        r.snapshot_delete(1);
        assert_eq!(scenes(&r), "ACD");
        r.undo();
        assert_eq!(scenes(&r), "ABCD");
        assert_eq!(r.current_scene(), Some(1), "elle est de nouveau en cours");
        let mut b: Vec<_> = r.session.midi_bindings.iter().map(|b| b.target).collect();
        b.sort_by_key(|t| format!("{t:?}"));
        assert_eq!(b, [Target::Scene(1), Target::Scene(3)]);
        // Une autre scène rappelée entre-temps : d'abord ce rappel s'annule, puis la suppression.
        let mut r = quatre_scenes(1);
        r.snapshot_delete(1);
        r.scene_next();
        let name = |r: &Rack| r.current_scene().map(|k| r.session.snapshots[k].name.clone());
        assert_eq!(name(&r), Some("C".into()));
        r.undo();
        assert_eq!((name(&r), scenes(&r)), (None, "ACD".into()));
        r.undo();
        assert_eq!((name(&r), scenes(&r)), (Some("B".into()), "ABCD".into()));
    }

    #[test]
    fn undo_gives_a_replaced_scene_its_settings_back() {
        let mut r = quatre_scenes(0);
        let old = r.session.snapshots[2].entries[0].comp.clone();
        r.chains[1].plugins[0].set_states(&essai::state(0.9, 0), &[]);
        r.snapshot_update(2);
        assert_ne!(r.session.snapshots[2].entries[0].comp, old);
        r.undo();
        assert_eq!(r.session.snapshots[2].entries[0].comp, old);
        assert_eq!(r.current_scene(), Some(0));
        r.redo();
        assert_ne!(r.session.snapshots[2].entries[0].comp, old);
    }

    #[test]
    fn a_whole_fader_move_is_one_step() {
        let mut r = trois();
        let id = r.chains[1].id;
        for v in [-1.0, -2.5, -4.0] {
            r.set_gain(Gain::Rack(id), v);
        }
        r.set_gain(Gain::Trim(id), 6.0);
        assert_eq!(r.undo_label(), Some("Trim de « Guitare »"));
        r.undo();
        assert_eq!((r.gain(Gain::Trim(id)), r.gain(Gain::Rack(id))), (Some(0.0), Some(-4.0)));
        r.undo();
        assert_eq!(r.gain(Gain::Rack(id)), Some(0.0), "tout le mouvement d'un coup");
        r.redo();
        assert_eq!(r.gain(Gain::Rack(id)), Some(-4.0));
        // Après un Annuler, un nouveau mouvement se note à part.
        r.set_gain(Gain::Rack(id), -10.0);
        r.undo();
        assert_eq!(r.gain(Gain::Rack(id)), Some(-4.0));
        // La même valeur n'est pas un geste.
        let n = r.undo_label().map(str::to_string);
        r.set_gain(Gain::Master, r.session.master_db);
        assert_eq!(r.undo_label().map(str::to_string), n);
    }

    #[test]
    fn undo_moves_things_back() {
        let mut r = quatre_scenes(0);
        r.snapshot_move(0, 3);
        assert_eq!(scenes(&r), "BCDA");
        r.undo();
        assert_eq!(scenes(&r), "ABCD");
        let u = uids(&r, 1);
        r.move_to(1, u[0], 1);
        r.undo();
        assert_eq!(uids(&r, 1), u);
        r.move_rack(0, 2);
        assert_eq!(names(&r), ["Guitare", "Basse", "Chant"]);
        r.undo();
        assert_eq!(names(&r), ["Chant", "Guitare", "Basse"]);
    }

    #[test]
    fn undo_restores_a_cable_and_its_level() {
        let mut r = trois();
        let o = OutPair { l: 0, r: 1 };
        r.set_out_level(1, o, -6.0);
        r.change_route(1, (4, 4), vec![]);
        assert!(r.session.racks[1].outs.is_empty());
        r.undo();
        let c = &r.session.racks[1];
        assert_eq!((c.in_l, c.in_r, c.outs.clone(), c.out_db(&o)), (1, 1, vec![o], -6.0));
        r.redo();
        assert_eq!((r.session.racks[1].in_l, r.session.racks[1].outs.len()), (4, 0));
    }

    #[test]
    fn undo_restores_midi_assignments() {
        let mut r = trois();
        r.set_bindings("Assignation retirée", vec![key('A', Target::Next)]);
        r.set_bindings("Assignation retirée", vec![]);
        assert_eq!(r.undo().as_deref(), Some("Assignation retirée"));
        assert_eq!(r.session.midi_bindings, [key('A', Target::Next)]);
    }

    #[test]
    fn undo_takes_back_what_was_added() {
        let mut r = trois();
        let k = r.duplicate_rack(1).unwrap();
        assert_eq!(k, 3);
        r.undo();
        assert_eq!(names(&r), ["Chant", "Guitare", "Basse"]);
        let u = uids(&r, 1);
        r.set_current(1);
        r.add_plugin(&essai::gain()).unwrap();
        r.undo();
        assert_eq!(uids(&r, 1), u);
        r.snapshot_new();
        r.undo();
        assert!(r.session.snapshots.is_empty());
    }

    #[test]
    fn undo_restores_the_number_of_racks_in_one_step() {
        let mut r = trois();
        r.set_base_racks(8);
        assert_eq!(r.chains.len(), 8);
        r.undo();
        assert_eq!(r.chains.len(), 3);
        r.redo();
        assert_eq!(r.chains.len(), 8);
    }

    #[test]
    fn a_new_gesture_forgets_what_could_be_redone_and_a_project_change_forgets_all() {
        let mut r = quatre_scenes(0);
        assert!(r.undo_label().is_some() && r.redo_label().is_none());
        r.snapshot_delete(3);
        assert_eq!(r.undo_label(), Some("Scène « D » supprimée"));
        r.undo();
        assert_eq!(r.redo_label(), Some("Scène « D » supprimée"));
        r.snapshot_move(0, 1);
        assert!(r.redo_label().is_none());
        for _ in 0..MAX_STEPS + 30 {
            r.snapshot_move(0, 1);
        }
        let mut n = 0;
        while r.undo().is_some() {
            n += 1;
        }
        assert_eq!(n, MAX_STEPS);
        r.snapshot_move(0, 1);
        r.forget_steps();
        assert!(r.undo_label().is_none() && r.undo().is_none());
    }
}
