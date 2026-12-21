//! Éléments communs aux pages : ligne de messages, barre de scènes, bannière de
//! diagnostic de l'entrée et balistique des vu-mètres.

use std::time::Duration;

use eframe::egui::{self, vec2, FontId, Frame, Margin, RichText, Sense, Stroke};

use super::{Action, App};
use crate::control::Target;
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint, MeterState};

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

    // -----------------------------------------------------------------------
    // Barre de scènes (snapshots)
    // -----------------------------------------------------------------------
    pub(super) fn scene_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::bottom("scenes")
            .exact_size(86.0)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin { left: 14, right: 14, top: 8, bottom: 8 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let r = ui.max_rect().expand2(vec2(14.0, 10.0));
                ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, PANEL_EDGE));
                ui.painter().line_segment([r.left_top() + vec2(0.0, 1.0), r.right_top() + vec2(0.0, 1.0)], Stroke::new(1.0, HIGHLIGHT.gamma_multiply(0.5)));
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Scènes").font(FontId::new(16.0, strong())).color(INK))
                            .hint("Touches 1 à 9 : rappeler une scène · Espace ou Page suivante : GO · Page précédente : revenir");
                    });
                    ui.add_space(10.0);
                    let active = self.rack.session.active_snapshot;
                    let n = self.rack.session.snapshots.len();
                    let right_w = widgets::hw_button_width(ui, "Précédente") + widgets::hw_button_width(ui, "GO  Suivante") + 24.0;
                    egui::ScrollArea::horizontal()
                        .auto_shrink([false, true])
                        .max_width(ui.available_width() - right_w)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for i in 0..n {
                                let name = self.rack.session.snapshots[i].name.clone();
                                if let Some((ri, text)) = &mut self.renaming {
                                    if *ri == i {
                                        let resp = ui.add(egui::TextEdit::singleline(text).desired_width(150.0).font(FontId::new(15.0, strong())));
                                        if resp.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                                            let t = text.trim().to_string();
                                            if !t.is_empty() {
                                                self.rack.session.snapshots[i].name = t;
                                                self.rack.mark_dirty();
                                            }
                                            self.renaming = None;
                                        } else {
                                            resp.request_focus();
                                        }
                                        continue;
                                    }
                                }
                                let note = self.rack.session.snapshots[i].note.clone();
                                let hint = "Clic : rappeler · double-clic : renommer · clic droit : modifier, MIDI, déplacer, supprimer";
                                let resp = widgets::scene_button(ui, i + 1, &name, active == Some(i), 150.0)
                                    .hint(if note.trim().is_empty() { hint.to_string() } else { format!("{} · {hint}", note.trim().replace('\n', " · ")) });
                                if resp.clicked() {
                                    actions.push(Action::SnapRecall(i));
                                }
                                if resp.double_clicked() {
                                    self.renaming = Some((i, name.clone()));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("Rappeler").clicked() {
                                        actions.push(Action::SnapRecall(i));
                                        ui.close();
                                    }
                                    if ui.button("Remplacer par les réglages actuels").clicked() {
                                        actions.push(Action::SnapUpdate(i));
                                        ui.close();
                                    }
                                    if ui.button("Renommer").clicked() {
                                        self.renaming = Some((i, name.clone()));
                                        ui.close();
                                    }
                                    if ui.button("Modifier : ce qu'elle change, note…").clicked() {
                                        actions.push(Action::EditScene(i));
                                        ui.close();
                                    }
                                    if ui.button("Apprendre une commande MIDI").clicked() {
                                        actions.push(Action::Learn(Target::Scene(i)));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.add_enabled(i > 0, egui::Button::new("Déplacer à gauche")).clicked() {
                                        actions.push(Action::SnapMove(i, i - 1));
                                        ui.close();
                                    }
                                    if ui.add_enabled(i + 1 < n, egui::Button::new("Déplacer à droite")).clicked() {
                                        actions.push(Action::SnapMove(i, i + 1));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(RichText::new("Supprimer").color(LED_RED)).clicked() {
                                        actions.push(Action::SnapDelete(i));
                                        ui.close();
                                    }
                                });
                            }
                            if n == 0 {
                                // Pas de phrase d'aide permanente : la zone vide explique au survol.
                                let (_, r) = ui.allocate_exact_size(vec2(360.0, 54.0), Sense::hover());
                                r.hint("Règle ton rack, puis « Capturer une scène » pour la rappeler d'un geste");
                            }
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if widgets::hw_button(ui, "Capturer une scène", None)
                                    .hint("Enregistre les réglages et le bypass de tous les modules")
                                    .clicked()
                                {
                                    actions.push(Action::SnapNew);
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                let next = crate::control::next_scene(active, n);
                                let go = widgets::hw_button(ui, "GO  Suivante", next.map(|_| LED_GREEN)).hint(match next {
                                    Some(k) => format!("Rappelle la scène {} « {} » (Espace)", k + 1, self.rack.session.snapshots[k].name),
                                    None => "Pas de scène suivante".to_string(),
                                });
                                if go.clicked() {
                                    actions.push(Action::Run(Target::Next));
                                }
                                if widgets::hw_button(ui, "Précédente", None).hint("Page précédente ou flèche gauche").clicked() {
                                    actions.push(Action::Run(Target::Previous));
                                }
                            });
                        });
                    });
                });
            });
    }

    /// Bannière de diagnostic de l'entrée (pas de signal, mauvais canal…), en haut de la page.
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
    }
}

#[allow(dead_code)]
fn _assert_meter_state(_: &MeterState) {}
