//! MIDI côté interface : les appareils branchés (seuls les appareils allumés sont ouverts),
//! les messages reçus et leur journal, les touches du clavier, et le mode MIDI
//! « Apprendre partout » : toute l'appli passe en ambre, on clique ce qu'on veut piloter,
//! puis on touche la pédale, le contrôleur ou une touche du clavier.

use crate::rack::Cure;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Response, Stroke};

use super::ua::{self, caps};
use super::{Action, App, View};
use crate::control::{self, Incoming, Target, Trigger, ANY_DEVICE};
use crate::midi;
use crate::session::MidiDevice;
use crate::ui::widgets::Hint;

/// Le clavier de l'ordi, dans le journal et les témoins d'activité.
pub(super) const KEYBOARD: u64 = u64::MAX;
/// Lignes gardées dans le journal « Ce qui arrive en ce moment ».
const LOG_MAX: usize = 60;
/// Les appareils branchés sont relus toutes les deux secondes.
const POLL: Duration = Duration::from_secs(2);

/// Une ligne du journal.
pub(super) struct LogRow {
    pub at: Instant,
    pub dev: u64,
    pub msg: String,
    pub result: String,
}

/// Un appareil tel que la page MIDI le montre.
pub(super) struct DevView {
    pub cfg: MidiDevice,
    pub present: bool,
    pub listening: bool,
}

/// Mode d'emploi du mode MIDI, du plus long au plus court : il ne cite que ce qui est à l'écoute.
fn learn_help(pedal: bool, keys: bool) -> [String; 3] {
    let what = match (pedal, keys) {
        (true, true) => "touche ta pédale, ton contrôleur ou une lettre du clavier",
        (true, false) => "touche ta pédale ou ton contrôleur",
        (false, true) => "touche une lettre du clavier",
        (false, false) => "touche ta pédale, une fois allumée",
    };
    [format!("Clique ce que tu veux piloter, puis {what}"), format!("Clique un bouton, puis {what}"), "Clique un bouton".into()]
}

/// Message lisible pour le journal, en capitales : « CC 21 = 127 · CAN. 1 ».
/// Les notes relâchées ne sont pas montrées (elles doubleraient chaque note).
pub(super) fn msg_text(msg: &[u8; 3]) -> Option<String> {
    let ch = (msg[0] & 0x0F) + 1;
    let (a, b) = (msg[1], msg[2]);
    Some(match msg[0] & 0xF0 {
        0x90 if b > 0 => format!("NOTE {a} · CAN. {ch}"),
        0x80 | 0x90 => return None,
        0xB0 => format!("CC {a} = {b} · CAN. {ch}"),
        0xC0 => format!("PC {a} · CAN. {ch}"),
        0xE0 => format!("PITCH BEND · CAN. {ch}"),
        0xD0 | 0xA0 => format!("PRESSION · CAN. {ch}"),
        _ => return None,
    })
}

/// « il y a 4 s ».
pub(super) fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    match s {
        0 => "à l'instant".into(),
        1..=59 => format!("il y a {s} s"),
        60..=3599 => format!("il y a {} min", s / 60),
        _ => "il y a longtemps".into(),
    }
}

/// Une commande apprise peut-elle vraiment arriver jusqu'ici ?
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ear {
    Heard,
    /// Le clavier de l'ordi est éteint.
    KeysOff,
    /// Son appareil est branché mais éteint ; sans nom, aucun appareil n'est allumé.
    Off(Option<String>),
    Unplugged(String),
    /// Allumé, mais il ne s'ouvre pas.
    Refused(String),
    /// Écouté, mais sur un autre canal.
    Channel(String),
}

