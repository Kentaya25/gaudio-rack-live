//! Page « Assignations MIDI » (direction Régie) : qui déclenche quoi, une ligne par commande.
//! À gauche le contrôleur et le dernier message reçu, au centre la liste des assignations,
//! à droite l'éditeur en quatre étapes : déclencheur, ce qu'il commande, la cible, la réaction.

use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::{Action, App};
use crate::control::{self, Target, Trigger};
use crate::midi;
use crate::ui::theme::*;
use crate::ui::widgets::Hint;

/// Ce qu'une assignation commande (sans sa cible).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Go,
    Previous,
    Scene,
    MuteAll,
    RackOn,
    RackMute,
    Bypass,
}

const KINDS: [(Kind, &str, &str); 7] = [
    (Kind::Go, "GO", "scène suivante"),
    (Kind::Previous, "Précédente", "scène d'avant"),
    (Kind::Scene, "Une scène", "rappel direct"),
    (Kind::MuteAll, "Couper tout", "toute la sortie"),
    (Kind::RackOn, "Allumer un rack", "allumé / éteint"),
    (Kind::RackMute, "Couper un rack", "son / muet"),
    (Kind::Bypass, "Contourner un plugin", "actif / contourné"),
];

/// Assignation en cours de modification.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    /// Assignation d'origine (`None` : nouvelle).
    pub orig: Option<control::Binding>,
    pub trigger: Option<Trigger>,
    pub kind: Kind,
    pub scene: usize,
    pub rack: usize,
    pub plugin: Option<u64>,
}

impl Draft {
    pub fn new() -> Self {
        Draft { orig: None, trigger: None, kind: Kind::Go, scene: 0, rack: 0, plugin: None }
    }
}

fn kind_of(t: Target) -> Kind {
    match t {
        Target::Next => Kind::Go,
        Target::Previous => Kind::Previous,
        Target::Scene(_) => Kind::Scene,
        Target::Mute => Kind::MuteAll,
        Target::RackOn(_) => Kind::RackOn,
        Target::RackMute(_) => Kind::RackMute,
        Target::Bypass(_) => Kind::Bypass,
    }
}

/// Étiquette et couleur d'une famille de commandes.
fn chip(k: Kind) -> (&'static str, Color32) {
    match k {
        // Charte : la couleur dit le sens (vert = GO, jaune = scènes, rouge = coupure, cyan = traitement).
        Kind::Go | Kind::Previous => ("Jeu", LED_GREEN),
        Kind::Scene => ("Scène", SCENE),
        Kind::MuteAll => ("Coupure", LED_RED),
        Kind::RackOn | Kind::RackMute => ("Rack", INK_DIM),
        Kind::Bypass => ("Plugin", PROC),
    }
}

fn group_rank(k: Kind) -> usize {
    match k {
        Kind::Go | Kind::Previous | Kind::MuteAll => 0,
        Kind::Scene => 1,
        Kind::RackOn | Kind::RackMute => 2,
        Kind::Bypass => 3,
    }
}

/// Déclencheur en court, lisible sur une ligne : « Note 36 · can. 10 ».
fn trig_text(t: Trigger) -> String {
    match t {
        Trigger::Note { ch, note } => format!("Note {note} · can. {}", ch + 1),
        Trigger::Cc { ch, cc } => format!("CC {cc} · can. {}", ch + 1),
    }
}

/// Message MIDI brut, lisible : « CC 74 = 92 · can. 1 ».
pub(super) fn describe(msg: &[u8]) -> String {
    let Some(&s) = msg.first() else { return "message vide".into() };
    let ch = (s & 0x0F) + 1;
    let (a, b) = (msg.get(1).copied().unwrap_or(0), msg.get(2).copied().unwrap_or(0));
    match s & 0xF0 {
        0x90 if b > 0 => format!("Note {a} jouée · can. {ch}"),
        0x80 | 0x90 => format!("Note {a} relâchée · can. {ch}"),
        0xB0 => format!("CC {a} = {b} · can. {ch}"),
        0xC0 => format!("Program change {a} · can. {ch}"),
        0xE0 => format!("Pitch bend · can. {ch}"),
        _ => format!("Message {s:02X}"),
    }
}

fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    if s < 1 {
        "à l'instant".into()
    } else if s < 60 {
        format!("il y a {s} s")
    } else if s < 3600 {
        format!("il y a {} min", s / 60)
    } else {
        "il y a plus d'une heure".into()
    }
}

impl App {
    /// La cible du brouillon, si elle est complète.
    fn draft_target(&self, d: &Draft) -> Option<Target> {
        let racks = &self.rack.session.racks;
        Some(match d.kind {
            Kind::Go => Target::Next,
            Kind::Previous => Target::Previous,
            Kind::MuteAll => Target::Mute,
            Kind::Scene => {
                if d.scene >= self.rack.session.snapshots.len() {
                    return None;
                }
                Target::Scene(d.scene)
            }
            Kind::RackOn => Target::RackOn(racks.get(d.rack)?.id),
            Kind::RackMute => Target::RackMute(racks.get(d.rack)?.id),
            Kind::Bypass => Target::Bypass(d.plugin.filter(|u| self.rack.locate(*u).is_some())?),
        })
    }

    /// Ouvre une assignation existante dans l'éditeur.
    pub(super) fn edit_binding(&mut self, b: control::Binding) {
        let mut d = Draft::new();
        d.orig = Some(b);
        d.trigger = Some(b.trigger);
        d.kind = kind_of(b.target);
        match b.target {
            Target::Scene(k) => d.scene = k,
            Target::RackOn(id) | Target::RackMute(id) => d.rack = self.rack.rack_index(id).unwrap_or(0),
            Target::Bypass(uid) => {
                d.plugin = Some(uid);
                d.rack = self.rack.locate(uid).map_or(0, |(k, _)| k);
            }
            _ => {}
        }
        self.midi_draft = Some(d);
        self.midi_learn_draft = false;
    }

