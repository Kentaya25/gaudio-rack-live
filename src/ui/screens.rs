//! Éléments communs aux pages : ligne de messages, bannière de
//! diagnostic de l'entrée et balistique des vu-mètres.

use std::time::Duration;

use eframe::egui::{self, vec2, FontId, Frame, Margin, RichText, Sense, Stroke};

use super::App;
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::{self, MeterState};

impl App {
    // -----------------------------------------------------------------------
    // Ligne de messages
    // -----------------------------------------------------------------------
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .exact_size(24.0)
            .frame(Frame::NONE.fill(CHASSIS_DEEP).inner_margin(Margin::symmetric(14, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // Au survol : ce que fait l'élément. Sinon : le dernier message.
                    if let Some(h) = &self.hint {
                        ui.label(RichText::new(h).size(13.0).color(ACCENT_INK));
                        return;
                    }
                    let (txt, fresh) = match self.rack.log.last() {
                        Some((t, m)) => (m.clone(), t.elapsed() < Duration::from_secs(8)),
                        None => ("Prêt".into(), false),
                    };
                    ui.label(RichText::new(txt).size(13.0).color(if fresh { INK } else { INK_FAINT }));
                });
            });
    }

    pub(super) fn diag_banner(&mut self, ui: &mut egui::Ui) {
        if let Some(problem) = self.diag.problem(&self.rack) {
            Frame::NONE
                .fill(LED_AMBER.gamma_multiply(0.10))
                .stroke(Stroke::new(1.0, LED_AMBER.gamma_multiply(0.7)))
                .corner_radius(4.0)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let two_rows = ui.available_width() < 520.0;
                    if two_rows {
                        ui.horizontal(|ui| {
                            let (lr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            widgets::led(ui.painter(), lr.center(), 4.0, LED_AMBER, true);
                            ui.label(RichText::new(problem.title()).font(FontId::new(15.0, strong())).color(INK));
                        });
                    }
                    ui.horizontal(|ui| {
                        if !two_rows {
                            let (lr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            widgets::led(ui.painter(), lr.center(), 4.0, LED_AMBER, true);
                            ui.label(RichText::new(problem.title()).font(FontId::new(15.0, strong())).color(INK));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::hw_button(ui, "Réglages audio", None).clicked() {
                                self.draft = self.rack.session.audio.clone();
                                self.show_settings = true;
                            }
                            let label = if self.banner_details { "Masquer" } else { "Pourquoi ?" };
                            if widgets::hw_button(ui, label, None).clicked() {
                                self.banner_details = !self.banner_details;
                            }
                        });
                    });
                    if self.banner_details {
                        ui.label(RichText::new(problem.message(&self.rack)).color(INK_DIM));
                    }
                });
            ui.add_space(10.0);
        }
    }

    /// Met à jour la balistique des quatre vu-mètres principaux.
    pub(super) fn feed_meters(&mut self) {
        let m = &self.rack.engine.meters;
        let now = [
            engine::take_peak(&m.in_l),
            engine::take_peak(&m.in_r),
            engine::take_peak(&m.out_l),
            engine::take_peak(&m.out_r),
        ];
        for (st, v) in self.meter_states.iter_mut().zip(now) {
            st.feed(v);
        }
        // Chaque rack : entrée G/D, sortie G/D.
        let ids: Vec<u64> = self.rack.chains.iter().map(|c| c.id).collect();
        self.rack_meters.retain(|id, _| ids.contains(id));
        for ch in &self.rack.chains {
            let c = &ch.controls;
            let now = [engine::take_peak(&c.in_l), engine::take_peak(&c.in_r), engine::take_peak(&c.out_l), engine::take_peak(&c.out_r)];
            let st = self.rack_meters.entry(ch.id).or_default();
            for (s, v) in st.iter_mut().zip(now) {
                s.feed(v);
            }
        }
        // Chaque plugin, et chaque canal d'entrée de la carte (crêtes lues par le diagnostic).
        self.plug_meters.retain(|uid, _| self.diag.plug_now.contains_key(uid));
        for (uid, v) in &self.diag.plug_now {
            self.plug_meters.entry(*uid).or_default().feed(*v);
        }
        self.card_in.resize_with(self.diag.ch_now.len(), MeterState::default);
        for (s, v) in self.card_in.iter_mut().zip(&self.diag.ch_now) {
            s.feed(*v);
        }
    }
}

#[allow(dead_code)]
fn _assert_meter_state(_: &MeterState) {}
