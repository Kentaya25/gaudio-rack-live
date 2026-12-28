//! Plusieurs racks : outils communs (durées, couleurs, canaux) et menu d'un rack.


use eframe::egui::{self, vec2, Color32, FontId, Frame, Margin, RichText, Sense, Stroke};

use super::{Action, App};
use crate::control::Target;
use crate::rack::{pair_label, Place, RACK_COLORS};
use crate::ui::theme::*;
use super::baie::regular;
use super::console::LIT_INK;
use super::ua::{self, Label};

pub(super) fn ms(samples: u32, sr: f32) -> String {
    format!("{:.1} ms", samples as f32 * 1000.0 / sr).replace('.', ",")
}

/// Raccourcit un texte pour qu'il tienne dans `max_w`.
pub(super) fn fit(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let mut shown = text.to_string();
    while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), INK).size().x > max_w {
        if shown.ends_with('…') {
            shown.pop();
        }
        shown.pop();
        shown = shown.trim_end().to_string();
        shown.push('…');
    }
    shown
}

impl App {
    pub(super) fn sample_rate(&self) -> f32 {
        self.rack.engine.running.as_ref().map(|n| n.sample_rate as f32).unwrap_or(48_000.0)
    }

    /// Nombre de canaux d'entrée et de sortie proposés dans les listes.
    pub(super) fn channel_counts(&self) -> (usize, usize) {
        let need_in = self.rack.session.racks.iter().filter(|r| r.has_input()).map(|r| r.in_l.max(r.in_r) + 1).max().unwrap_or(1);
        let need_out = self.rack.session.racks.iter().flat_map(|r| r.outs.iter().filter(|o| o.micro_place().is_none()).map(|o| o.l.max(o.r) + 1)).max().unwrap_or(2).next_multiple_of(2);
        match &self.rack.engine.running {
            Some(n) => {
                let i = if n.in_device.is_some() { n.in_channels as usize } else { need_in.max(2) };
                (i.max(1), (n.out_channels as usize).max(1))
            }
            None => (need_in.max(8).max(self.card_channels.0), need_out.max(8).max(self.card_channels.1)),
        }
    }