    pub(super) fn midi_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink2(vec2(18.0, 16.0));
        let w = inner.width();
        let left_w = if w < 1150.0 { 0.0 } else { 290.0 };
        let right_w = (w * 0.32).clamp(340.0, 460.0);
        let gap = 16.0;
        let left = Rect::from_min_size(inner.min, vec2(left_w, inner.height()));
        let right = Rect::from_min_max(pos2(inner.right() - right_w, inner.top()), inner.max);
        let main = Rect::from_min_max(pos2(if left_w > 0.0 { left.right() + gap } else { inner.left() }, inner.top()), pos2(right.left() - gap, inner.bottom()));
        if left_w > 0.0 {
            let mut c = ui.new_child(UiBuilder::new().max_rect(left).layout(egui::Layout::top_down(egui::Align::Min)));
            self.midi_sources(&mut c);
        }
        self.assign_list(ui, main, left_w == 0.0);
        let mut c = ui.new_child(UiBuilder::new().max_rect(right).layout(egui::Layout::top_down(egui::Align::Min)));
        self.assign_editor(&mut c, actions);
    }

    /// Colonne de gauche : le contrôleur, le dernier message, Program Change, clavier.
    fn midi_sources(&mut self, ui: &mut egui::Ui) {
        let card = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Frame::NONE.fill(PANEL_BOTTOM).corner_radius(16.0).inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui);
            });
            ui.add_space(10.0);
        };
        ui.label(RichText::new("CE QUI PEUT DÉCLENCHER").size(12.0).strong().color(INK_FAINT));
        ui.add_space(6.0);
        card(ui, &mut |ui| {
            let cur = self.midi.as_ref().map(|m| m.port_name.clone());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, if cur.is_some() { LED_GREEN } else { TICK });
                ui.label(RichText::new(if cur.is_some() { "Contrôleur branché" } else { "Aucun contrôleur" }).strong().color(INK));
            });
            ui.add_space(4.0);
            let mut chosen: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("midi_port_page").selected_text(cur.clone().unwrap_or_else(|| "Choisir…".into())).width(ui.available_width() - 4.0).show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_none(), "Aucun").clicked() {
                    chosen = Some(None);
                }
                for p in self.midi_ports.clone() {
                    if ui.selectable_label(cur.as_deref() == Some(p.as_str()), &p).clicked() {
                        chosen = Some(Some(p));
                    }
                }
            });
            if ui.small_button("Actualiser la liste").hint("Rebranche ton pédalier, puis actualise").clicked() {
                self.midi_ports = midi::list_ports();
            }
            if let Some(c) = chosen {
                self.rack.session.midi_input = c.clone();
                self.rack.mark_dirty();
                match c {
                    Some(p) => self.connect_midi(&p),
                    None => self.midi = None,
                }
            }
            if self.midi_ports.is_empty() {
                ui.label(RichText::new("Windows ne voit aucun appareil MIDI.").size(13.0).color(INK_DIM));
            }
        });
        card(ui, &mut |ui| {
            ui.label(RichText::new("DERNIER MESSAGE REÇU").size(12.0).strong().color(INK_FAINT));
            ui.add_space(4.0);
            match &self.midi_last {
                Some((msg, t)) => {
                    ui.label(RichText::new(describe(msg)).size(16.0).strong().color(INK));
                    let what = match control::decode(msg) {
                        control::Incoming::Press(tr) => match control::find(&self.rack.session.midi_bindings, tr) {
                            Some(target) => format!("{} · a déclenché « {} »", ago(*t), self.target_label(target)),
                            None => format!("{} · rien d'assigné", ago(*t)),
                        },
                        _ => ago(*t),
                    };
                    ui.label(RichText::new(what).size(13.0).color(INK_DIM));
                }
                None => {
                    ui.label(RichText::new("Rien pour l'instant : touche une pédale pour vérifier que tout arrive.").size(13.0).color(INK_DIM));
                }
            }
        });
        card(ui, &mut |ui| {
            if ui
                .checkbox(&mut self.rack.session.midi_program_change, RichText::new("Program change N › scène N").strong())
                .hint("Un Program Change 0 rappelle la scène 1, 1 la scène 2…")
                .changed()
            {
                self.rack.mark_dirty();
            }
            ui.label(RichText::new("Sur tous les canaux : pratique avec un pédalier qui envoie des numéros de programme.").size(13.0).color(INK_DIM));
        });
        card(ui, &mut |ui| {
            ui.label(RichText::new("AU CLAVIER DE L'ORDI").size(12.0).strong().color(INK_FAINT));
            ui.add_space(4.0);
            for (k, v) in [
                ("Espace · Page suiv. · Droite", "GO"),
                ("Page préc. · Gauche", "Précédente"),
                ("1 à 9", "Scène 1 à 9"),
                ("F1 à F5", "Pages"),
                ("F11", "Plein écran"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).size(14.0).strong().color(INK));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v).size(14.0).color(INK_DIM)));
                });
            }
        });
    }

    /// La liste des assignations, groupées.
    fn assign_list(&mut self, ui: &mut egui::Ui, r: Rect, narrow: bool) {
        let p = ui.painter().clone();
        p.text(r.left_top() + vec2(0.0, 14.0), Align2::LEFT_CENTER, "Assignations MIDI", FontId::new(24.0, strong()), INK);
        p.text(r.left_top() + vec2(232.0, 16.0), Align2::LEFT_CENTER, "Qui déclenche quoi · une ligne = une commande", FontId::new(13.0, egui::FontFamily::Proportional), INK_DIM);
        let mut list: Vec<control::Binding> = self.rack.session.midi_bindings.clone();
        list.sort_by_key(|b| (group_rank(kind_of(b.target)), match b.target {
            Target::Scene(k) => k,
            _ => 0,
        }));
        let add_h = 46.0;
        let body = Rect::from_min_max(r.left_top() + vec2(0.0, 40.0), pos2(r.right(), r.bottom() - add_h - 10.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        let sel = self.midi_draft.as_ref().and_then(|d| d.orig);
        let mut open: Option<control::Binding> = None;
        egui::ScrollArea::vertical().id_salt("assign_list").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let titles = ["Jeu", "Scènes", "Racks", "Plugins"];
            let mut last = usize::MAX;
            for b in &list {
                let kind = kind_of(b.target);
                let g = group_rank(kind);
                if g != last {
                    last = g;
                    ui.add_space(if g == group_rank(kind_of(list[0].target)) { 0.0 } else { 6.0 });
                    let n = list.iter().filter(|x| group_rank(kind_of(x.target)) == g).count();
                    ui.label(RichText::new(format!("{} · {n}", titles[g].to_uppercase())).size(12.0).strong().color(INK_FAINT));
                }
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
                let pp = ui.painter();
                let lit = sel == Some(*b);
                let gone = self.draft_target_exists(b.target).is_none();
                pp.rect_filled(row, 12.0, if lit { SELECT_PANEL } else if resp.hovered() { PANEL_TOP } else { PANEL_BOTTOM });
                if lit {
                    pp.rect_stroke(row, 12.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                }
                // Déclencheur.
                let tw = if narrow { 130.0 } else { 150.0 };
                let tr = Rect::from_min_size(pos2(row.left() + 12.0, row.center().y - 15.0), vec2(tw, 30.0));
                pp.rect_filled(tr, 8.0, HIGHLIGHT);
                pp.text(tr.center(), Align2::CENTER_CENTER, trig_text(b.trigger), FontId::new(14.0, strong()), INK);
                pp.text(pos2(tr.right() + 16.0, row.center().y), Align2::CENTER_CENTER, "›", FontId::new(18.0, strong()), INK_FAINT);
                // Famille.
                let (label, c) = chip(kind);
                let cf = FontId::new(12.0, strong());
                let cw = pp.layout_no_wrap(label.to_string(), cf.clone(), INK).size().x + 14.0;
                let cr = Rect::from_min_size(pos2(tr.right() + 32.0, row.center().y - 11.0), vec2(cw, 22.0));
                pp.rect_filled(cr, 6.0, c.gamma_multiply(0.16));
                pp.text(cr.center(), Align2::CENTER_CENTER, label, cf, c);
                // Action.
                let how = match kind {
                    Kind::Go | Kind::Previous | Kind::Scene => "à chaque appui",
                    Kind::MuteAll | Kind::RackOn | Kind::RackMute | Kind::Bypass => "bascule à chaque appui",
                };
                let hf = FontId::new(13.0, egui::FontFamily::Proportional);
                let hw = if row.width() > 560.0 { pp.layout_no_wrap(how.to_string(), hf.clone(), INK).size().x + 16.0 } else { 0.0 };
                let af = FontId::new(15.0, strong());
                let action = if gone { format!("{} (retiré)", self.target_label(b.target)) } else { self.target_label(b.target) };
                pp.text(pos2(cr.right() + 12.0, row.center().y), Align2::LEFT_CENTER, fit(pp, &action, &af, row.right() - cr.right() - 24.0 - hw), af, if gone { INK_FAINT } else { INK });
                if hw > 0.0 {
                    pp.text(pos2(row.right() - 14.0, row.center().y), Align2::RIGHT_CENTER, how, hf, INK_FAINT);
                }
                if resp.hint("Clic : modifier cette assignation").clicked() {
                    open = Some(*b);
                }
            }
            if list.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("Aucune assignation pour l'instant.").size(15.0).strong().color(INK));
                ui.label(
                    RichText::new("Branche ton pédalier ou ton contrôleur, puis « + Nouvelle assignation » : appuie sur la pédale, choisis ce qu'elle commande, enregistre.")
                        .size(13.0)
                        .color(INK_DIM),
                );
            }
        });
        if let Some(b) = open {
            self.edit_binding(b);
        }
        let ar = Rect::from_min_max(pos2(r.left(), r.bottom() - add_h), r.max);
        let resp = ui.interact(ar, egui::Id::unique("assign_new"), Sense::click());
        p.rect_filled(ar, 12.0, if resp.hovered() { PANEL_BOTTOM } else { Color32::TRANSPARENT });
        p.add(egui::Shape::dashed_line(&[ar.left_top(), ar.right_top(), ar.right_bottom(), ar.left_bottom(), ar.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { EDGE_STRONG }), 6.0, 5.0));
        p.text(ar.center(), Align2::CENTER_CENTER, "+ Nouvelle assignation", FontId::new(14.0, strong()), if resp.hovered() { INK } else { INK_DIM });
        if resp.hint("Une pédale ou une touche MIDI de plus").clicked() {
            self.midi_draft = Some(Draft::new());
            self.midi_learn_draft = self.midi.is_some();
        }
    }

    /// La cible existe-t-elle encore (plugin, rack, scène) ?
    fn draft_target_exists(&self, t: Target) -> Option<()> {
        match t {
            Target::Scene(k) => (k < self.rack.session.snapshots.len()).then_some(()),
            Target::Bypass(uid) => self.rack.locate(uid).map(|_| ()),
            Target::RackOn(id) | Target::RackMute(id) => self.rack.rack_index(id).map(|_| ()),
            _ => Some(()),
        }
    }

    /// L'éditeur en quatre étapes.
    fn assign_editor(&mut self, ui: &mut egui::Ui, _actions: &mut Vec<Action>) {
        let Some(mut d) = self.midi_draft.clone() else {
            egui::Frame::NONE.fill(PANEL_BOTTOM).corner_radius(16.0).inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Modifier une assignation").size(18.0).strong().color(INK));
                ui.add_space(6.0);
                ui.label(RichText::new("Clique une ligne pour la modifier, ou « + Nouvelle assignation ».").size(13.0).color(INK_DIM));
                ui.add_space(10.0);
                ui.label(RichText::new("Une commande MIDI, c'est une note jouée ou un CC à 64 et plus (pédale enfoncée). Chaque déclencheur ne commande qu'une seule chose.").size(12.5).color(INK_FAINT));
            });
            return;
        };
        let step = |ui: &mut egui::Ui, n: &str, title: &str| {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("{n} · {title}")).size(12.0).strong().color(INK_FAINT));
            ui.add_space(4.0);
        };
        let mut save = false;
        let mut delete = false;
        let mut cancel = false;
        egui::Frame::NONE.fill(PANEL_BOTTOM).corner_radius(16.0).inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("assign_editor").auto_shrink([false, true]).max_height(ui.available_height() - 40.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if d.orig.is_some() { "Modifier l'assignation" } else { "Nouvelle assignation" }).size(18.0).strong().color(INK));
                });

                // 1 · Déclencheur.
                step(ui, "1", "Le déclencheur");
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 130.0, 40.0), Sense::hover());
                    let pp = ui.painter();
                    pp.rect_filled(r, 8.0, PANEL_TOP);
                    let waiting = self.midi_learn_draft;
                    if waiting {
                        pp.rect_stroke(r, 8.0, Stroke::new(1.5, LAMP), egui::StrokeKind::Inside);
                    }
                    let (t, c) = match (waiting, d.trigger) {
                        (true, _) => ("Appuie sur la pédale ou la touche…".to_string(), LAMP),
                        (false, Some(t)) => (t.label(), INK),
                        (false, None) => ("Aucun : clique Apprendre".to_string(), INK_FAINT),
                    };
                    pp.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, t, FontId::new(14.0, strong()), c);
                    let label = if waiting { "Annuler" } else { "Apprendre" };
                    if ui.add_sized(vec2(118.0, 40.0), egui::Button::new(RichText::new(label).strong())).hint("Clique, puis appuie sur la pédale ou la touche MIDI").clicked() {
                        if self.midi.is_none() {
                            self.rack.info("Choisis d'abord ton contrôleur MIDI, colonne de gauche");
                        } else {
                            self.midi_learn_draft = !waiting;
                        }
                    }
                });
                if let Some(t) = d.trigger {
                    if let Some(other) = self.rack.session.midi_bindings.iter().find(|b| b.trigger == t && Some(**b) != d.orig) {
                        ui.label(RichText::new(format!("Ce déclencheur commande déjà « {} » : il sera remplacé.", self.target_label(other.target))).size(12.0).color(LED_AMBER));
                    }
                }

                // 2 · Ce qu'il commande.
                step(ui, "2", "Ce qu'il commande");
                let cols = 2;
                let bw = (ui.available_width() - 8.0) / cols as f32;
                egui::Grid::new("assign_kinds").num_columns(cols).spacing([8.0, 8.0]).show(ui, |ui| {
                    for (i, (k, label, ex)) in KINDS.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(bw, 52.0), Sense::click());
                        let pp = ui.painter();
                        let on = d.kind == *k;
                        pp.rect_filled(r, 10.0, if on { SELECT_PANEL } else if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
                        if on {
                            pp.rect_stroke(r, 10.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                        }
                        let lf = FontId::new(14.0, strong());
                        pp.text(pos2(r.left() + 12.0, r.top() + 17.0), Align2::LEFT_CENTER, fit(pp, label, &lf, r.width() - 20.0), lf, INK);
                        let ef = FontId::new(12.0, egui::FontFamily::Proportional);
                        pp.text(pos2(r.left() + 12.0, r.top() + 35.0), Align2::LEFT_CENTER, fit(pp, ex, &ef, r.width() - 20.0), ef, INK_FAINT);
                        if resp.clicked() {
                            d.kind = *k;
                        }
                        if i % cols == cols - 1 {
                            ui.end_row();
                        }
                    }
                });

                // 3 · La cible.
                step(ui, "3", "La cible");
                let width = ui.available_width();
                match d.kind {
                    Kind::Go | Kind::Previous | Kind::MuteAll => {
                        ui.label(RichText::new("Pas de cible à choisir : ça vaut pour tout le show.").size(13.0).color(INK_DIM));
                    }
                    Kind::Scene => {
                        let names: Vec<String> = self.rack.session.snapshots.iter().enumerate().map(|(i, s)| format!("{} · {}", i + 1, s.name)).collect();
                        if names.is_empty() {
                            ui.label(RichText::new("Aucune scène : capture-en une dans la page Show.").size(13.0).color(LED_AMBER));
                        } else {
                            egui::ComboBox::from_id_salt("assign_scene").width(width - 4.0).selected_text(names.get(d.scene).cloned().unwrap_or_else(|| "Choisir…".into())).show_ui(ui, |ui| {
                                for (i, n) in names.iter().enumerate() {
                                    ui.selectable_value(&mut d.scene, i, n);
                                }
                            });
                        }
                    }
                    Kind::RackOn | Kind::RackMute | Kind::Bypass => {
                        let racks: Vec<String> = self.rack.session.racks.iter().map(|r| r.name.clone()).collect();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Rack").color(INK_DIM));
                            let before = d.rack;
                            egui::ComboBox::from_id_salt("assign_rack").width(width - 70.0).selected_text(racks.get(d.rack).cloned().unwrap_or_else(|| "Choisir…".into())).show_ui(ui, |ui| {
                                for (i, n) in racks.iter().enumerate() {
                                    ui.selectable_value(&mut d.rack, i, n);
                                }
                            });
                            if d.rack != before {
                                d.plugin = None;
                            }
                        });
                        if d.kind == Kind::Bypass {
                            let plugs: Vec<(u64, String)> = self
                                .rack
                                .chains
                                .get(d.rack)
                                .map(|c| c.plugins.iter().enumerate().map(|(i, p)| (p.uid, format!("U{:02} · {}", i + 1, p.entry.name))).collect())
                                .unwrap_or_default();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Plugin").color(INK_DIM));
                                let cur = plugs.iter().find(|(u, _)| Some(*u) == d.plugin).map(|x| x.1.clone());
                                egui::ComboBox::from_id_salt("assign_plugin").width(width - 70.0).selected_text(cur.unwrap_or_else(|| "Choisir…".into())).show_ui(ui, |ui| {
                                    for (u, n) in &plugs {
                                        ui.selectable_value(&mut d.plugin, Some(*u), n);
                                    }
                                });
                            });
                            if plugs.is_empty() {
                                ui.label(RichText::new("Ce rack n'a aucun plugin.").size(12.0).color(LED_AMBER));
                            }
                        }
                    }
                }
                let target = self.draft_target(&d);
                if let Some(t) = target {
                    if let Some(other) = self.rack.session.midi_bindings.iter().find(|b| b.target == t && Some(**b) != d.orig) {
                        ui.label(RichText::new(format!("Déjà commandé par {} : ce sera remplacé.", trig_text(other.trigger))).size(12.0).color(LED_AMBER));
                    }
                }

                // 4 · Réaction.
                step(ui, "4", "Comment il réagit");
                let how = match d.kind {
                    Kind::Go => "Chaque appui passe à la scène suivante (jamais de retour au début tout seul).",
                    Kind::Previous => "Chaque appui revient à la scène d'avant.",
                    Kind::Scene => "Chaque appui rappelle cette scène.",
                    Kind::MuteAll => "Chaque appui coupe toute la sortie, ou la rétablit.",
                    Kind::RackOn => "Chaque appui allume le rack, ou l'éteint (le son passe alors sans traitement).",
                    Kind::RackMute => "Chaque appui coupe le rack, ou le rétablit.",
                    Kind::Bypass => "Chaque appui contourne le plugin, ou le rallume.",
                };
                ui.label(RichText::new(how).size(13.0).color(INK));
                ui.label(RichText::new("Une note jouée, ou un CC qui passe à 64 et plus, compte comme un appui.").size(12.0).color(INK_FAINT));
            });

            // Boutons.
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = d.trigger.is_some() && self.draft_target(&d).is_some();
                let fill = if ok { ACCENT } else { WELL };
                if ui.add_enabled(ok, egui::Button::new(RichText::new("Enregistrer").strong().color(if ok { Color32::WHITE } else { INK_FAINT })).fill(fill).min_size(vec2(120.0, 34.0))).clicked() {
                    save = true;
                }
                if ui.add(egui::Button::new("Annuler").min_size(vec2(90.0, 34.0))).clicked() {
                    cancel = true;
                }
                if d.orig.is_some() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Supprimer").color(RED_INK)).min_size(vec2(100.0, 34.0))).clicked() {
                            delete = true;
                        }
                    });
                }
            });
        });

        if save {
            if let (Some(trig), Some(t)) = (d.trigger, self.draft_target(&d)) {
                if let Some(o) = d.orig {
                    self.rack.session.midi_bindings.retain(|b| *b != o);
                }
                control::learn(&mut self.rack.session.midi_bindings, trig, t);
                self.rack.mark_dirty();
                self.rack.info(format!("MIDI : {} › {}", trig_text(trig), self.target_label(t)));
                d.orig = Some(control::Binding { trigger: trig, target: t });
            }
        }
        if delete {
            if let Some(o) = d.orig {
                self.rack.session.midi_bindings.retain(|b| *b != o);
                self.rack.mark_dirty();
            }
            self.midi_draft = None;
            self.midi_learn_draft = false;
            return;
        }
        if cancel {
            self.midi_draft = None;
            self.midi_learn_draft = false;
            return;
        }
        self.midi_draft = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::{describe, kind_of, trig_text, Kind};
    use crate::control::{Target, Trigger};

    #[test]
    fn messages_read_like_a_console() {
        assert_eq!(describe(&[0xB0, 74, 92]), "CC 74 = 92 · can. 1");
        assert_eq!(describe(&[0x99, 36, 100]), "Note 36 jouée · can. 10");
        assert_eq!(describe(&[0x99, 36, 0]), "Note 36 relâchée · can. 10");
        assert_eq!(describe(&[0xC0, 3, 0]), "Program change 3 · can. 1");
        assert_eq!(trig_text(Trigger::Cc { ch: 0, cc: 21 }), "CC 21 · can. 1");
    }

    #[test]
    fn every_target_has_a_kind() {
        assert_eq!(kind_of(Target::Next), Kind::Go);
        assert_eq!(kind_of(Target::Scene(2)), Kind::Scene);
        assert_eq!(kind_of(Target::Bypass(7)), Kind::Bypass);
        assert_eq!(kind_of(Target::RackMute(1)), Kind::RackMute);
    }
}