impl Ear {
    /// En un mot, sur la ligne de l'assignation.
    pub(super) fn word(&self) -> &'static str {
        match self {
            Ear::Heard => "",
            Ear::KeysOff => "CLAVIER ÉTEINT",
            Ear::Off(_) => "PAS ÉCOUTÉ",
            Ear::Unplugged(_) => "DÉBRANCHÉ",
            Ear::Refused(_) => "NE S'OUVRE PAS",
            Ear::Channel(_) => "AUTRE CANAL",
        }
    }

    /// Ce qui se passe, et quoi faire.
    pub(super) fn why(&self) -> String {
        match self {
            Ear::Heard => String::new(),
            Ear::KeysOff => "Le clavier de l'ordi est éteint dans la page MIDI".into(),
            Ear::Off(Some(n)) => format!("« {n} » est éteint dans la page MIDI"),
            Ear::Off(None) => "Aucun appareil MIDI allumé : allume le tien dans la page MIDI".into(),
            Ear::Unplugged(n) if n.is_empty() => "Son appareil n'est pas branché".into(),
            Ear::Unplugged(n) => format!("« {n} » n'est pas branché"),
            Ear::Refused(n) => format!("« {n} » ne s'ouvre pas : un autre logiciel l'utilise sans doute"),
            Ear::Channel(n) => format!("« {n} » n'est pas écouté sur ce canal (à changer en bas à gauche de la page MIDI)"),
        }
    }

    /// La même chose en quelques mots, pour la ligne du bas : lisible en entier dans la plus petite fenêtre.
    pub(super) fn brief(&self) -> String {
        match self {
            Ear::Heard => String::new(),
            Ear::KeysOff => "clavier de l'ordi éteint, page MIDI".into(),
            Ear::Off(Some(n)) => format!("« {n} » éteint, page MIDI"),
            Ear::Off(None) => "aucun appareil MIDI allumé".into(),
            Ear::Unplugged(n) if n.is_empty() => "appareil débranché".into(),
            Ear::Unplugged(n) => format!("« {n} » débranché"),
            Ear::Refused(n) => format!("« {n} » pris par un autre logiciel"),
            Ear::Channel(n) => format!("« {n} », canal à changer page MIDI"),
        }
    }

    /// Un clic peut-il suffire à la faire entendre ?
    pub(super) fn fixable(&self) -> bool {
        matches!(self, Ear::KeysOff | Ear::Off(Some(_)) | Ear::Refused(_))
    }
}

pub(super) fn ear(b: &control::Binding, devs: &[DevView], keys_on: bool) -> Ear {
    let ch = match b.trigger {
        Trigger::Key(_) => return if keys_on { Ear::Heard } else { Ear::KeysOff },
        Trigger::Note { ch, .. } | Trigger::Cc { ch, .. } => ch,
    };
    let of = |d: &DevView| {
        let n = d.cfg.name.clone();
        if !d.present {
            Ear::Unplugged(n)
        } else if !d.cfg.on {
            Ear::Off(Some(n))
        } else if !d.listening {
            Ear::Refused(n)
        } else if d.cfg.channel.is_some_and(|c| c != ch) {
            Ear::Channel(n)
        } else {
            Ear::Heard
        }
    };
    if b.dev != ANY_DEVICE {
        return devs.iter().find(|d| control::device_id(&d.cfg.name) == b.dev).map_or(Ear::Unplugged(String::new()), of);
    }
    // De n'importe où : il suffit d'un appareil qui l'entend.
    if devs.iter().any(|d| of(d) == Ear::Heard) {
        return Ear::Heard;
    }
    let mut here = devs.iter().filter(|d| d.present);
    match (here.next(), here.next()) {
        (Some(only), None) => of(only),
        _ => Ear::Off(None),
    }
}

impl App {
    // -----------------------------------------------------------------------
    // Appareils
    // -----------------------------------------------------------------------

