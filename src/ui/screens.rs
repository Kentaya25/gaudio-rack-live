//! Écran principal : barre d'état, tiroir des plugins, baie de rack,
//! pont de vu-mètres et barre de scènes.

use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, UiBuilder};

use super::{Action, App};
use crate::control::Target;
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint, Icon, MeterState};
use crate::vst::module::ClassEntry;

const EAR: f32 = 22.0;
const UNIT_H: f32 = 64.0;

fn fmt_db(db: f32) -> String {
    if db <= -99.0 {
        "−∞".into()
    } else {
        format!("{:+.1}", db).replace('-', "−")
    }
}

impl App {
    // -----------------------------------------------------------------------
    // Barre du haut
    // -----------------------------------------------------------------------
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::top("top")
            .exact_size(52.0)
            .frame(Frame::NONE.fill(CHASSIS_DEEP).inner_margin(Margin::symmetric(14, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                let narrow = ui.available_width() < 1060.0;
                ui.horizontal_centered(|ui| {
                    // Marque Gaudio : trois anneaux de la trichromie nuit, légèrement décalés (comme le logo du site).
                    let (mark, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    let c = mark.center();
                    for (d, col) in [
                        (vec2(-1.6, -0.8), Color32::from_rgb(0xFF, 0x3B, 0x30)),
                        (vec2(1.5, -0.4), Color32::from_rgb(0x27, 0xD8, 0x5E)),
                        (vec2(0.2, 1.6), Color32::from_rgb(0x2F, 0x6B, 0xFF)),
                    ] {
                        ui.painter().circle_stroke(c + d, 8.5, Stroke::new(2.2, col.gamma_multiply(0.9)));
                    }
                    ui.label(RichText::new("Gaudio").font(FontId::new(13.0, egui::FontFamily::Proportional)).color(INK_FAINT));
                    ui.label(RichText::new("Rack Live").font(FontId::new(23.0, strong())).color(INK));
                    ui.add_space(if narrow { 10.0 } else { 18.0 });

                    let running = self.rack.engine.running.clone();
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    widgets::led(ui.painter(), rect.center(), 5.0, if running.is_some() { LED_GREEN } else { LED_RED }, true);
                    match &running {
                        Some(n) => {
                            let ms = match n.buffer {
                                cpal::BufferSize::Fixed(b) => format!("{:.1} ms", b as f32 * 1000.0 / n.sample_rate as f32).replace('.', ","),
                                cpal::BufferSize::Default => "auto".into(),
                            };
                            ui.label(RichText::new(format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ",")).color(INK))
                                .hint(format!("Tampon {ms}"));
                            if !narrow {
                                ui.label(RichText::new(format!("tampon {ms}")).color(INK_DIM));
                                ui.add_space(10.0);
                            }
                            // Charge CPU sous forme de petite jauge.
                            let cpu = engine::cpu_load(&self.rack.engine.meters).clamp(0.0, 1.0);
                            if !narrow {
                                ui.label(RichText::new("CPU").color(INK_DIM));
                                let (br, _) = ui.allocate_exact_size(vec2(64.0, 8.0), Sense::hover());
                                let p = ui.painter();
                                p.rect_filled(br.expand(1.0), 2.0, GROOVE);
                                let mut fr = br;
                                fr.set_width(br.width() * cpu.max(0.02));
                                p.rect_filled(fr, 1.5, if cpu > 0.8 { LED_RED } else if cpu > 0.5 { LED_AMBER } else { LED_GREEN });
                            }
                            let m = &self.rack.engine.meters;
                            let (u, x) = (m.underruns.load(Ordering::Relaxed), m.xruns.load(Ordering::Relaxed));
                            if u + x > 0 {
                                ui.add_space(6.0);
                                let txt = if narrow { format!("{} coup.", u + x) } else { format!("{} coupure{}", u + x, if u + x > 1 { "s" } else { "" }) };
                                ui.label(RichText::new(txt).color(LED_AMBER))
                                    .hint(format!(
                                        "{u} trou(s) dans le tampon d'entrée, {x} signalé(s) par le pilote. Quelques-uns au démarrage, c'est normal ; \
                                         s'ils augmentent régulièrement, monte la taille du tampon ou passe en ASIO."
                                    ));
                            }
                        }
                        None => {
                            ui.label(RichText::new("Audio arrêté").color(INK_DIM));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
                        let label = match (muted, narrow) {
                            (true, _) => "Sortie coupée",
                            (false, true) => "Couper",
                            (false, false) => "Couper la sortie",
                        };
                        let r = widgets::hw_button(ui, label, muted.then_some(LED_RED))
                            .hint("Coupe immédiatement tout le son de sortie");
                        if r.clicked() {
                            self.rack.engine.controls.mute.store(!muted, Ordering::Relaxed);
                        }
                        ui.add_space(4.0);
                        if running.is_some() {
                            if widgets::hw_button(ui, if narrow { "Arrêter" } else { "Arrêter l'audio" }, None).clicked() {
                                actions.push(Action::StopAudio);
                            }
                        } else if widgets::hw_button(ui, if narrow { "Démarrer" } else { "Démarrer l'audio" }, Some(LED_GREEN)).clicked() {
                            self.rack.session.audio.autostart = true;
                            actions.push(Action::StartAudio);
                        }
                        ui.add_space(if narrow { 6.0 } else { 14.0 });
                        if widgets::hw_button(ui, if narrow { "Scène" } else { "Mode scène" }, None)
                            .hint("Plein écran pour le concert : scènes, GO, coupure (F11 ; Échap pour revenir)")
                            .clicked()
                        {
                            let ctx = ui.ctx().clone();
                            self.set_stage(&ctx, true);
                        }
                        if widgets::hw_button(ui, "MIDI", None).hint("Commandes MIDI apprises : pédalier, GO, scènes, bypass, racks").clicked() {
                            self.show_midi = true;
                        }
                        if widgets::hw_button(ui, "Diagnostic", None).clicked() {
                            self.show_diag = true;
                        }
                        if widgets::hw_button(ui, if narrow { "Réglages" } else { "Réglages audio" }, None).clicked() {
                            self.draft = self.rack.session.audio.clone();
                            self.show_settings = true;
                        }
                    });
                });
            });
    }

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
                        ui.label(RichText::new(h).size(13.0).color(LAMP));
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