    /// Texte des branchements d'un rack : « Entrée 1 → 3-4 ».
    pub(super) fn route_text(&self, k: usize) -> String {
        let cfg = &self.rack.session.racks[k];
        let outs: Vec<String> = cfg.outs.iter().map(|o| self.rack.out_label(o)).collect();
        format!(
            "{} · {}",
            if cfg.has_input() { format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r)) } else { "Sans entrée".to_string() },
            if outs.is_empty() { "aucune sortie".to_string() } else { format!("sortie {}", outs.join(", ")) }
        )
    }

    // -----------------------------------------------------------------------
    // Onglets
    // -----------------------------------------------------------------------
    /// Menu d'un rack (clic droit sur son onglet ou sa carte).
    pub(super) fn rack_menu(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let n = self.rack.chains.len();
        let id = self.rack.chains[k].id;
        if ui.button("Renommer").clicked() {
            // Le nom se tape dans l'en-tête de la page Rack.
            self.renaming_rack = Some((k, cfg.name.clone()));
            actions.push(Action::SelectRack(k));
            ui.close();
        }
        ui.menu_button("Couleur", |ui| {
            for c in 0..RACK_COLORS {
                let label = RichText::new(format!("■  {}", RACK_COLOR_NAMES[c])).color(rack_color(c));
                if ui.selectable_label(cfg.color == c, label).clicked() {
                    self.rack.set_rack_color(k, c);
                    ui.close();
                }
            }
        });
        if ui.button("Dupliquer (mêmes plugins et réglages)").clicked() {
            actions.push(Action::DuplicateRack(k));
            ui.close();
        }
        ui.separator();
        if ui.button(if cfg.on { "Bypass (le son passe, sans les plugins)" } else { "Rallumer" }).clicked() {
            actions.push(Action::RackOn(k, !cfg.on));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : bypass").clicked() {
            actions.push(Action::Learn(Target::RackOn(id)));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : couper").clicked() {
            actions.push(Action::Learn(Target::RackMute(id)));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : solo").clicked() {
            actions.push(Action::Learn(Target::RackSolo(id)));
            ui.close();
        }
        ui.separator();
        if ui.add_enabled(k > 0, egui::Button::new("Déplacer à gauche")).clicked() {
            actions.push(Action::MoveRack(k, k - 1));
            ui.close();
        }
        if ui.add_enabled(k + 1 < n, egui::Button::new("Déplacer à droite")).clicked() {
            actions.push(Action::MoveRack(k, k + 1));
            ui.close();
        }
        ui.separator();
        if ui.add_enabled(n > 1, egui::Button::new(RichText::new("Retirer le rack").color(LED_RED))).clicked() {
            self.confirm_remove_rack = Some(k);
            ui.close();
        }
    }

    pub(super) fn confirm_rack_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(k) = self.confirm_remove_rack else { return };
        if k >= self.rack.chains.len() {
            self.confirm_remove_rack = None;
            return;
        }
        let name = self.rack.session.racks[k].name.clone();
        let n = self.rack.chains[k].places().len();
        let texte = match n {
            0 => "Le rack est vide : rien d'autre ne change.".to_string(),
            1 => "Son plugin part avec lui : ses réglages seront perdus.".to_string(),
            _ => format!("Ses {n} plugins partent avec lui : leurs réglages seront perdus."),
        };
        match ua_confirm(ctx, "rack", &format!("Retirer « {name} » ?"), &texte, "RETIRER LE RACK") {
            Some(true) => actions.push(Action::RemoveRack(k)),
            Some(false) => self.confirm_remove_rack = None,
            None => {}
        }
    }

    /// Confirmation du retrait d'un plugin (clic droit › Retirer, ou bouton de la page Rack).
    pub(super) fn confirm_plugin_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some((rack_id, uid)) = self.confirm_remove else { return };
        let found = self.rack.rack_index(rack_id).and_then(|k| {
            let ch = &self.rack.chains[k];
            ch.places().into_iter().find(|p| ch.uid_at(*p) == uid).map(|p| (k, p))
        });
        let Some((k, place)) = found else {
            self.confirm_remove = None;
            return;
        };
        let ch = &self.rack.chains[k];
        let (name, texte, action) = match place {
            Place::Plugin(i) => (ch.plugins[i].entry.name.clone(), "Ses réglages seront perdus.", Action::Remove(k, i)),
            Place::Missing(j) => (ch.missing(j).entry.name.clone(), "Sa place et ses réglages, gardés jusqu'ici, seront perdus.", Action::RemoveMissing(k, uid)),
        };
        let rack = self.rack.session.racks[k].name.clone();
        match ua_confirm(ctx, "plugin", &format!("Retirer {name} de « {rack} » ?"), texte, "RETIRER") {
            Some(true) => {
                actions.push(action);
                if self.unit_sel == Some(uid) {
                    self.unit_sel = None;
                }
            }
            Some(false) => self.confirm_remove = None,
            None => {}
        }
    }

    /// Confirmation avant de supprimer une scène (menu du clic droit de la page Scènes).
    pub(super) fn confirm_scene_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(i) = self.confirm_scene_delete else { return };
        let Some(s) = self.rack.session.snapshots.get(i) else {
            self.confirm_scene_delete = None;
            return;
        };
        let titre = format!("Supprimer la scène {} « {} » ?", i + 1, s.name);
        match ua_confirm(ctx, "scene", &titre, "Ses réglages enregistrés seront perdus ; les racks ne changent pas.", "SUPPRIMER") {
            Some(true) => {
                actions.push(Action::SnapDelete(i));
                self.confirm_scene_delete = None;
            }
            Some(false) => self.confirm_scene_delete = None,
            None => {}
        }
    }
}

/// Fenêtre de confirmation façon console : titre, phrase, bouton rouge et Annuler.
/// `Some(true)` : confirmé ; `Some(false)` : annulé (Annuler, Échap ou clic à côté) ; `None` : encore ouverte.
pub(super) fn ua_confirm(ctx: &egui::Context, id: &str, titre: &str, texte: &str, oui: &str) -> Option<bool> {
    let cadre = Frame::NONE.fill(ua::hex(0x232528)).stroke(Stroke::new(1.0, ua::hex(0x3A3D42))).corner_radius(8).inner_margin(Margin::same(22));
    let mut res = None;
    let rep = egui::Modal::new(egui::Id::unique(("ua_confirm", id))).frame(cadre).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new(titre).font(FontId::new(20.0, strong())).color(ua::INK_D));
        ui.label(RichText::new(texte).font(regular(14.0)).color(ua::hex(0xC9CBCF)));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let w = ui.painter().layout_no_wrap(oui.to_string(), ua::caps(12.0), Color32::WHITE).size().x + 44.0;
            let (a, _) = ui.allocate_exact_size(vec2(w.max(130.0), 34.0), Sense::hover());
            if ua::button(ui, a, egui::Id::unique(("ua_confirm_oui", id)), Label::Text(oui), Some(ua::RED), Color32::WHITE, true, 12.0).clicked() {
                res = Some(true);
            }
            let (b, _) = ui.allocate_exact_size(vec2(130.0, 34.0), Sense::hover());
            if ua::button(ui, b, egui::Id::unique(("ua_confirm_non", id)), Label::Text("ANNULER"), None, LIT_INK, true, 12.0).clicked() {
                res = Some(false);
            }
        });
    });
    if res.is_none() && rep.should_close() {
        res = Some(false);
    }
    res
}