    /// Relit les appareils branchés (toutes les deux secondes, ou tout de suite si `force`),
    /// ouvre les appareils allumés et ferme ceux qu'on a éteints ou débranchés.
    pub(super) fn midi_sync(&mut self, force: bool) {
        if !force && self.midi_poll.is_some_and(|t| t.elapsed() < POLL) {
            return;
        }
        self.midi_poll = Some(Instant::now());
        self.midi_ports = midi::list_ports();
        if force {
            self.midi_failed.clear();
        }
        let ports = &self.midi_ports;
        // Débranché : on réessaiera quand il reviendra.
        self.midi_failed.retain(|n| ports.contains(n));
        let want: Vec<String> = self.rack.session.midi_devices.iter().filter(|d| d.on && ports.contains(&d.name)).map(|d| d.name.clone()).collect();
        self.midi_conns.retain(|c| want.contains(&c.port_name));
        for name in want {
            if self.midi_conns.iter().any(|c| c.port_name == name) || self.midi_failed.contains(&name) {
                continue;
            }
            let ctx = self.ctx.clone();
            match midi::connect(&name, self.midi_tx.clone(), move || ctx.request_repaint()) {
                Ok(m) => {
                    self.midi_conns.push(m);
                    self.rack.info(format!("MIDI : {name} écouté"));
                }
                Err(e) => {
                    self.rack.fail_at(Cure::Midi, format!("« {name} » ne s'ouvre pas ({e:#}) : un autre logiciel l'utilise peut-être"));
                    self.midi_failed.push(name);
                }
            }
        }
    }

    /// Appareils connus puis appareils branchés jamais réglés.
    pub(super) fn midi_devices(&self) -> Vec<DevView> {
        let mut out: Vec<DevView> = self
            .rack
            .session
            .midi_devices
            .iter()
            .map(|d| DevView { cfg: d.clone(), present: self.midi_ports.contains(&d.name), listening: self.midi_conns.iter().any(|c| c.port_name == d.name) })
            .collect();
        for p in &self.midi_ports {
            if !out.iter().any(|d| &d.cfg.name == p) {
                out.push(DevView { cfg: MidiDevice::new(p), present: true, listening: false });
            }
        }
        out
    }

    /// Allume (ou rouvre) ce qu'il faut pour entendre une assignation.
    pub(super) fn midi_hear(&mut self, e: &Ear) {
        match e {
            Ear::KeysOff => {
                self.rack.session.keys_on = true;
                self.rack.mark_dirty();
                self.midi_sel = None;
            }
            Ear::Off(Some(n)) | Ear::Refused(n) => {
                self.midi_device_mut(n).on = true;
                self.midi_sel = Some(n.clone());
                self.midi_sync(true);
            }
            _ => {}
        }
    }

    /// La commande de GO que rien n'écoute, et pourquoi : « CC 80 · CAN. 1 · PAS ÉCOUTÉ ».
    pub(super) fn go_deaf(&self) -> Option<String> {
        self.midi_deaf().into_iter().find(|(b, _)| b.target == Target::Next).map(|(b, e)| format!("{} · {}", b.trigger.tag(), e.word()))
    }

    /// Un appareil MIDI est-il vraiment à l'écoute ? Le clavier de l'ordi ne compte pas.
    pub(super) fn pedal_on(&self) -> bool {
        !self.midi_conns.is_empty()
    }

    /// Commandes de jeu (GO, scènes, couper) que rien n'écoute : à dire avant le concert.
    pub(super) fn midi_deaf(&self) -> Vec<(control::Binding, Ear)> {
        let devs = self.midi_devices();
        let binds = self.rack.session.midi_bindings.iter();
        binds.map(|b| (*b, ear(b, &devs, self.rack.session.keys_on))).filter(|(_, e)| *e != Ear::Heard).collect()
    }

    /// Réglages d'un appareil, créés à la première modification.
    pub(super) fn midi_device_mut(&mut self, name: &str) -> &mut MidiDevice {
        self.rack.mark_dirty();
        let list = &mut self.rack.session.midi_devices;
        match list.iter().position(|d| d.name == name) {
            Some(i) => &mut list[i],
            None => {
                list.push(MidiDevice::new(name));
                list.last_mut().unwrap()
            }
        }
    }

    /// L'appareil a-t-il envoyé quelque chose il y a moins de `ms` millisecondes ?
    pub(super) fn midi_active(&self, dev: u64, ms: u64) -> bool {
        self.midi_seen.get(&dev).is_some_and(|t| t.elapsed() < Duration::from_millis(ms))
    }

    // -----------------------------------------------------------------------
    // Messages reçus
    // -----------------------------------------------------------------------

    fn midi_log(&mut self, dev: u64, msg: String, result: String) {
        self.midi_log.push_front(LogRow { at: Instant::now(), dev, msg, result });
        self.midi_log.truncate(LOG_MAX);
    }