    // -----------------------------------------------------------------------
    // Tiroir des plugins
    // -----------------------------------------------------------------------
    pub(super) fn browser(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::left("browser")
            .resizable(true)
            .default_size(250.0)
            .min_size(200.0)
            .max_size(420.0)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin { left: 12, right: 10, top: 12, bottom: 10 }))
            .show(ui, |ui| {
                ui.label(RichText::new("Plugins").font(FontId::new(17.5, strong())).color(INK));
                ui.add_space(2.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Rechercher un plugin ou un éditeur")
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(8, 6)),
                );
                if let Some((d, t, name)) = &self.scan_progress {
                    ui.add_space(4.0);
                    widgets::progress(ui, if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }, &format!("Analyse des plugins : {d} sur {t} ({name})"));
                    if ui.small_button("Arrêter l'analyse").clicked() {
                        if let Some(c) = &self.scan_ctl {
                            c.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                }
                ui.add_space(6.0);
                let f = self.filter.to_lowercase();
                let list: Vec<ClassEntry> = self
                    .classes
                    .iter()
                    .filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f) || c.vendor.to_lowercase().contains(&f))
                    .cloned()
                    .collect();
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 64.0).show(ui, |ui| {
                    if self.classes.is_empty() && self.scan_rx.is_none() {
                        ui.label(RichText::new("Aucun plugin VST3 trouvé. Dossiers parcourus :").color(INK));
                        for dir in crate::vst::scan::search_paths(&self.rack.session.extra_vst3_paths) {
                            let exists = dir.is_dir();
                            ui.label(
                                RichText::new(format!("{} {}", if exists { "•" } else { "×" }, dir.display()))
                                    .size(13.0)
                                    .color(if exists { INK_DIM } else { INK_FAINT }),
                            )
                            .hint(if exists { "Dossier présent, mais sans fichier .vst3" } else { "Ce dossier n'existe pas sur ce PC" });
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Si tes plugins sont ailleurs, ajoute leur dossier dans Réglages audio. Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.")
                                .size(13.0)
                                .color(INK_DIM),
                        );
                    } else if list.is_empty() && !f.is_empty() {
                        ui.label(RichText::new("Aucun résultat.").color(INK_DIM));
                    }
                    let mut vendor: Option<String> = None;
                    let mut open = false;
                    for c in &list {
                        if vendor.as_deref() != Some(c.vendor.as_str()) {
                            vendor = Some(c.vendor.clone());
                            open = !f.is_empty() || self.open_vendors.contains(&c.vendor);
                            let count = list.iter().filter(|x| x.vendor == c.vendor).count();
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                            let p = ui.painter();
                            if resp.hovered() {
                                p.rect_filled(r, 3.0, PANEL_BOTTOM);
                            }
                            // Chevron dessiné
                            let cc = pos2(r.left() + 10.0, r.center().y);
                            let s = 4.0;
                            let pts = if open {
                                vec![pos2(cc.x - s, cc.y - s * 0.5), pos2(cc.x + s, cc.y - s * 0.5), pos2(cc.x, cc.y + s * 0.6)]
                            } else {
                                vec![pos2(cc.x - s * 0.5, cc.y - s), pos2(cc.x + s * 0.6, cc.y), pos2(cc.x - s * 0.5, cc.y + s)]
                            };
                            p.add(egui::Shape::convex_polygon(pts, INK_DIM, Stroke::NONE));
                            let vname = if c.vendor.is_empty() { "Éditeur inconnu" } else { &c.vendor };
                            p.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, vname, FontId::new(15.0, strong()), INK);
                            p.text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::monospace(11.0), INK_FAINT);
                            if resp.clicked() && f.is_empty() && !self.open_vendors.remove(&c.vendor) {
                                self.open_vendors.insert(c.vendor.clone());
                            }
                        }
                        if open {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                            let p = ui.painter();
                            if resp.hovered() {
                                p.rect_filled(r, 3.0, PANEL_TOP);
                                p.text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, "double-clic", FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);
                            }
                            p.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &c.name, FontId::new(13.0, egui::FontFamily::Proportional), if resp.hovered() { INK } else { INK_DIM });
                            let target = self.rack.session.racks[self.rack.cur()].name.clone();
                            let resp = resp.hint(if c.sub_categories.is_empty() { format!("Double-clic : monter dans {target}") } else { format!("{} · double-clic : monter dans {target}", c.sub_categories.replace('|', " · ")) });
                            if resp.double_clicked() {
                                actions.push(Action::Add(c.clone()));
                            }
                            resp.context_menu(|ui| {
                                if ui.button("Monter dans le rack").clicked() {
                                    actions.push(Action::Add(c.clone()));
                                    ui.close();
                                }
                            });
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.scan_rx.is_none(), egui::Button::new("Chercher les nouveaux")).clicked() {
                        actions.push(Action::Rescan(false));
                    }
                    if ui
                        .add_enabled(self.scan_rx.is_none(), egui::Button::new("Tout réanalyser"))
                        .hint("Réanalyse tous les fichiers, même ceux déjà connus")
                        .clicked()
                    {
                        actions.push(Action::Rescan(true));
                    }
                });
                let fails = self.cache.failures();
                if !fails.is_empty() {
                    ui.collapsing(RichText::new(format!("{} fichier{} ignoré{}", fails.len(), if fails.len() > 1 { "s" } else { "" }, if fails.len() > 1 { "s" } else { "" })).size(13.0).color(INK_FAINT), |ui| {
                        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                            for (p, e) in fails {
                                ui.label(RichText::new(format!("{} : {e}", p.file_name().unwrap_or_default().to_string_lossy())).size(12.0).color(INK_DIM));
                            }
                        });
                    });
                }
            });
    }

    // -----------------------------------------------------------------------
    // Pont de vu-mètres et faders
    // -----------------------------------------------------------------------
    pub(super) fn master(&mut self, ui: &mut egui::Ui, _actions: &mut Vec<Action>) {
        // Les tranches montrent les vu-mètres du rack affiché.
        let id = self.rack.chains[self.rack.cur()].id;
        let mut states = self.rack_meters.remove(&id).unwrap_or_default();
        std::mem::swap(&mut self.meter_states, &mut states);
        self.master_strips(ui);
        std::mem::swap(&mut self.meter_states, &mut states);
        self.rack_meters.insert(id, states);
    }

    fn master_strips(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("master")
            .exact_size(258.0)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 12 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect().expand2(vec2(14.0, 12.0));
                ui.painter().line_segment([full.left_top(), full.left_bottom()], Stroke::new(1.0, PANEL_EDGE));
                let area = ui.available_rect_before_wrap();
                ui.painter().rect_filled(area, 4.0, CHASSIS_DEEP);
                ui.painter().rect_stroke(area, 4.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);

                let col_w = (area.width() - 16.0) / 2.0;
                let mut changed = false;
                for (k, title) in ["Entrée", "Sortie"].iter().enumerate() {
                    let x0 = area.left() + 8.0 + k as f32 * col_w;
                    let r = Rect::from_min_size(pos2(x0, area.top() + 8.0), vec2(col_w, area.height() - 16.0));
                    if k == 1 {
                        ui.painter().line_segment([pos2(x0, r.top() + 4.0), pos2(x0, r.bottom() - 4.0)], Stroke::new(1.0, PANEL_EDGE));
                    }
                    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                        changed |= self.strip(ui, k, title);
                    });
                }
                if changed {
                    let k = self.rack.cur();
                    self.rack.apply_rack_controls(k);
                    self.rack.mark_dirty();
                }
            });
    }

    /// Une tranche : titre, témoins de saturation, échelles L/R, fader, valeurs.
    fn strip(&mut self, ui: &mut egui::Ui, k: usize, title: &str) -> bool {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.text(pos2(r.center().x, r.top() + 10.0), Align2::CENTER_CENTER, title, FontId::new(15.0, strong()), INK);

        let meter_top = r.top() + 44.0;
        let meter_bottom = r.bottom() - 46.0;
        let mw = 11.0;
        let fader_w = 36.0;
        // Disposition : [fader] [échelle] [L] [R]
        let fx = r.left() + 4.0;
        let lx = r.right() - 2.0 * mw - 10.0;
        let scale_r = Rect::from_min_max(pos2(fx + fader_w + 2.0, meter_top), pos2(lx - 4.0, meter_bottom));
        let ml = Rect::from_min_max(pos2(lx, meter_top), pos2(lx + mw, meter_bottom));
        let mr = Rect::from_min_max(pos2(lx + mw + 4.0, meter_top), pos2(lx + 2.0 * mw + 4.0, meter_bottom));

        let (l_idx, r_idx) = if k == 0 { (0, 1) } else { (2, 3) };
        // Témoins de saturation (clic pour effacer).
        for (idx, mrect) in [(l_idx, ml), (r_idx, mr)] {
            let c = pos2(mrect.center().x, r.top() + 30.0);
            let clip = self.meter_states[idx].clip;
            widgets::led(&p, c, 4.0, LED_RED, clip);
            let hit = ui.interact(Rect::from_center_size(c, vec2(16.0, 16.0)), ui.scope_id().with(("clip", idx)), Sense::click());
            if hit.hint("Saturation : clic pour effacer").clicked() {
                self.meter_states[idx].clip = false;
            }
        }
        widgets::ladder(&p, ml, &self.meter_states[l_idx]);
        widgets::ladder(&p, mr, &self.meter_states[r_idx]);
        widgets::scale(&p, scale_r);
        p.text(pos2(ml.center().x, meter_bottom + 10.0), Align2::CENTER_CENTER, "G", FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);
        p.text(pos2(mr.center().x, meter_bottom + 10.0), Align2::CENTER_CENTER, "D", FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);

        // Fader de gain
        let fader_rect = Rect::from_min_max(pos2(fx, meter_top - 8.0), pos2(fx + fader_w, meter_bottom + 8.0));
        let cur = self.rack.cur();
        let cfg = &mut self.rack.session.racks[cur];
        let (value, min, max) = if k == 0 { (&mut cfg.in_gain_db, -24.0, 24.0) } else { (&mut cfg.out_gain_db, -60.0, 12.0) };
        let mut changed = false;
        ui.scope_builder(UiBuilder::new().max_rect(fader_rect), |ui| {
            let resp = widgets::fader(ui, ui.scope_id().with(("fader", k)), value, min, max, fader_rect.size());
            changed = resp.changed();
        });

        // Valeurs : gain du fader et crête maintenue.
        let hold = self.meter_states[l_idx].hold.max(self.meter_states[r_idx].hold);
        p.text(
            pos2(fader_rect.center().x, r.bottom() - 18.0),
            Align2::CENTER_CENTER,
            format!("{} dB", fmt_db(*value)),
            FontId::monospace(11.0),
            if *value == 0.0 { INK_DIM } else { LAMP },
        );
        let hold_c = if hold > -3.0 { LED_RED } else if hold > -12.0 { LED_AMBER } else { INK_DIM };
        p.text(pos2((ml.left() + mr.right()) / 2.0, r.bottom() - 18.0), Align2::CENTER_CENTER, fmt_db(hold.max(-120.0)), FontId::monospace(11.0), hold_c);
        p.text(pos2(fader_rect.center().x, r.bottom() - 4.0), Align2::CENTER_CENTER, if k == 0 { "gain" } else { "volume" }, FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);
        if k == 0 {
            // Signal de test : vérifier la chaîne sans micro.
            let on = self.rack.engine.controls.test_tone.load(Ordering::Relaxed);
            let c = pos2(r.center().x, r.top() + 30.0);
            let tr = Rect::from_center_size(c - vec2(18.0, 0.0), vec2(52.0, 18.0));
            let hit = ui.interact(tr, ui.scope_id().with("tone"), Sense::click());
            p.rect_filled(tr, 3.0, if on { LAMP } else if hit.hovered() { HIGHLIGHT } else { PANEL_TOP });
            p.text(tr.center(), Align2::CENTER_CENTER, "test", FontId::new(11.5, strong()), if on { CHASSIS_DEEP } else { INK_DIM });
            if hit.hint("Signal de test 440 Hz à la place de l'entrée, pour vérifier la chaîne sans micro").clicked() {
                self.rack.engine.controls.test_tone.store(!on, Ordering::Relaxed);
            }
        }
        p.text(pos2((ml.left() + mr.right()) / 2.0, r.bottom() - 4.0), Align2::CENTER_CENTER, "crête", FontId::new(10.5, egui::FontFamily::Proportional), INK_FAINT);
        changed
    }

    // -----------------------------------------------------------------------
    // Baie de rack
    // -----------------------------------------------------------------------
    pub(super) fn rack_bay(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let bay = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(bay, 0.0, CHASSIS_DEEP);
        // Bords de la baie : un simple filet de chaque côté (charte : des traits, pas de matériel simulé).
        for x in [bay.left() + 9.0, bay.right() - 9.0] {
            p.line_segment([pos2(x, bay.top()), pos2(x, bay.bottom())], Stroke::new(1.0, PANEL_EDGE));
        }

        // Bannière de diagnostic de l'entrée, en haut de la baie.
        let inner = bay.shrink2(vec2(18.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.add_space(12.0);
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

            self.rack_header(ui, actions);
            ui.add_space(10.0);
            let n = self.rack.plugins().len();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for i in 0..n {
                    self.rack_unit(ui, i, n, actions);
                    ui.add_space(6.0);
                }
                // Emplacement vide : invite à monter un module.
                let (r, slot) = ui.allocate_exact_size(vec2(ui.available_width(), UNIT_H), Sense::hover());
                let dash = Stroke::new(1.0, TICK);
                let pp = ui.painter();
                pp.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], dash, 6.0, 5.0));
                let (msg, col) = if n == 0 {
                    ("Rack vide : double-clique sur un plugin de la liste à gauche pour l'ajouter", INK_DIM)
                } else {
                    ("Double-clique sur un plugin de la liste pour l'ajouter en bout de chaîne", INK_FAINT)
                };
                pp.text(r.center(), Align2::CENTER_CENTER, msg, FontId::new(14.0, egui::FontFamily::Proportional), col);
                slot.hint("Emplacement libre : double-clique sur un plugin à gauche pour l'ajouter en bout de chaîne");
                ui.add_space(12.0);
            });
        });
    }

    fn rack_unit(&mut self, ui: &mut egui::Ui, i: usize, n: usize, actions: &mut Vec<Action>) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), UNIT_H), Sense::hover());
        let p = ui.painter().clone();
        widgets::rack_panel(&p, r, EAR);

        let k = self.rack.cur();
        let plug = &self.rack.plugins()[i];
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let faulted = plug.flags.faulted.load(Ordering::Relaxed);
        let nans = plug.flags.nan_events.load(Ordering::Relaxed);
        let running = self.rack.engine.is_running();
        let (pi, po) = self.diag.plug.get(&plug.uid).copied().unwrap_or((0.0, 0.0));
        let name = plug.entry.name.clone();
        let vendor = plug.entry.vendor.clone();
        let editor_open = plug.editor.is_some();
        let has_editor = plug.has_editor();
        let uid = plug.uid;
        let safe = self.rack.is_recall_safe(uid);
        let latency_ms = self.rack.engine.running.as_ref().map(|nn| plug.latency as f32 * 1000.0 / nn.sample_rate as f32).unwrap_or(0.0);

        let inner = Rect::from_min_max(pos2(r.left() + EAR + 10.0, r.top()), pos2(r.right() - EAR - 8.0, r.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            // LED d'alimentation = bypass.
            let led_color = if faulted { LED_RED } else if nans > 0 { LED_AMBER } else { LED_GREEN };
            let rack_on = self.rack.session.racks[k].on;
            let led_on = (!bypass && rack_on) || faulted;
            let resp = widgets::led_switch(ui, led_on, led_color).hint(if faulted {
                "Module en erreur : il est contourné pour protéger la sortie. Clic pour réessayer."
            } else if !rack_on {
                "Rack éteint : toute la chaîne est contournée (bouton ON en haut). Clic : contourner ou réactiver ce plugin"
            } else if bypass {
                "Contourné (bypass) : clic pour réactiver"
            } else {
                "Actif : clic pour le contourner (bypass)"
            });
            if resp.clicked() {
                if faulted || nans > 0 {
                    actions.push(Action::ResetFault(i));
                } else {
                    actions.push(Action::Bypass(k, i, !bypass));
                }
            }
            ui.add_space(4.0);
            p.text(pos2(ui.cursor().left() + 8.0, r.center().y), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::monospace(11.0), INK_DIM);
            ui.add_space(20.0);

            // Largeurs : les commandes restent toujours visibles, le nom prend le reste.
            let w = ui.available_width();
            let compact = w < 560.0;
            let tight = w < 400.0;
            let meters_w = if w < 360.0 { 0.0 } else if compact { 76.0 } else { 118.0 };
            let editor_label = match (editor_open, compact) {
                (true, true) => "Ouverte",
                (true, false) => "Interface ouverte",
                (false, true) => "Interface",
                (false, false) => "Ouvrir l'interface",
            };
            let btn_w = if has_editor { widgets::hw_button_width(ui, editor_label) + 8.0 } else { 0.0 };
            let right_w = if self.confirm_remove == Some(i) {
                widgets::hw_button_width(ui, "Annuler") + widgets::hw_button_width(ui, "Retirer") + 16.0
            } else if tight {
                24.0 + 8.0
            } else {
                3.0 * 24.0 + 16.0
            };
            let name_w = (w - meters_w - 12.0 - btn_w - right_w - 16.0).max(60.0);

            // Nom et éditeur, façon bande de nommage ; nom complet au survol s'il est tronqué.
            let (nr, name_resp) = ui.allocate_exact_size(vec2(name_w, UNIT_H - 16.0), Sense::click());
            // Clic droit sur le module : toutes les actions, même quand la place manque.
            name_resp.context_menu(|ui| {
                if ui.button(if bypass { "Réactiver" } else { "Contourner (bypass)" }).clicked() {
                    actions.push(Action::Bypass(k, i, !bypass));
                    ui.close();
                }
                if has_editor && ui.button("Ouvrir l'interface").clicked() {
                    actions.push(Action::Editor(k, i));
                    ui.close();
                }
                ui.separator();
                if ui
                    .button(if safe { "Ne plus protéger des scènes" } else { "Protéger des scènes" })
                    .hint("Protégé : aucune scène ne modifie ce plugin (pratique pour un limiteur de sortie)")
                    .clicked()
                {
                    actions.push(Action::SetSafe(uid, !safe));
                    ui.close();
                }
                if ui.button("Apprendre une commande MIDI (bypass)").clicked() {
                    actions.push(Action::Learn(Target::Bypass(uid)));
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(i > 0, egui::Button::new("Monter")).clicked() {
                    actions.push(Action::Move(i, i - 1));
                    ui.close();
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("Descendre")).clicked() {
                    actions.push(Action::Move(i, i + 1));
                    ui.close();
                }
                ui.separator();
                if ui.button(RichText::new("Retirer du rack").color(LED_RED)).clicked() {
                    self.confirm_remove = Some(i);
                    ui.close();
                }
            });
            let name_color = if bypass { INK_DIM } else { INK };
            let font = FontId::new(17.5, strong());
            let mut shown = name.clone();
            let mut truncated = false;
            while shown.chars().count() > 2 && p.layout_no_wrap(shown.clone(), font.clone(), name_color).size().x > name_w {
                shown.pop();
                shown.pop();
                shown.push('…');
                truncated = true;
            }
            p.text(pos2(nr.left(), nr.center().y - 8.0), Align2::LEFT_CENTER, shown, font, name_color);
            if truncated {
                name_resp.hint(format!("{name} · clic droit : actions"));
            } else {
                name_resp.hint("Clic droit : actions");
            }
            let mut sub = if faulted {
                "en erreur, contourné".to_string()
            } else if nans > 0 {
                "valeurs invalides contournées".to_string()
            } else if bypass {
                format!("{vendor}, contourné")
            } else if latency_ms >= 0.1 {
                format!("{vendor}, latence {:.1} ms", latency_ms).replace('.', ",")
            } else {
                vendor.clone()
            };
            if safe {
                sub += ", protégé des scènes";
            }
            // Sous-titre coupé à la largeur du nom, jamais sous les boutons.
            p.with_clip_rect(nr.expand2(vec2(0.0, 12.0))).text(
                pos2(nr.left(), nr.center().y + 12.0),
                Align2::LEFT_CENTER,
                sub,
                FontId::new(12.5, egui::FontFamily::Proportional),
                if faulted { LED_RED } else { INK_DIM },
            );

            // Mini-vu-mètres entrée/sortie du module.
            if meters_w > 0.0 {
                let (mr, _) = ui.allocate_exact_size(vec2(meters_w, 30.0), Sense::hover());
                let show = running && !bypass;
                for (row, (lbl, v)) in [("E", pi), ("S", po)].into_iter().enumerate() {
                    let y = mr.top() + 4.0 + row as f32 * 14.0;
                    p.text(pos2(mr.left(), y + 4.0), Align2::LEFT_CENTER, lbl, FontId::new(10.5, egui::FontFamily::Proportional), INK_DIM);
                    widgets::mini_meter(&p, Rect::from_min_size(pos2(mr.left() + 12.0, y), vec2(mr.width() - 12.0, 8.0)), if show { v } else { 0.0 });
                }
                ui.add_space(12.0);
            }

            if has_editor && widgets::hw_button(ui, editor_label, editor_open.then_some(LAMP)).clicked() {
                actions.push(Action::Editor(k, i));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.confirm_remove == Some(i) {
                    if widgets::hw_button(ui, "Annuler", None).clicked() {
                        self.confirm_remove = None;
                    }
                    if widgets::hw_button(ui, "Retirer", Some(LED_RED)).clicked() {
                        actions.push(Action::Remove(i));
                        self.confirm_remove = None;
                    }
                    return;
                }
                if widgets::icon_button(ui, Icon::Close, true).hint("Retirer du rack").clicked() {
                    self.confirm_remove = Some(i);
                }
                if tight {
                    return;
                }
                if widgets::icon_button(ui, Icon::Down, i + 1 < n).hint("Descendre").clicked() {
                    actions.push(Action::Move(i, i + 1));
                }
                if widgets::icon_button(ui, Icon::Up, i > 0).hint("Monter").clicked() {
                    actions.push(Action::Move(i, i - 1));
                }
            });
        });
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
