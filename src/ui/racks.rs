//! Plusieurs racks : onglets des racks, en-tête du rack affiché, vue d'ensemble en
//! colonnes et page Routage (entrées, sorties, alignement des sorties).

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, UiBuilder};

use super::{Action, App, View};
use crate::control::Target;
use crate::engine;
use crate::rack::{pair_label, RACK_COLORS};
use crate::session::OutPair;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint};

fn ms(samples: u32, sr: f32) -> String {
    format!("{:.1} ms", samples as f32 * 1000.0 / sr).replace('.', ",")
}

/// Raccourcit un texte pour qu'il tienne dans `max_w`.
fn fit(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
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

/// Petit interrupteur carré (ON, M, S) : allumé dans sa couleur.
fn toggle(ui: &mut egui::Ui, label: &str, on: bool, color: Color32, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    let p = ui.painter();
    let fill = if on { color } else if resp.hovered() { HIGHLIGHT } else { PANEL_TOP };
    p.rect_filled(r, 2.0, fill);
    if !on {
        p.rect_stroke(r, 2.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
    }
    p.text(r.center(), Align2::CENTER_CENTER, label, FontId::new(12.5, strong()), if on { CHASSIS_DEEP } else { INK_DIM });
    resp
}

impl App {
    fn sample_rate(&self) -> f32 {
        self.rack.engine.running.as_ref().map(|n| n.sample_rate as f32).unwrap_or(48_000.0)
    }

    /// Nombre de canaux d'entrée et de sortie proposés dans les listes.
    fn channel_counts(&self) -> (usize, usize) {
        let need_in = self.rack.session.racks.iter().map(|r| r.in_l.max(r.in_r) + 1).max().unwrap_or(1);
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
    fn route_text(&self, k: usize) -> String {
        let cfg = &self.rack.session.racks[k];
        let outs: Vec<String> = cfg.outs.iter().map(|o| self.rack.out_label(o)).collect();
        format!(
            "Entrée {} · {}",
            pair_label(cfg.in_l, cfg.in_r),
            if outs.is_empty() { "aucune sortie".to_string() } else { format!("sortie {}", outs.join(", ")) }
        )
    }

    // -----------------------------------------------------------------------
    // Onglets
    // -----------------------------------------------------------------------
    pub(super) fn rack_tabs(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::top("rack_tabs")
            .exact_size(44.0)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin::symmetric(14, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect().expand2(vec2(14.0, 0.0));
                ui.painter().line_segment([full.left_bottom(), full.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                ui.horizontal_centered(|ui| {
                    for (view, label, hint) in [
                        (View::Overview, "Vue d'ensemble", "Tous les racks côte à côte"),
                        (View::Routing, "Routage", "Entrées et sorties de chaque rack, alignement des sorties"),
                    ] {
                        let lit = self.view == view;
                        if widgets::hw_button(ui, label, lit.then_some(LAMP)).hint(hint).clicked() {
                            self.view = view;
                        }
                    }
                    ui.add_space(10.0);
                    let r = ui.available_rect_before_wrap();
                    ui.painter().line_segment([pos2(r.left(), r.top() + 10.0), pos2(r.left(), r.bottom() - 10.0)], Stroke::new(1.0, PANEL_EDGE));
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Toujours visible, même avec beaucoup de racks.
                        if widgets::hw_button(ui, "+ Rack", None).hint("Ajouter un rack vide (première entrée libre)").clicked() {
                            actions.push(Action::AddRack);
                        }
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt("rack_tabs_scroll")
                                .auto_shrink([false, true])
                                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                                .show(ui, |ui| {
                                    ui.horizontal_centered(|ui| {
                                        for k in 0..self.rack.chains.len() {
                                            self.rack_tab(ui, k, actions);
                                        }
                                    });
                                });
                        });
                    });
                });
            });
        self.confirm_rack_removal(ui.ctx(), actions);
    }

    fn rack_tab(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let n_plugins = self.rack.chains[k].plugins.len();
        let color = rack_color(cfg.color);
        if let Some((rk, text)) = &mut self.renaming_rack {
            if *rk == k {
                let resp = ui.add(egui::TextEdit::singleline(text).desired_width(130.0).font(FontId::new(14.5, strong())));
                if resp.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                    let t = text.clone();
                    self.rack.rename_rack(k, &t);
                    self.renaming_rack = None;
                } else {
                    resp.request_focus();
                }
                return;
            }
        }
        let font = FontId::new(14.5, strong());
        // Un nom très long ne mange pas toute la barre : raccourci, le nom entier s'affiche au survol.
        let shown_name = fit(ui.painter(), &cfg.name, &font, 190.0);
        let text_w = ui.painter().layout_no_wrap(shown_name.clone(), font.clone(), INK).size().x;
        let marks = usize::from(cfg.mute) + usize::from(cfg.solo);
        let w = text_w + 30.0 + marks as f32 * 16.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
        let selected = self.view == View::Rack && k == self.rack.cur();
        let p = ui.painter();
        p.rect_filled(r, 2.0, if selected { PANEL_TOP } else if resp.hovered() { PANEL_BOTTOM } else { CHASSIS });
        if selected {
            p.rect_stroke(r, 2.0, Stroke::new(1.0, color.gamma_multiply(0.8)), egui::StrokeKind::Inside);
        }
        let lit = cfg.on && !cfg.mute;
        p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 0.0), vec2(5.0, r.height())), 1.0, if lit { color } else { TICK });
        p.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, &shown_name, font, if cfg.on { INK } else { INK_FAINT });
        if selected && self.scroll_to_tab {
            resp.scroll_to_me(None);
            self.scroll_to_tab = false;
        }
        let mut x = r.left() + 18.0 + text_w;
        for (on, label, c) in [(cfg.mute, "M", LED_RED), (cfg.solo, "S", LAMP)] {
            if on {
                p.text(pos2(x + 6.0, r.center().y), Align2::CENTER_CENTER, label, FontId::new(12.0, strong()), c);
                x += 16.0;
            }
        }
        let state = if !cfg.on { " · éteint" } else if cfg.mute { " · coupé" } else { "" };
        let resp = resp.hint(format!(
            "{}{state} · {} · {n_plugins} plugin{} · clic : ouvrir · double-clic : renommer · clic droit : couleur, copie, retrait",
            cfg.name,
            self.route_text(k),
            if n_plugins > 1 { "s" } else { "" }
        ));
        if resp.clicked() {
            actions.push(Action::SelectRack(k));
        }
        if resp.double_clicked() {
            self.renaming_rack = Some((k, cfg.name.clone()));
        }
        let n = self.rack.chains.len();
        let id = self.rack.chains[k].id;
        resp.context_menu(|ui| {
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
        });
    }

    fn confirm_rack_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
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
    pub(super) fn rack_header(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let color = rack_color(cfg.color);
        let sr = self.sample_rate();
        let ch = &self.rack.chains[k];
        let latency = ch.latency;
        let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
        let cpu = engine::rack_cpu(&ch.controls);
        let several = self.rack.chains.len() > 1;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r, 3.0, PANEL_BOTTOM);
        p.rect_filled(Rect::from_min_size(r.min, vec2(6.0, r.height())), 1.0, if cfg.on { color } else { TICK });
        ui.scope_builder(UiBuilder::new().max_rect(r.shrink2(vec2(18.0, 0.0)).translate(vec2(4.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            // Commandes d'abord : elles gardent toujours leur place, les textes prennent le reste.
            if toggle(ui, "SOLO", cfg.solo, LAMP, 48.0).hint("Solo : seuls les racks en solo sonnent").clicked() {
                actions.push(Action::RackSolo(k, !cfg.solo));
            }
            if toggle(ui, "COUPER", cfg.mute, LED_RED, 62.0).hint("Coupe la sortie de ce rack").clicked() {
                actions.push(Action::RackMute(k, !cfg.mute));
            }
            if toggle(ui, "ON", cfg.on, LED_GREEN, 40.0)
                .hint("Allumé : la chaîne traite le son · éteint : le signal passe sans traitement")
                .clicked()
            {
                actions.push(Action::RackOn(k, !cfg.on));
            }
            ui.add_space(14.0);
            let mut detail = if cfg.on { self.route_text(k) } else { format!("Éteint · {}", self.route_text(k)) };
            if latency > 0 {
                detail += &format!(" · latence {}", ms(latency, sr));
            }
            if added > 0 {
                detail += &format!(" · +{} pour aligner", ms(added, sr));
            }
            if self.rack.engine.is_running() && several {
                detail += &format!(" · CPU {} %", (cpu * 100.0).round() as i32);
            }
            // Deux lignes : le nom, puis les branchements ; chacune raccourcie à la place qui reste.
            let lr = ui.available_rect_before_wrap();
            let name_r = Rect::from_min_size(pos2(lr.left(), r.top() + 6.0), vec2(lr.width(), 24.0));
            let detail_r = Rect::from_min_size(pos2(lr.left(), r.top() + 30.0), vec2(lr.width(), 17.0));
            let name_font = FontId::new(18.0, strong());
            let small = FontId::new(13.0, egui::FontFamily::Proportional);
            let name_resp = ui.interact(name_r, ui.scope_id().with(("rack_name", cfg.id)), Sense::click());
            let route = ui.interact(detail_r, ui.scope_id().with(("rack_route", cfg.id)), Sense::click());
            let p = ui.painter();
            p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(p, &cfg.name, &name_font, lr.width()), name_font, if cfg.on { INK } else { INK_DIM });
            let detail_col = if !cfg.on { LED_AMBER } else if route.hovered() { INK } else { INK_DIM };
            p.text(detail_r.left_center(), Align2::LEFT_CENTER, fit(p, &detail, &small, lr.width()), small, detail_col);
            if name_resp.hint(format!("{} · double-clic : renommer", cfg.name)).double_clicked() {
                self.renaming_rack = Some((k, cfg.name.clone()));
            }
            let why = if cfg.on { "" } else { "Rack éteint : le son passe sans traitement · " };
            if route.hint(format!("{why}{detail} · clic : changer l'entrée et les sorties (page Routage)")).clicked() {
                self.view = View::Routing;
            }
        });
    }
    // -----------------------------------------------------------------------
    // Vue d'ensemble
    // -----------------------------------------------------------------------
    pub(super) fn overview(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink(14.0);
        let col_w = 184.0;
        let n = self.rack.chains.len();
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for k in 0..n {
                        let (r, _) = ui.allocate_exact_size(vec2(col_w, inner.height() - 14.0), Sense::hover());
                        ui.scope_builder(UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)), |ui| self.overview_column(ui, k, r, actions));
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(col_w * 0.7, inner.height() - 14.0), Sense::click());
                    let p = ui.painter();
                    let dash = Stroke::new(1.0, if resp.hovered() { INK_DIM } else { TICK });
                    p.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], dash, 6.0, 5.0));
                    p.text(r.center(), Align2::CENTER_CENTER, "+ Rack", FontId::new(16.0, strong()), if resp.hovered() { INK } else { INK_DIM });
                    if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
                        actions.push(Action::AddRack);
                    }
                });
            });
        });
    }

    fn overview_column(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let color = rack_color(cfg.color);
        let sr = self.sample_rate();
        let p = ui.painter().clone();
        let current = k == self.rack.cur();
        p.rect_filled(r, 3.0, PANEL_BOTTOM);
        p.rect_stroke(r, 3.0, Stroke::new(1.0, if current { color.gamma_multiply(0.7) } else { PANEL_EDGE }), egui::StrokeKind::Inside);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), 6.0)), 2.0, if cfg.on { color } else { TICK });

        // Nom (clic : ouvrir le rack) et branchements.
        let name_r = Rect::from_min_size(r.min + vec2(10.0, 12.0), vec2(r.width() - 20.0, 26.0));
        let resp = ui.interact(name_r, ui.scope_id().with(("ov_name", k)), Sense::click());
        let font = FontId::new(16.5, strong());
        p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &font, name_r.width()), font, if resp.hovered() { color } else if cfg.on { INK } else { INK_FAINT });
        if resp.hint("Clic : ouvrir ce rack").clicked() {
            actions.push(Action::SelectRack(k));
        }
        let small = FontId::new(12.0, egui::FontFamily::Proportional);
        let outs: Vec<String> = cfg.outs.iter().map(|o| self.rack.out_label(o)).collect();
        if cfg.on {
            p.text(r.left_top() + vec2(10.0, 44.0), Align2::LEFT_TOP, format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r)), small.clone(), INK_DIM);
        } else {
            p.text(r.left_top() + vec2(10.0, 44.0), Align2::LEFT_TOP, "Éteint : sans traitement", small.clone(), LED_AMBER);
        }
        p.text(
            r.left_top() + vec2(10.0, 60.0),
            Align2::LEFT_TOP,
            fit(&p, &format!("Sortie {}", if outs.is_empty() { "aucune".into() } else { outs.join(", ") }), &small, r.width() - 20.0),
            small.clone(),
            INK_DIM,
        );

        // ON, coupure, solo.
        let bar = Rect::from_min_size(r.left_top() + vec2(10.0, 82.0), vec2(r.width() - 20.0, 24.0));
        ui.scope_builder(UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = (bar.width() - 12.0) / 3.0;
            if toggle(ui, "ON", cfg.on, LED_GREEN, w).hint("Allumé : la chaîne traite le son · éteint : le signal passe sans traitement").clicked() {
                actions.push(Action::RackOn(k, !cfg.on));
            }
            if toggle(ui, "M", cfg.mute, LED_RED, w).hint("Couper ce rack").clicked() {
                actions.push(Action::RackMute(k, !cfg.mute));
            }
            if toggle(ui, "S", cfg.solo, LAMP, w).hint("Solo : seuls les racks en solo sonnent").clicked() {
                actions.push(Action::RackSolo(k, !cfg.solo));
            }
        });

        // Vu-mètres entrée et sortie.
        let meters_top = r.top() + 118.0;
        let meters_h = 120.0;
        let id = self.rack.chains[k].id;
        if let Some(ms_) = self.rack_meters.get(&id) {
            let mw = 9.0;
            for (j, (label, a, b)) in [("E", 0usize, 1usize), ("S", 2, 3)].into_iter().enumerate() {
                let x = r.left() + 30.0 + j as f32 * 70.0;
                for (n, idx) in [a, b].into_iter().enumerate() {
                    let mr = Rect::from_min_size(pos2(x + n as f32 * (mw + 3.0), meters_top), vec2(mw, meters_h));
                    widgets::ladder(&p, mr, &ms_[idx]);
                }
                p.text(pos2(x + mw + 1.5, meters_top + meters_h + 10.0), Align2::CENTER_CENTER, label, FontId::new(11.0, egui::FontFamily::Proportional), INK_FAINT);
            }
            let db = cfg.out_gain_db;
            p.text(
                pos2(r.right() - 12.0, meters_top + 4.0),
                Align2::RIGHT_TOP,
                if db <= -60.0 { "−∞".to_string() } else { format!("{:+.1}", db).replace('-', "−").replace('.', ",") },
                FontId::monospace(11.0),
                if db == 0.0 { INK_FAINT } else { LAMP },
            );
            p.text(pos2(r.right() - 12.0, meters_top + 18.0), Align2::RIGHT_TOP, "dB vol.", FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);
        }

        // Plugins : LED = bypass, nom = interface.
        let list_top = meters_top + meters_h + 26.0;
        let foot_h = 40.0;
        let list = Rect::from_min_max(pos2(r.left() + 8.0, list_top), pos2(r.right() - 8.0, r.bottom() - foot_h));
        p.line_segment([pos2(list.left(), list_top - 6.0), pos2(list.right(), list_top - 6.0)], Stroke::new(1.0, PANEL_EDGE));
        let plugs: Vec<(String, bool, bool, bool)> = self.rack.chains[k]
            .plugins
            .iter()
            .map(|p| (p.entry.name.clone(), p.flags.bypass.load(Ordering::Relaxed), p.flags.faulted.load(Ordering::Relaxed), p.has_editor()))
            .collect();
        ui.scope_builder(UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
            egui::ScrollArea::vertical().id_salt(("ov_list", k)).auto_shrink([false, false]).show(ui, |ui| {
                if plugs.is_empty() {
                    ui.label(RichText::new("Aucun plugin").size(12.5).color(INK_FAINT));
                }
                for (i, (name, bypass, faulted, has_editor)) in plugs.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    let led_r = Rect::from_center_size(pos2(row.left() + 9.0, row.center().y), vec2(18.0, 18.0));
                    let led = ui.interact(led_r, ui.scope_id().with(("ov_led", k, i)), Sense::click());
                    let pp = ui.painter();
                    widgets::led(pp, led_r.center(), 4.0, if *faulted { LED_RED } else { LED_GREEN }, (!bypass && cfg.on) || *faulted);
                    let led_hint = if !cfg.on {
                        "Rack éteint : la chaîne est contournée · clic : contourner ou réactiver ce plugin"
                    } else if *bypass {
                        "Contourné : clic pour réactiver"
                    } else {
                        "Actif : clic pour contourner"
                    };
                    if led.hint(led_hint).clicked() {
                        actions.push(Action::Bypass(k, i, !bypass));
                    }
                    let name_r = Rect::from_min_max(pos2(row.left() + 22.0, row.top()), row.max);
                    let nr = ui.interact(name_r, ui.scope_id().with(("ov_plug", k, i)), Sense::click());
                    let pp = ui.painter();
                    if nr.hovered() {
                        pp.rect_filled(name_r, 2.0, HIGHLIGHT);
                    }
                    let f = FontId::new(13.0, egui::FontFamily::Proportional);
                    pp.text(name_r.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, fit(pp, name, &f, name_r.width() - 8.0), f, if *bypass || !cfg.on { INK_FAINT } else { INK });
                    if nr.hint(if *has_editor { format!("{name} · clic : ouvrir l'interface") } else { name.clone() }).clicked() && *has_editor {
                        actions.push(Action::Editor(k, i));
                    }
                }
            });
        });

        // Pied : latence, alignement, charge.
        let ch = &self.rack.chains[k];
        let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
        let mut foot = format!("latence {}", ms(ch.latency, sr));
        if added > 0 {
            foot += &format!(" · +{}", ms(added, sr));
        }
        p.line_segment([pos2(r.left() + 8.0, r.bottom() - foot_h + 4.0), pos2(r.right() - 8.0, r.bottom() - foot_h + 4.0)], Stroke::new(1.0, PANEL_EDGE));
        p.text(pos2(r.left() + 10.0, r.bottom() - 26.0), Align2::LEFT_CENTER, foot, small.clone(), INK_FAINT);
        if self.rack.engine.is_running() {
            let cpu = engine::rack_cpu(&ch.controls);
            p.text(
                pos2(r.left() + 10.0, r.bottom() - 11.0),
                Align2::LEFT_CENTER,
                format!("CPU {} %", (cpu * 100.0).round() as i32),
                small,
                if cpu > 0.5 { LED_AMBER } else { INK_FAINT },
            );
        }
    }

    // -----------------------------------------------------------------------
    // Routage
    // -----------------------------------------------------------------------
    /// Titre d'une sortie : « Sortie 3-4 » ou « Micro « Gaudio Rack Live » ».
    fn out_title(&self, o: &OutPair) -> String {
        let l = self.rack.out_label(o);
        if o.micro_place().is_some() { l.replacen('m', "M", 1) } else { format!("Sortie {l}") }
    }

    pub(super) fn routing(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let (n_in, n_out) = self.channel_counts();
        let sr = self.sample_rate();
        // Paires de sortie proposées : 1-2, 3-4…, celles déjà utilisées hors de ce découpage, puis les Micros Windows.
        let mut pairs: Vec<OutPair> = (0..n_out.div_ceil(2).min(16)).map(|j| OutPair { l: 2 * j, r: (2 * j + 1).min(n_out - 1) }).collect();
        for cfg in &self.rack.session.racks {
            for o in &cfg.outs {
                if !pairs.contains(o) && o.micro_place().is_none() {
                    pairs.push(*o);
                }
            }
        }
        let used = self.rack.session.racks.iter().flat_map(|r| r.outs.iter().filter_map(|o| o.micro_place()));
        let mut places: Vec<usize> = self.rack.micros.iter().map(|m| m.info.place).chain(used).collect();
        places.sort_unstable();
        places.dedup();
        pairs.extend(places.into_iter().map(OutPair::micro));
        ui.scope_builder(UiBuilder::new().max_rect(area.shrink(18.0)), |ui| {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(RichText::new("Routage").font(FontId::new(20.0, strong())).color(INK));
                ui.add_space(4.0);
                let mut align = self.rack.session.align_outputs;
                if ui
                    .checkbox(&mut align, RichText::new("Aligner les sorties").strong())
                    .hint("Coché : les racks rapides attendent le plus lent de la même sortie (pas d'effet de filtre en peigne) · décoché : chaque rack sort au plus tôt (retours de scène)")
                    .changed()
                {
                    actions.push(Action::SetAlign(align));
                }
                ui.add_space(10.0);
                let running = self.rack.engine.running.clone();
                let card = match &running {
                    Some(n) => format!(
                        "Carte : {} entrée{}, {} sortie{}",
                        if n.in_device.is_some() { n.in_channels } else { 0 },
                        if n.in_channels > 1 { "s" } else { "" },
                        n.out_channels,
                        if n.out_channels > 1 { "s" } else { "" }
                    ),
                    None => "Audio arrêté : les canaux réels de la carte s'afficheront au démarrage".into(),
                };
                ui.label(RichText::new(card).color(INK_FAINT));
                ui.add_space(8.0);

                egui::Grid::new("routing_grid").num_columns(4 + pairs.len()).spacing([14.0, 8.0]).striped(true).show(ui, |ui| {
                    ui.label(RichText::new("Rack").color(INK_DIM));
                    ui.label(RichText::new("Entrée").color(INK_DIM));
                    for o in &pairs {
                        ui.label(RichText::new(self.out_title(o)).color(if o.micro_place().is_some() { INK } else { INK_DIM }));
                    }
                    ui.label(RichText::new("Latence").color(INK_DIM));
                    ui.label(RichText::new("Alignement").color(INK_DIM));
                    ui.end_row();

                    for k in 0..self.rack.chains.len() {
                        let cfg = self.rack.session.racks[k].clone();
                        ui.horizontal(|ui| {
                            let (sw, _) = ui.allocate_exact_size(vec2(6.0, 20.0), Sense::hover());
                            ui.painter().rect_filled(sw, 1.0, rack_color(cfg.color));
                            if ui.add(egui::Label::new(RichText::new(&cfg.name).strong()).sense(Sense::click())).hint("Clic : ouvrir ce rack").clicked() {
                                actions.push(Action::SelectRack(k));
                            }
                        });
                        // Entrée : un canal (mono) ou une paire (stéréo).
                        let mut input = (cfg.in_l, cfg.in_r);
                        let label = |l: usize, r: usize| if l == r { format!("{} (mono)", l + 1) } else { format!("{}-{} (stéréo)", l + 1, r + 1) };
                        egui::ComboBox::from_id_salt(("route_in", cfg.id)).selected_text(label(input.0, input.1)).width(130.0).show_ui(ui, |ui| {
                            for c in 0..n_in.max(input.0.max(input.1) + 1) {
                                ui.selectable_value(&mut input, (c, c), label(c, c));
                            }
                            ui.separator();
                            for j in 0..n_in.div_ceil(2) {
                                if 2 * j + 1 < n_in {
                                    ui.selectable_value(&mut input, (2 * j, 2 * j + 1), label(2 * j, 2 * j + 1));
                                }
                            }
                        });
                        let mut outs = cfg.outs.clone();
                        for o in &pairs {
                            let mut on = outs.contains(o);
                            let beyond = running.is_some() && o.micro_place().is_none() && o.l.max(o.r) >= n_out;
                            let resp = ui.add_enabled(!beyond, egui::Checkbox::without_text(&mut on));
                            if resp.changed() {
                                if on {
                                    outs.push(*o);
                                } else {
                                    outs.retain(|x| x != o);
                                }
                            }
                        }
                        if input != (cfg.in_l, cfg.in_r) || outs != cfg.outs {
                            actions.push(Action::SetRoute(k, input, outs));
                        }
                        let ch = &self.rack.chains[k];
                        ui.label(RichText::new(ms(ch.latency, sr)).monospace().color(INK_DIM));
                        let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
                        ui.label(
                            RichText::new(if !self.rack.session.align_outputs {
                                "—".to_string()
                            } else if added > 0 {
                                format!("+{}", ms(added, sr))
                            } else {
                                "aucun retard".into()
                            })
                            .monospace()
                            .color(if added > 0 { LAMP } else { INK_FAINT }),
                        );
                        ui.end_row();
                    }
                });

                // Résumé par sortie : qui y arrive, avec quelle latence.
                ui.add_space(14.0);
                ui.label(RichText::new("Par sortie").font(FontId::new(15.0, strong())).color(INK));
                ui.add_space(2.0);
                let mut any = false;
                for o in &pairs {
                    let users: Vec<usize> = (0..self.rack.chains.len()).filter(|k| self.rack.session.racks[*k].outs.contains(o)).collect();
                    if users.is_empty() {
                        continue;
                    }
                    any = true;
                    let total = users
                        .iter()
                        .map(|k| {
                            let ch = &self.rack.chains[*k];
                            let j = self.rack.session.racks[*k].outs.iter().position(|x| x == o).unwrap_or(0);
                            ch.latency + ch.delays.get(j).copied().unwrap_or(0)
                        })
                        .max()
                        .unwrap_or(0);
                    let names: Vec<String> = users.iter().map(|k| self.rack.session.racks[*k].name.clone()).collect();
                    let buffer = running.as_ref().and_then(|n| match n.buffer {
                        cpal::BufferSize::Fixed(b) => Some(b),
                        cpal::BufferSize::Default => None,
                    });
                    let mut line = format!("{} : {} · plugins {}", self.out_title(o), names.join(", "), ms(total, sr));
                    if let Some(b) = buffer.filter(|_| o.micro_place().is_none()) {
                        line += &format!(" · avec le tampon (entrée + sortie) {}", ms(total + 2 * b, sr));
                    }
                    ui.label(RichText::new(line).color(INK_DIM));
                }
                if !any {
                    ui.label(RichText::new("Aucun rack n'est branché sur une sortie : coche au moins une case.").color(LED_AMBER));
                }
                ui.add_space(12.0);
                if widgets::hw_button(ui, "+ Rack", None).hint("Ajouter un rack vide (première entrée libre)").clicked() {
                    actions.push(Action::AddRack);
                }
                ui.add_space(22.0);
                // Largeur visible, même si le tableau, lui, déborde.
                let w = area.width() - 36.0;
                ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| self.micros_section(ui, actions));
            });
        });
    }
}