    /// Messages arrivés depuis l'image précédente.
    pub(super) fn midi_receive(&mut self) {
        // L'assignation n'est plus à l'écran (F11, autre page) : elle ne retient plus la pédale.
        if self.stage || self.view != super::View::Midi {
            self.midi_draft = None;
            self.midi_learn_draft = false;
        }
        while let Ok((dev, msg)) = self.midi_rx.try_recv() {
            self.midi_seen.insert(dev, Instant::now());
            let cfg = self.rack.session.midi_devices.iter().find(|d| control::device_id(&d.name) == dev).cloned();
            let text = msg_text(&msg);
            if let Some(c) = cfg.as_ref().and_then(|d| d.channel) {
                if msg[0] & 0x0F != c {
                    if let Some(t) = text {
                        self.midi_log(dev, t, "canal non écouté".into());
                    }
                    continue;
                }
            }
            let result = match control::decode(&msg) {
                Incoming::Program(pc) => {
                    let k = pc as usize;
                    let n = self.rack.session.snapshots.len();
                    if self.learn_all || self.learning.is_some() || self.midi_draft.is_some() {
                        // On assigne : rien ne doit changer dans les racks.
                        let what = if !cfg.as_ref().is_none_or(|d| d.program_change) {
                            "il n'est pas suivi, à allumer en bas à gauche de la page MIDI".to_string()
                        } else if k < n {
                            format!("il rappelle déjà la scène {}, rien à apprendre", k + 1)
                        } else {
                            format!("pas de scène {} dans ce projet", k + 1)
                        };
                        self.learn_done = Some((format!("PC {pc} reçu : {what}"), Instant::now()));
                        if self.midi_draft.is_some() {
                            self.rack.info(format!("PC {pc} reçu : {what}"));
                        }
                        "PC : rien n'est rappelé pendant l'apprentissage".to_string()
                    } else if !cfg.as_ref().is_none_or(|d| d.program_change) {
                        "PC non suivi (à allumer en bas à gauche)".to_string()
                    } else if k < n {
                        let name = self.rack.session.snapshots[k].name.clone();
                        self.rack.snapshot_recall(k);
                        format!("› Scène {} « {name} »", k + 1)
                    } else {
                        format!("pas de scène {}", k + 1)
                    }
                }
                Incoming::Press(trigger) => self.midi_press(dev, trigger),
                // Pédale relâchée (CC sous 64) : on dit seulement si elle pilote quelque chose.
                Incoming::Other => match msg[0] & 0xF0 {
                    0xB0 if control::find(&self.rack.session.midi_bindings, dev, Trigger::Cc { ch: msg[0] & 0x0F, cc: msg[1] }).is_some() => "relâchée".into(),
                    _ => "rien d'assigné".into(),
                },
            };
            if let Some(t) = text {
                self.midi_log(dev, t, result);
            }
        }
    }

    /// Une pression (note, pédale enfoncée, touche) : apprise si une commande l'attend,
    /// jouée sinon. Rend ce qui s'est passé, pour le journal.
    pub(super) fn midi_press(&mut self, dev: u64, trigger: Trigger) -> String {
        if self.midi_learn_draft {
            if let Some(d) = self.midi_draft.as_mut() {
                d.trigger = Some(trigger);
                d.dev = if matches!(trigger, Trigger::Key(_)) { ANY_DEVICE } else { dev };
            }
            self.midi_learn_draft = false;
            return "› déclencheur de l'assignation".into();
        }
        if self.midi_draft.is_some() {
            // On assigne : la pédale ne joue pas en douce derrière la fenêtre.
            self.rack.info(format!("{} reçu : rien n'est joué tant que l'assignation est ouverte", trigger.tag()));
            return "assignation ouverte : rien n'est joué".into();
        }
        if let Some(target) = self.learning.take() {
            let dev = if dev == KEYBOARD { ANY_DEVICE } else { dev };
            let mut all = self.rack.session.midi_bindings.clone();
            control::learn(&mut all, dev, trigger, target);
            let what = self.target_label(target);
            self.rack.set_bindings(&format!("Commande MIDI de « {what} »"), all);
            self.rack.info(format!("MIDI appris : {} pour {what}", trigger.label()));
            self.learn_done = Some((format!("Appris : {} › {}", trigger.tag(), self.target_short(target)), Instant::now()));
            self.rack.mark_dirty();
            return format!("appris › {what}");
        }
        if self.learn_all {
            self.learn_done = Some((format!("{} reçu : clique d'abord ce que tu veux piloter", trigger.tag()), Instant::now()));
            return "mode MIDI : clique d'abord ce que tu veux piloter".into();
        }
        let dev = if dev == KEYBOARD { ANY_DEVICE } else { dev };
        match control::find(&self.rack.session.midi_bindings, dev, trigger) {
            Some(t) => {
                let l = self.target_label(t);
                self.midi_hit = Some((trigger, t, Instant::now()));
                self.rack.run(t);
                format!("› {l}")
            }
            None => "rien d'assigné".into(),
        }
    }

