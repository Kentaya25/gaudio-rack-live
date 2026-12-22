//! Plusieurs racks : outils communs (durées, couleurs, canaux) et menu d'un rack.


use eframe::egui::{self, vec2, FontId, RichText};

use super::{Action, App};
use crate::control::Target;
use crate::rack::{pair_label, RACK_COLORS};
use crate::ui::theme::*;
use crate::ui::widgets;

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
        let need_out = self.rack.session.racks.iter().flat_map(|r| r.outs.iter().filter(|o| o.micro_place().is_none()).map(|o| o.l.max(o.r) + 1)).max().unwrap_or(2);
        match &self.rack.engine.running {
            Some(n) => {
                let i = if n.in_device.is_some() { n.in_channels as usize } else { need_in.max(2) };
                (i.max(1), (n.out_channels as usize).max(1))
            }
            None => (need_in.max(8), need_out.max(8)),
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
            self.renaming_rack = Some((k, cfg.name.clone()));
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
        if ui.button(if cfg.on { "Éteindre (contourner la chaîne)" } else { "Allumer" }).clicked() {
            actions.push(Action::RackOn(k, !cfg.on));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : allumer / éteindre").clicked() {
            actions.push(Action::Learn(Target::RackOn(id)));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : couper").clicked() {
            actions.push(Action::Learn(Target::RackMute(id)));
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
        let n = self.rack.chains[k].plugins.len();
        egui::Window::new("Retirer le rack")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(if n == 0 {
                    format!("Retirer « {name} » ?")
                } else if n == 1 {
                    format!("Retirer « {name} » et son plugin ? Ses réglages seront perdus.")
                } else {
                    format!("Retirer « {name} » et ses {n} plugins ? Leurs réglages seront perdus.")
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::hw_button(ui, "Retirer", Some(LED_RED)).clicked() {
                        actions.push(Action::RemoveRack(k));
                    }
                    if widgets::hw_button(ui, "Annuler", None).clicked() {
                        self.confirm_remove_rack = None;
                    }
                });
            });
    }

    // -----------------------------------------------------------------------
    // En-tête du rack affiché
    // -----------------------------------------------------------------------
}
