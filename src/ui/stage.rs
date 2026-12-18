//! Mode scène : un écran pour jouer, lisible de loin.
//! Plein écran, grandes tuiles de scènes (1 à 9), état de la chaîne, gros vu-mètres et
//! un grand bouton pour couper la sortie. Rien ne s'y modifie par erreur : pas de fader,
//! pas d'ajout ni de suppression ; on revient au mode réglage avec Échap, F11 ou le bouton.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, FontId, Frame, Margin, Rect, RichText, Sense, Stroke};

use super::{Action, App};
use crate::control::{self, Target};
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint};

/// Raccourcit un texte (avec « … ») pour qu'il tienne dans `max_w`.
fn fit(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let mut shown = text.to_string();
    // Chaque tour retire un caractère de plus : la boucle se termine toujours.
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
    pub(super) fn set_stage(&mut self, ctx: &egui::Context, on: bool) {
        self.stage = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        self.rack.info(if on { "Mode scène : Échap ou F11 pour revenir aux réglages" } else { "Mode réglages" });
    }

    pub(super) fn stage_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        self.stage_top(ui, &ctx);
        self.status_bar(ui);
        self.stage_meters(ui);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin::same(20)))
            .show(ui, |ui| {
                self.stage_chain(ui);
                ui.add_space(16.0);
                self.stage_cue(ui, actions);
                ui.add_space(16.0);
                self.stage_scenes(ui, actions);
            });
    }

    /// Bandeau de conduite : scène en cours (avec sa note), précédente, et GO vers la suivante.
    fn stage_cue(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        let prev = control::previous_scene(active, n);
        let h = 112.0;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let go_w = (r.width() * 0.32).clamp(220.0, 380.0);
        let prev_w = 130.0;
        let cur = Rect::from_min_max(r.min, pos2(r.right() - go_w - prev_w - 24.0, r.bottom()));
        let prev_r = Rect::from_min_size(pos2(cur.right() + 12.0, r.top()), vec2(prev_w, h));
        let go_r = Rect::from_min_max(pos2(r.right() - go_w, r.top()), r.max);
        let p = ui.painter().clone();

        // En cours
        p.rect_stroke(cur, 2.0, Stroke::new(1.0, PANEL_EDGE.gamma_multiply(1.6)), egui::StrokeKind::Inside);
        p.text(cur.left_top() + vec2(18.0, 12.0), Align2::LEFT_TOP, "EN COURS", FontId::new(13.0, strong()), INK_FAINT);
        match active {
            Some(k) => {
                let s = &self.rack.session.snapshots[k];
                let font = FontId::new(32.0, strong());
                let title = fit(&p, &format!("{}  {}", k + 1, s.name), &font, cur.width() - 36.0);
                p.text(cur.left_top() + vec2(18.0, 34.0), Align2::LEFT_TOP, title, font, LAMP);
                let note = s.note.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
                if !note.is_empty() {
                    let nf = FontId::new(17.0, egui::FontFamily::Proportional);
                    p.text(cur.left_bottom() + vec2(18.0, -14.0), Align2::LEFT_BOTTOM, fit(&p, &note, &nf, cur.width() - 36.0), nf, INK);
                }
            }
            None => {
                p.text(cur.left_top() + vec2(18.0, 38.0), Align2::LEFT_TOP, "Aucune scène rappelée", FontId::new(26.0, strong()), INK_DIM);
            }
        }

        // Précédente
        let resp = ui.interact(prev_r, ui.scope_id().with("cue_prev"), if prev.is_some() { Sense::click() } else { Sense::hover() });
        p.rect_filled(prev_r, 2.0, if prev.is_some() && resp.hovered() { HIGHLIGHT } else { PANEL_BOTTOM });
        p.rect_stroke(prev_r, 2.0, Stroke::new(1.0, PANEL_EDGE.gamma_multiply(1.6)), egui::StrokeKind::Inside);
        let c = if prev.is_some() { INK } else { TICK };
        p.text(prev_r.center(), Align2::CENTER_CENTER, "Précédente", FontId::new(18.0, strong()), c);
        let resp = resp.hint("Scène précédente · Page précédente ou flèche gauche");
        if resp.clicked() {
            actions.push(Action::Run(Target::Previous));
        }

        // GO
        let resp = ui.interact(go_r, ui.scope_id().with("cue_go"), if next.is_some() { Sense::click() } else { Sense::hover() });
        match next {
            Some(k) => {
                let fill = if resp.is_pointer_button_down_on() { LED_GREEN.gamma_multiply(0.7) } else if resp.hovered() { INK } else { LED_GREEN };
                p.rect_filled(go_r, 2.0, fill);
                p.text(go_r.left_top() + vec2(18.0, 10.0), Align2::LEFT_TOP, "GO", FontId::new(40.0, strong()), CHASSIS_DEEP);
                let font = FontId::new(20.0, strong());
                let label = fit(&p, &format!("Suivante : {}  {}", k + 1, self.rack.session.snapshots[k].name), &font, go_r.width() - 36.0);
                p.text(go_r.left_bottom() + vec2(18.0, -14.0), Align2::LEFT_BOTTOM, label, font, CHASSIS_DEEP);
            }
            None => {
                p.rect_stroke(go_r, 2.0, Stroke::new(1.0, PANEL_EDGE.gamma_multiply(1.6)), egui::StrokeKind::Inside);
                p.text(go_r.center(), Align2::CENTER_CENTER, if n == 0 { "Aucune scène" } else { "Fin de la liste" }, FontId::new(20.0, strong()), INK_FAINT);
            }
        }
        let resp = resp.hint("GO : scène suivante · Espace, Page suivante ou flèche droite");
        if resp.clicked() {
            actions.push(Action::Run(Target::Next));
        }
    }

    fn stage_top(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Panel::top("stage_top")
            .exact_size(64.0)
            .frame(Frame::NONE.fill(CHASSIS_DEEP).inner_margin(Margin::symmetric(20, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("Gaudio Rack Live").font(FontId::new(15.0, egui::FontFamily::Proportional)).color(INK_FAINT));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Scène").font(FontId::new(26.0, strong())).color(INK));
                    ui.add_space(24.0);
                    let running = self.rack.engine.running.clone();
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    widgets::led(ui.painter(), rect.center(), 6.0, if running.is_some() { LED_GREEN } else { LED_RED }, true);
                    match &running {
                        Some(n) => {
                            ui.label(RichText::new(format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ",")).size(18.0).color(INK));
                            let cpu = engine::cpu_load(&self.rack.engine.meters).clamp(0.0, 1.0);
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(format!("CPU {} %", (cpu * 100.0).round() as i32))
                                    .size(18.0)
                                    .color(if cpu > 0.8 { LED_RED } else if cpu > 0.5 { LED_AMBER } else { INK_DIM }),
                            );
                            let m = &self.rack.engine.meters;
                            let cuts = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
                            if cuts > 0 {
                                ui.add_space(12.0);
                                ui.label(RichText::new(format!("{cuts} coupure{}", if cuts > 1 { "s" } else { "" })).size(18.0).color(LED_AMBER));
                            }
                        }
                        None => {
                            ui.label(RichText::new("Audio arrêté").size(18.0).color(LED_RED));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.stage_locked {
                            self.unlock_button(ui);
                            ui.add_space(8.0);
                            ui.label(RichText::new("Verrouillé").size(18.0).color(LAMP));
                        } else {
                            if widgets::hw_button(ui, "Réglages  ·  Échap", None).hint("Revenir au mode réglages (F11 ou Échap)").clicked() {
                                self.set_stage(ctx, false);
                            }
                            if widgets::hw_button(ui, "Verrouiller", None)
                                .hint("Bloque Échap, F11 et la fermeture de la fenêtre pendant le concert. Les scènes, GO et la coupure restent actifs.")
                                .clicked()
                            {
                                self.stage_locked = true;
                                self.rack.info("Mode scène verrouillé");
                            }
                        }
                    });
                });
            });
    }

    /// Bouton à maintenir 1,5 s : on ne sort pas du mode verrouillé par un clic malheureux.
    fn unlock_button(&mut self, ui: &mut egui::Ui) {
        const HOLD: f32 = 1.5;
        let text = "Maintenir pour déverrouiller";
        let (r, resp) = ui.allocate_exact_size(vec2(widgets::hw_button_width(ui, text) + 10.0, 32.0), Sense::click_and_drag());
        let held = resp.is_pointer_button_down_on();
        let frac = if held {
            let t0 = *self.unlock_since.get_or_insert_with(std::time::Instant::now);
            ui.ctx().request_repaint();
            (t0.elapsed().as_secs_f32() / HOLD).min(1.0)
        } else {
            self.unlock_since = None;
            0.0
        };
        let p = ui.painter();
        p.rect_filled(r, 2.0, PANEL_BOTTOM);
        if frac > 0.0 {
            p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * frac, r.height())), 2.0, LAMP);
        }
        p.rect_stroke(r, 2.0, Stroke::new(1.0, LAMP), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(13.0, strong()), if frac > 0.5 { CHASSIS_DEEP } else { INK });
        if frac >= 1.0 {
            self.stage_locked = false;
            self.unlock_since = None;
            self.rack.info("Mode scène déverrouillé");
        }
    }

    /// Les chaînes en une ligne : chaque rack (sa couleur, allumé ou non), puis ses plugins,
    /// allumés s'ils traitent le son.
    fn stage_chain(&mut self, ui: &mut egui::Ui) {
        let several = self.rack.chains.len() > 1;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            if self.rack.all_plugins().next().is_none() && !several {
                ui.label(RichText::new("Aucun plugin dans la chaîne").size(17.0).color(INK_FAINT));
            }
            for (ch, cfg) in self.rack.chains.iter().zip(&self.rack.session.racks) {
                let rack_live = cfg.on && !cfg.mute;
                if several {
                    let font = FontId::new(17.0, strong());
                    let color = rack_color(cfg.color);
                    let state = if !cfg.on { "  éteint" } else if cfg.mute { "  coupé" } else { "" };
                    let text = format!("{}{state}", cfg.name);
                    let w = ui.painter().layout_no_wrap(text.clone(), font.clone(), INK).size().x + 30.0;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(r, 2.0, if rack_live { color.gamma_multiply(0.22) } else { PANEL_BOTTOM });
                    p.rect_filled(Rect::from_min_size(r.min, vec2(6.0, r.height())), 1.0, if rack_live { color } else { TICK });
                    p.text(pos2(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, text, font, if rack_live { INK } else { INK_FAINT });
                    resp.hint(if !cfg.on { "Rack éteint : sa chaîne est contournée" } else if cfg.mute { "Rack coupé" } else { "Rack actif" });
                }
                for (i, plug) in ch.plugins.iter().enumerate() {
                    let bypass = plug.flags.bypass.load(Ordering::Relaxed) || !cfg.on;
                    let faulted = plug.flags.faulted.load(Ordering::Relaxed);
                    let (led, ink) = if faulted {
                        (LED_RED, INK)
                    } else if bypass {
                        (TICK, INK_FAINT)
                    } else {
                        (LED_GREEN, INK)
                    };
                    let text = format!("{}  {}", i + 1, plug.entry.name);
                    let font = FontId::new(17.0, strong());
                    let w = ui.painter().layout_no_wrap(text.clone(), font.clone(), ink).size().x + 46.0;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_stroke(r, 2.0, Stroke::new(1.0, PANEL_EDGE.gamma_multiply(1.6)), egui::StrokeKind::Inside);
                    widgets::led(p, pos2(r.left() + 18.0, r.center().y), 5.0, led, !bypass || faulted);
                    p.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, text, font, ink);
                    resp.hint(if faulted {
                        "En défaut : le plugin a été isolé"
                    } else if bypass {
                        "Contourné"
                    } else {
                        "Actif"
                    });
                }
                if several {
                    ui.add_space(14.0);
                }
            }
        });
    }
    /// Grille 3 × 3 des scènes, numéros comme sur le clavier.
    fn stage_scenes(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.available_rect_before_wrap();
        let n = self.rack.session.snapshots.len();
        if n == 0 {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "Aucune scène",
                FontId::new(22.0, strong()),
                INK_FAINT,
            );
            return;
        }
        let active = self.rack.session.active_snapshot;
        let gap = 12.0;
        // Plus de 9 scènes : la grille montre la page de la scène en cours.
        let start = active.unwrap_or(0).min(n.saturating_sub(1)) / 9 * 9;
        // Trois colonnes fixes (chaque scène garde sa place) ; seulement les rangées utiles.
        let cols = 3usize;
        let rows = (n - start).min(9).div_ceil(cols).max(1);
        let tw = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = ((area.height() - gap * (rows as f32 - 1.0)) / rows as f32).min(220.0);
        for slot in 0..rows * cols {
            let k = start + slot;
            let (cx, cy) = (slot % cols, slot / cols);
            let r = Rect::from_min_size(pos2(area.left() + cx as f32 * (tw + gap), area.top() + cy as f32 * (th + gap)), vec2(tw, th));
            let resp = ui.interact(r, ui.scope_id().with(("stage_scene", k)), if k < n { Sense::click() } else { Sense::hover() });
            let p = ui.painter();
            if k >= n {
                p.rect_stroke(r, 2.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
                p.text(r.left_top() + vec2(18.0, 14.0), Align2::LEFT_TOP, (k + 1).to_string(), FontId::monospace(22.0), TICK);
                continue;
            }
            let lit = active == Some(k);
            let fill = if lit { LAMP } else if resp.hovered() { HIGHLIGHT } else { PANEL_BOTTOM };
            p.rect_filled(r, 2.0, fill);
            if !lit {
                p.rect_stroke(r, 2.0, Stroke::new(1.0, PANEL_EDGE.gamma_multiply(1.6)), egui::StrokeKind::Inside);
            }
            let (num_c, name_c) = if lit { (CHASSIS_DEEP, CHASSIS_DEEP) } else { (LAMP, INK) };
            p.text(r.left_top() + vec2(18.0, 14.0), Align2::LEFT_TOP, (k + 1).to_string(), FontId::monospace(22.0), num_c);
            // Nom : grand, raccourci s'il dépasse la tuile ; la note en petit, si la place le permet.
            let size = (th * 0.22).clamp(20.0, 40.0);
            let font = FontId::new(size, strong());
            let max_w = r.width() - 36.0;
            let snap = &self.rack.session.snapshots[k];
            p.text(r.left_bottom() + vec2(18.0, -16.0), Align2::LEFT_BOTTOM, fit(p, &snap.name, &font, max_w), font, name_c);
            let note = snap.note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            if !note.is_empty() && th >= 110.0 {
                let nf = FontId::new(15.0, egui::FontFamily::Proportional);
                let nc = if lit { CHASSIS_DEEP.gamma_multiply(0.8) } else { INK_DIM };
                p.text(r.left_top() + vec2(18.0, 46.0), Align2::LEFT_TOP, fit(p, note, &nf, max_w), nf, nc);
            }
            if resp.clicked() {
                actions.push(Action::SnapRecall(k));
            }
        }
    }

    /// Colonne de droite : gros vu-mètres entrée / sortie et le bouton de coupure.
    fn stage_meters(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("stage_meters")
            .exact_size(300.0)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin::same(20)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect().expand(20.0);
                ui.painter().line_segment([full.left_top(), full.left_bottom()], Stroke::new(1.0, PANEL_EDGE));
                let area = ui.available_rect_before_wrap();
                let button_h = 84.0;
                let meters = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - button_h - 16.0));
                let col_w = meters.width() / 2.0;
                let p = ui.painter().clone();
                for (k, title) in ["Entrée", "Sortie"].iter().enumerate() {
                    let x0 = meters.left() + k as f32 * col_w;
                    p.text(pos2(x0 + col_w / 2.0, meters.top() + 10.0), Align2::CENTER_CENTER, *title, FontId::new(17.0, strong()), INK);
                    let (l, r) = if k == 0 { (0, 1) } else { (2, 3) };
                    let top = meters.top() + 52.0;
                    let bottom = meters.bottom() - 40.0;
                    let mw = 26.0;
                    let lx = x0 + col_w / 2.0 - mw - 3.0;
                    for (idx, x) in [(l, lx), (r, lx + mw + 6.0)] {
                        let mr = Rect::from_min_max(pos2(x, top), pos2(x + mw, bottom));
                        widgets::led(&p, pos2(mr.center().x, meters.top() + 34.0), 5.0, LED_RED, self.meter_states[idx].clip);
                        widgets::ladder(&p, mr, &self.meter_states[idx]);
                    }
                    let hold = self.meter_states[l].hold.max(self.meter_states[r].hold);
                    let hold_c = if hold > -3.0 { LED_RED } else if hold > -12.0 { LED_AMBER } else { INK_DIM };
                    let txt = if hold <= -99.0 { "−∞".to_string() } else { format!("{:+.1}", hold).replace('-', "−").replace('.', ",") };
                    p.text(pos2(x0 + col_w / 2.0, meters.bottom() - 14.0), Align2::CENTER_CENTER, txt, FontId::monospace(18.0), hold_c);
                }
                // Clic sur la colonne : efface les témoins de saturation.
                if ui.interact(meters, ui.scope_id().with("stage_clip"), Sense::click()).hint("Clic : effacer les témoins de saturation").clicked() {
                    for m in self.meter_states.iter_mut() {
                        m.clip = false;
                    }
                }
                let br = Rect::from_min_max(pos2(area.left(), area.bottom() - button_h), area.max);
                let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
                let resp = ui.interact(br, ui.scope_id().with("stage_mute"), Sense::click());
                let fill = if muted { LED_RED } else if resp.hovered() { INK } else { PANEL_BOTTOM };
                p.rect_filled(br, 2.0, fill);
                if !muted && !resp.hovered() {
                    p.rect_stroke(br, 2.0, Stroke::new(1.5, LED_RED), egui::StrokeKind::Inside);
                }
                let (label, c) = if muted { ("SORTIE COUPÉE", CHASSIS_DEEP) } else { ("Couper la sortie", if resp.hovered() { CHASSIS_DEEP } else { INK }) };
                p.text(br.center(), Align2::CENTER_CENTER, label, FontId::new(22.0, strong()), c);
                if resp.hint(if muted { "Clic : rétablir le son" } else { "Coupe immédiatement tout le son de sortie" }).clicked() {
                    self.rack.engine.controls.mute.store(!muted, Ordering::Relaxed);
                }
            });
    }
}