    /// Touches A à Z : jouées si elles sont assignées, apprises si une commande attend.
    /// Appelé avec les raccourcis, hors saisie de texte.
    pub(super) fn midi_keys(&mut self, ctx: &egui::Context) {
        if !self.rack.session.keys_on {
            return;
        }
        let waiting = self.learning.is_some() || self.midi_learn_draft || self.learn_all;
        let binds = &self.rack.session.midi_bindings;
        let mut pressed = Vec::new();
        ctx.input_mut(|i| {
            for c in control::KEYS {
                let Some(key) = egui::Key::from_name(&c.to_string()) else { continue };
                let assigned = control::find(binds, ANY_DEVICE, Trigger::Key(c)).is_some();
                if (assigned || waiting) && i.consume_key(egui::Modifiers::NONE, key) {
                    pressed.push(c);
                }
            }
        });
        for c in pressed {
            self.midi_seen.insert(KEYBOARD, Instant::now());
            let r = self.midi_press(KEYBOARD, Trigger::Key(c));
            self.midi_log(KEYBOARD, format!("TOUCHE {c}"), r);
        }
    }

    /// Nom court d'une commande, pour le bandeau ambre : « Synthé · bypass ».
    pub(super) fn target_short(&self, t: Target) -> String {
        let rack = |id: u64| self.rack.rack_index(id).map(|k| self.rack.session.racks[k].name.clone()).unwrap_or_else(|| "rack retiré".into());
        match t {
            Target::Next => "GO".into(),
            Target::Previous => "Précédente".into(),
            Target::Mute => "Couper tout".into(),
            Target::Scene(k) => format!("Scène {}", k + 1),
            Target::RackOn(id) => format!("{} · bypass", rack(id)),
            Target::RackMute(id) => format!("{} · muet", rack(id)),
            Target::RackSolo(id) => format!("{} · solo", rack(id)),
            Target::Bypass(uid) => match self.rack.locate(uid) {
                Some((k, i)) => format!("{} · bypass", self.rack.chains[k].plugins[i].entry.name),
                None => "plugin retiré".into(),
            },
        }
    }

    // -----------------------------------------------------------------------
    // Mode MIDI « Apprendre partout »
    // -----------------------------------------------------------------------

    pub(super) fn set_learn_all(&mut self, on: bool) {
        self.learn_all = on;
        self.learning = None;
        self.learn_done = None;
        if on {
            let [help, ..] = learn_help(self.pedal_on(), self.rack.session.keys_on);
            self.rack.status(help);
        }
    }

    /// Ce bouton peut se piloter. En mode MIDI, il est cerclé d'ambre et son clic le choisit
    /// (rend vrai : le bouton ne fait alors pas son effet habituel).
    pub(super) fn learn_spot(&self, resp: &Response, target: Target, actions: &mut Vec<Action>) -> bool {
        if !self.learn_all {
            return false;
        }
        // Seulement ce qu'on voit : un rack sorti de l'écran en défilant n'est pas entouré.
        if resp.interact_rect.width() > 4.0 && resp.interact_rect.height() > 4.0 {
            resp.ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<(Rect, Target)>>(marks_id()).push((resp.interact_rect, target)));
        }
        let _ = resp.clone().hint(format!("Mode MIDI · {} : clique, puis touche ta pédale ou une touche du clavier", self.target_short(target)));
        if resp.clicked() {
            actions.push(Action::Learn(target));
        }
        true
    }

    /// Bandeau ambre à la place de la barre de titre.
    pub(super) fn learn_band(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        ua::vgrad(&p, r, &[(0.0, ua::AMBER), (1.0, ua::AMBER_LOW)]);
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let c = pos2(r.left() + 20.0, r.center().y);
        p.circle_filled(c, 9.0, Color32::from_rgba_unmultiplied(27, 18, 0, 64));
        p.circle_filled(c, 6.0, ua::AMBER_INK);
        let t = p.text(pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, "MODE MIDI", caps(15.0), ua::AMBER_INK);
        // Terminé.
        let f = caps(13.0);
        let bw = p.layout_no_wrap("TERMINÉ".into(), f.clone(), ua::AMBER).size().x + 28.0;
        let br = Rect::from_min_size(pos2(r.right() - 12.0 - bw, r.center().y - 14.0), vec2(bw, 28.0));
        let resp = ui.interact(br, egui::Id::unique("learn_done"), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "TERMINÉ"));
        p.rect_filled(br, 4.0, if resp.hovered() { ua::AMBER_INK_HOT } else { ua::AMBER_INK });
        p.text(br.center(), Align2::CENTER_CENTER, "TERMINÉ", f, ua::AMBER);
        if resp.hint("Quitter le mode MIDI (Échap)").clicked() {
            self.set_learn_all(false);
            self.rack.status("Mode MIDI terminé");
            return;
        }
        // Ici, COUPER TOUT coupe : celui de la Console s'assigne pendant ce temps.
        let mut end = br.left() - 16.0;
        let fault = self.fault();
        if fault.as_ref().is_none_or(|f| f.fix.still_loud()) {
            end = self.bar_cut(ui, br.left() - 10.0, true, actions) - 16.0;
        }
        // Une panne se dit aussi pendant qu'on assigne, et se répare de là.
        if let Some(a) = fault {
            let af = caps(14.0);
            let wide = |t: &str| p.layout_no_wrap(t.to_string(), af.clone(), ua::AMBER_INK).size().x;
            let fix = a.fix.label();
            let bw = wide(fix) + 20.0;
            let ar = Rect::from_min_max(pos2(end - wide(a.title) - 24.0 - bw, r.center().y - 14.0), pos2(end, r.center().y + 14.0));
            p.rect_filled(ar, 4.0, ua::RED);
            p.text(pos2(ar.left() + 12.0, ar.center().y), Align2::LEFT_CENTER, a.title, af.clone(), ua::AMBER_INK);
            let b = Rect::from_min_max(pos2(ar.right() - bw - 3.0, ar.top() + 3.0), ar.max - vec2(3.0, 3.0));
            let resp = ui.interact(b, egui::Id::unique("learn_fault"), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fix));
            p.rect_filled(b, 3.0, if resp.hovered() { ua::AMBER_INK_HOT } else { ua::AMBER_INK });
            p.text(b.center(), Align2::CENTER_CENTER, fix, af, Color32::WHITE);
            if resp.hint(format!("{} {}", a.text, a.fix.hint())).clicked() {
                self.remedy(a.fix, actions);
            }
            end = ar.left() - 16.0;
        }
        // État : ce qui attend, ou ce qu'on vient d'apprendre.
        let state = match (self.learning, &self.learn_done) {
            (Some(t), _) => format!("{} : en attente…", self.target_short(t)),
            (None, Some((s, at))) if at.elapsed() < Duration::from_secs(5) => s.clone(),
            _ => String::new(),
        };
        let sf = FontId::new(13.0, crate::ui::theme::strong());
        let sw = p.layout_no_wrap(state.clone(), sf.clone(), ua::AMBER_INK).size().x;
        p.text(pos2(end, r.center().y), Align2::RIGHT_CENTER, state, sf, ua::AMBER_INK);
        let mut end = if sw > 0.0 { end - sw - 24.0 } else { end };
        // Pas de pédale à l'écoute : le dire, et mener à la page qui l'allume.
        let pedal = self.pedal_on();
        if !pedal && self.view != View::Midi {
            let f = caps(13.0);
            let bw = p.layout_no_wrap("ALLUMER MA PÉDALE".into(), f.clone(), ua::AMBER).size().x + 24.0;
            let b = Rect::from_min_max(pos2(end - bw, r.center().y - 14.0), pos2(end, r.center().y + 14.0));
            let resp = ui.interact(b, egui::Id::unique("learn_pedal"), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "ALLUMER MA PÉDALE"));
            p.rect_filled(b, 4.0, Color32::from_black_alpha(if resp.hovered() { 40 } else { 0 }));
            p.rect_stroke(b, 4.0, Stroke::new(1.5, ua::AMBER_INK), egui::StrokeKind::Inside);
            p.text(b.center(), Align2::CENTER_CENTER, "ALLUMER MA PÉDALE", f, ua::AMBER_INK);
            if resp.hint("Aucun appareil MIDI n'est allumé : va l'allumer dans la page MIDI").clicked() {
                self.view = View::Midi;
            }
            end = b.left() - 16.0;
        }
        let room = end - (t.right() + 18.0);
        let help = FontId::new(14.0, crate::ui::theme::strong());
        for text in learn_help(pedal, self.rack.session.keys_on) {
            if p.layout_no_wrap(text.clone(), help.clone(), ua::AMBER_INK).size().x <= room {
                p.text(pos2(t.right() + 18.0, r.center().y), Align2::LEFT_CENTER, text, help, ua::AMBER_INK);
                break;
            }
        }
    }

    /// Teinte ambre sur toute l'appli, puis le cercle et l'étiquette de chaque bouton pilotable.
    /// Appelé en fin d'image.
    pub(super) fn learn_overlay(&self, ctx: &egui::Context) {
        let marks: Vec<(Rect, Target)> = ctx.data_mut(|d| d.remove_temp(marks_id())).unwrap_or_default();
        if !self.learn_all {
            return;
        }
        let screen = ctx.content_rect();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("learn_overlay")));
        let amber = |a: u8| Color32::from_rgba_unmultiplied(255, 176, 32, a);
        p.rect_filled(screen, 0.0, amber(16));
        for i in 0..10 {
            let a = (34.0 * (1.0 - i as f32 / 10.0)) as u8;
            p.rect_stroke(screen.shrink(4.0 + i as f32 * 5.0), 0.0, Stroke::new(5.0, amber(a)), egui::StrokeKind::Inside);
        }
        p.rect_stroke(screen, 0.0, Stroke::new(4.0, ua::AMBER), egui::StrokeKind::Inside);
        let tf = FontId::new(13.0, crate::ui::theme::strong());
        for (r, t) in marks {
            let pending = self.learning == Some(t);
            let mut tag = control::trigger_of(&self.rack.session.midi_bindings, t).map(|g| g.tag());
            if t == Target::Next {
                tag = Some(match tag {
                    Some(g) => format!("{g} · ESPACE"),
                    None => "ESPACE".into(),
                });
            }
            if pending {
                for k in 1..=4 {
                    p.rect_stroke(r.expand(3.0 + k as f32 * 2.0), 6.0 + k as f32 * 2.0, Stroke::new(2.0, amber(120 / k as u8)), egui::StrokeKind::Outside);
                }
                p.rect_stroke(r.expand(1.0), 5.0, Stroke::new(3.0, ua::AMBER), egui::StrokeKind::Outside);
            } else {
                p.rect_stroke(r.expand(1.0), 5.0, Stroke::new(1.5, amber(190)), egui::StrokeKind::Outside);
            }
            // Les scènes montrent déjà leur commande dans le conducteur.
            let text = if pending { Some("EN ATTENTE…".to_string()) } else if matches!(t, Target::Scene(_)) { None } else { tag };
            if let Some(text) = text {
                let (bg, ink) = if pending { (ua::AMBER, ua::AMBER_INK) } else { (ua::DARK, ua::AMBER) };
                let g = p.layout_no_wrap(text, tf.clone(), ink);
                let tr = Rect::from_min_size(pos2(r.right() + 6.0 - g.size().x - 10.0, r.top() - 13.0), vec2(g.size().x + 10.0, 20.0));
                p.rect_filled(tr.translate(vec2(0.0, 1.0)), 3.0, Color32::from_black_alpha(140));
                p.rect_filled(tr, 3.0, bg);
                p.galley(pos2(tr.left() + 5.0, tr.center().y - g.size().y / 2.0), g, ink);
            }
        }
    }
}

fn marks_id() -> egui::Id {
    egui::Id::unique("gaudio_learn_marks")
}

/// Le journal, pour la page MIDI.
pub(super) type Log = VecDeque<LogRow>;

#[cfg(test)]
mod ear_tests {
    use super::*;

    #[test]
    fn the_midi_help_only_names_what_is_listening() {
        for t in learn_help(false, true) {
            assert!(!t.contains("pédale") && !t.contains("contrôleur"), "{t}");
        }
        for t in learn_help(true, false) {
            assert!(!t.contains("clavier"), "{t}");
        }
        assert!(learn_help(true, true)[0].contains("pédale") && learn_help(true, true)[0].contains("clavier"));
        for (p, k) in [(false, false), (false, true), (true, false), (true, true)] {
            let [a, b, c] = learn_help(p, k);
            assert!(a.len() > b.len() && b.len() > c.len(), "du plus long au plus court");
        }
    }

    #[test]
    fn a_command_nobody_listens_to_says_why() {
        let dev = |name: &str, on: bool, present: bool, listening: bool| {
            let mut cfg = MidiDevice::new(name);
            cfg.on = on;
            DevView { cfg, present, listening }
        };
        let of = |name: &str, trigger: Trigger| control::Binding { trigger, target: Target::Next, dev: if name.is_empty() { ANY_DEVICE } else { control::device_id(name) } };
        let cc = Trigger::Cc { ch: 0, cc: 80 };
        let devs = [dev("Pédalier", true, true, true), dev("Pads", false, true, false), dev("Clavier", true, false, false), dev("Table", true, true, false)];
        assert_eq!(ear(&of("Pédalier", cc), &devs, false), Ear::Heard);
        assert_eq!(ear(&of("Pads", cc), &devs, true), Ear::Off(Some("Pads".into())));
        assert_eq!(ear(&of("Clavier", cc), &devs, true), Ear::Unplugged("Clavier".into()));
        assert_eq!(ear(&of("Table", cc), &devs, true), Ear::Refused("Table".into()));
        assert_eq!(ear(&of("Jamais vu", cc), &devs, true), Ear::Unplugged(String::new()));
        assert_eq!((ear(&of("", Trigger::Key('G')), &devs, false), ear(&of("", Trigger::Key('G')), &devs, true)), (Ear::KeysOff, Ear::Heard));
        // « Tous les appareils » : il en faut au moins un d'allumé ; s'il n'y en a qu'un de branché, c'est lui qu'on propose.
        assert_eq!(ear(&of("", cc), &devs, true), Ear::Heard);
        assert_eq!(ear(&of("", cc), &devs[1..3], true), Ear::Off(Some("Pads".into())));
        assert_eq!(ear(&of("", cc), &[], true), Ear::Off(None));
    }

    /// Dans la ligne du bas, à 1200 de large, à côté du bouton « PAGE MIDI » : une soixantaine de signes au plus.
    #[test]
    fn the_short_reason_stays_short() {
        let n = || "Pédalier FCB1010".to_string();
        assert_eq!(Ear::Heard.brief(), "");
        for e in [Ear::KeysOff, Ear::Off(None), Ear::Off(Some(n())), Ear::Unplugged(n()), Ear::Unplugged(String::new()), Ear::Refused(n()), Ear::Channel(n())] {
            let t = e.brief();
            assert!((10..=60).contains(&t.chars().count()), "{e:?} : {t}");
        }
    }
}
