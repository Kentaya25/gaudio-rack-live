//! Page Show (direction Régie) : le conducteur des scènes à gauche, la scène en cours et
//! ce qui va changer au GO au centre, les racks en accès direct à droite.
//! C'est aussi l'écran du mode scène (F11, plein écran, verrouillable).

use std::sync::atomic::Ordering;
use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::regie::{cap, hbar, short_trigger, small_button};
use super::{Action, App};
use crate::control::{self, Target};
use crate::session::Scope;
use crate::ui::theme::*;
use crate::ui::widgets::{Hint, MeterState};

/// Un changement que GO va faire sur un plugin.
struct Change {
    color: Color32,
    plugin: String,
    rack: String,
    what: &'static str,
    led: Option<Color32>,
}

/// Durée lisible : « 01:42 », « 1:02:05 ».
fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

/// Bouton plat à coins ronds, dessiné à la main.
fn flat_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, font: FontId, fill: Color32, ink: Color32, outline: bool) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let fill = if resp.hovered() && fill == Color32::TRANSPARENT { HIGHLIGHT } else if resp.hovered() { fill.gamma_multiply(0.88) } else { fill };
    p.rect_filled(r, 8.0, fill);
    if outline {
        p.rect_stroke(r, 8.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
    }
    p.text(r.center(), Align2::CENTER_CENTER, text, font, ink);
    resp
}

impl App {
    /// Ce que GO va changer en passant à la scène `next`, et les plugins protégés.
    fn go_changes(&self, next: usize) -> (Vec<Change>, Vec<String>) {
        let s = &self.rack.session;
        let Some(snap) = s.snapshots.get(next) else { return (Vec::new(), Vec::new()) };
        let active = s.active_snapshot.and_then(|a| s.snapshots.get(a));
        let (mut out, mut safe) = (Vec::new(), Vec::new());
        for e in &snap.entries {
            if e.scope == Scope::Ignore {
                continue;
            }
            let Some((k, i)) = self.rack.locate(e.uid) else { continue };
            let plug = &self.rack.chains[k].plugins[i];
            let cfg = &s.racks[k];
            if s.recall_safe.contains(&e.uid) {
                safe.push(format!("{} ({})", plug.entry.name, cfg.name));
                continue;
            }
            let now_bypass = plug.flags.bypass.load(Ordering::Relaxed);
            let (what, led) = if e.bypass != now_bypass {
                if e.bypass {
                    ("contourné", Some(EDGE_STRONG))
                } else {
                    ("rallumé", Some(LED_GREEN))
                }
            } else if e.scope == Scope::Full
                && active.and_then(|a| a.entries.iter().find(|x| x.uid == e.uid)).is_some_and(|a| a.comp != e.comp || a.ctrl != e.ctrl)
            {
                ("réglages", Some(ACCENT))
            } else {
                continue;
            };
            out.push(Change { color: rack_color(cfg.color), plugin: plug.entry.name.clone(), rack: cfg.name.clone(), what, led });
        }
        safe.dedup();
        (out, safe)
    }

    pub(super) fn show_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink2(vec2(18.0, 16.0));
        let w = inner.width();
        let left_w = if w < 1000.0 { 250.0 } else if w < 1300.0 { 300.0 } else { 360.0 };
        let right_w = if w < 1180.0 { 0.0 } else if w < 1450.0 { 270.0 } else { 320.0 };
        let gap = 16.0;
        let left = Rect::from_min_size(inner.min, vec2(left_w, inner.height()));
        let right = Rect::from_min_max(pos2(inner.right() - right_w, inner.top()), inner.max);
        let main = Rect::from_min_max(pos2(left.right() + gap, inner.top()), pos2(if right_w > 0.0 { right.left() - gap } else { inner.right() }, inner.bottom()));

        // Temps passé dans la scène en cours.
        let active = self.rack.session.active_snapshot.filter(|a| *a < self.rack.session.snapshots.len());
        if self.scene_since.map(|(k, _)| k) != Some(active) {
            self.scene_since = Some((active, Instant::now()));
        }

        self.rundown(ui, left, actions);
        self.cue(ui, main, actions);
        if right_w > 0.0 {
            self.direct_racks(ui, right, actions);
        }
    }

    /// Conducteur : toutes les scènes, dans l'ordre du concert.
    fn rundown(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        cap(&p, r.left_top() + vec2(2.0, 8.0), Align2::LEFT_CENTER, &format!("Conducteur · {n} scène{}", if n > 1 { "s" } else { "" }));
        if self.stage {
            p.text(r.right_top() + vec2(-2.0, 8.0), Align2::RIGHT_CENTER, "1 à 9 : rappel direct", FontId::new(11.0, egui::FontFamily::Proportional), INK_FAINT);
        } else {
            let br = Rect::from_min_max(pos2(r.right() - 118.0, r.top() - 3.0), pos2(r.right(), r.top() + 19.0));
            if small_button(ui, br, egui::Id::unique("show_full"), "Plein écran · F11", None)
                .hint("Mode scène : cette page en plein écran, verrouillable pendant le concert")
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.set_stage(&ctx, true);
            }
        }
        let add_h = 44.0;
        let list = Rect::from_min_max(r.left_top() + vec2(0.0, 24.0), pos2(r.right(), r.bottom() - add_h - 10.0));
        let row_h = 66.0;
        let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt("show_rundown").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for i in 0..n {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let s = self.rack.session.snapshots[i].clone();
                let lit = active == Some(i);
                let is_next = next == Some(i);
                let past = active.is_some_and(|a| i < a);
                let pp = ui.painter();
                let (bg, border) = if lit {
                    (SELECT_BG, ACCENT)
                } else if resp.hovered() {
                    (PANEL_TOP, EDGE_STRONG)
                } else {
                    (PANEL_BOTTOM, if is_next { EDGE_STRONG } else { PANEL_EDGE })
                };
                pp.rect_filled(row, 10.0, bg);
                pp.rect_stroke(row, 10.0, Stroke::new(if lit { 1.5 } else { 1.0 }, border), egui::StrokeKind::Inside);
                if is_next {
                    pp.rect_filled(Rect::from_min_size(row.min + vec2(0.0, 14.0), vec2(3.0, row_h - 28.0)), 2.0, LED_GREEN);
                }
                let num_c = if lit { ACCENT_INK } else if past { INK_FAINT } else { INK_DIM };
                pp.text(pos2(row.left() + 16.0, row.center().y), Align2::LEFT_CENTER, (i + 1).to_string(), FontId::monospace(20.0), num_c);
                let trig = control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(i)).map(short_trigger);
                let tw = trig.as_ref().map_or(0.0, |t| pp.layout_no_wrap(t.clone(), FontId::monospace(11.0), INK).size().x + 12.0);
                let tx = row.left() + 52.0;
                let maxw = row.right() - tx - 12.0 - tw;
                let note = s.note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
                let nf = FontId::new(18.0, strong());
                let name_ink = if lit { INK } else if past { INK_DIM } else { INK };
                if let Some((ri, text)) = &mut self.renaming {
                    if *ri == i {
                        let er = Rect::from_min_max(pos2(tx - 4.0, row.center().y - 15.0), pos2(row.right() - 12.0, row.center().y + 15.0));
                        let te = ui.put(er, egui::TextEdit::singleline(text).font(FontId::new(17.0, strong())));
                        if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                            let t = text.trim().to_string();
                            if !t.is_empty() {
                                self.rack.session.snapshots[i].name = t;
                                self.rack.mark_dirty();
                            }
                            self.renaming = None;
                        } else {
                            te.request_focus();
                        }
                        continue;
                    }
                }
                if note.is_empty() {
                    pp.text(pos2(tx, row.center().y), Align2::LEFT_CENTER, fit(pp, &s.name, &nf, maxw), nf, name_ink);
                } else {
                    pp.text(pos2(tx, row.center().y - 9.0), Align2::LEFT_CENTER, fit(pp, &s.name, &nf, maxw), nf, name_ink);
                    let sf = FontId::new(12.0, egui::FontFamily::Proportional);
                    pp.text(pos2(tx, row.center().y + 13.0), Align2::LEFT_CENTER, fit(pp, &note, &sf, maxw), sf, INK_DIM);
                }
                if let Some(t) = trig {
                    pp.text(pos2(row.right() - 12.0, row.center().y), Align2::RIGHT_CENTER, t, FontId::monospace(11.0), INK_DIM);
                }
                let resp = resp.hint("Clic : rappeler · double-clic : renommer · clic droit : modifier, MIDI, déplacer, supprimer");
                if resp.clicked() {
                    actions.push(Action::SnapRecall(i));
                }
                if resp.double_clicked() {
                    self.renaming = Some((i, s.name.clone()));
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
                        self.renaming = Some((i, s.name.clone()));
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
                    if ui.add_enabled(i > 0, egui::Button::new("Monter")).clicked() {
                        actions.push(Action::SnapMove(i, i - 1));
                        ui.close();
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("Descendre")).clicked() {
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
                ui.add_space(8.0);
                ui.label(RichText::new("Aucune scène pour l'instant.").size(14.0).color(INK_DIM));
                ui.label(
                    RichText::new("Règle tes racks, puis « Capturer une scène » : elle se rappellera d'un geste (clic, touche, GO ou MIDI).")
                        .size(12.5)
                        .color(INK_FAINT),
                );
            }
        });

        // Capturer.
        let ar = Rect::from_min_max(pos2(r.left(), r.bottom() - add_h), r.max);
        let resp = ui.interact(ar, egui::Id::unique("show_capture"), Sense::click());
        if resp.hovered() {
            p.rect_filled(ar, 10.0, PANEL_BOTTOM);
        }
        p.add(egui::Shape::dashed_line(
            &[ar.left_top(), ar.right_top(), ar.right_bottom(), ar.left_bottom(), ar.left_top()],
            Stroke::new(1.0, if resp.hovered() { INK_DIM } else { TICK }),
            6.0,
            5.0,
        ));
        p.text(ar.center(), Align2::CENTER_CENTER, "+ Capturer une scène", FontId::new(14.0, strong()), if resp.hovered() { INK } else { INK_DIM });
        if resp.hint("Nouvelle scène avec les réglages actuels de tous les racks").clicked() {
            actions.push(Action::SnapNew);
        }
    }

    /// Centre : scène en cours, ce qui change au GO, Précédente et GO.
    fn cue(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        let prev = control::previous_scene(active, n);
        let big = r.height() > 640.0;

        // En cours.
        let cur_h = if big { 190.0 } else { 150.0 };
        let cur = Rect::from_min_size(r.min, vec2(r.width(), cur_h));
        p.rect_filled(cur, 14.0, Color32::from_rgb(0x0D, 0x15, 0x30));
        p.rect_stroke(cur, 14.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
        let x = cur.left() + 26.0;
        let head = match active {
            Some(k) => format!("EN COURS · {} / {n}", k + 1),
            None => "EN COURS".into(),
        };
        p.text(pos2(x, cur.top() + 28.0), Align2::LEFT_CENTER, head, FontId::new(14.0, strong()), ACCENT_INK);
        if let Some((_, t0)) = self.scene_since {
            if active.is_some() {
                p.text(
                    pos2(cur.right() - 26.0, cur.top() + 28.0),
                    Align2::RIGHT_CENTER,
                    format!("depuis {}", clock(t0.elapsed().as_secs())),
                    FontId::monospace(15.0),
                    INK_DIM,
                );
            }
        }
        match active {
            Some(k) => {
                let s = &self.rack.session.snapshots[k];
                let size = if big { 64.0 } else { 46.0 };
                let f = FontId::new(size, strong());
                p.text(pos2(x - 2.0, cur.top() + 50.0), Align2::LEFT_TOP, fit(&p, &s.name, &f, cur.width() - 52.0), f, INK);
                let note = s.note.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
                let nf = FontId::new(if big { 21.0 } else { 17.0 }, egui::FontFamily::Proportional);
                let nr = Rect::from_min_max(pos2(x, cur.bottom() - 40.0), pos2(cur.right() - 26.0, cur.bottom() - 12.0));
                let resp = ui.interact(nr, egui::Id::unique("show_note"), Sense::click());
                if note.is_empty() {
                    p.text(nr.left_center(), Align2::LEFT_CENTER, "+ ajouter un pense-bête", nf, if resp.hovered() { INK_DIM } else { INK_FAINT });
                } else {
                    p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &note, &nf, nr.width()), nf, if resp.hovered() { INK } else { Color32::from_rgb(0xE3, 0xE5, 0xE8) });
                }
                if resp.hint("Pense-bête de la scène · clic : le modifier").clicked() {
                    actions.push(Action::EditScene(k));
                }
            }
            None => {
                let f = FontId::new(if big { 40.0 } else { 32.0 }, strong());
                p.text(pos2(x, cur.top() + 58.0), Align2::LEFT_TOP, "Aucune scène rappelée", f, INK_DIM);
                let hint = if n > 0 { "GO rappelle la scène 1." } else { "Capture une scène à gauche pour commencer." };
                p.text(pos2(x, cur.bottom() - 26.0), Align2::LEFT_CENTER, hint, FontId::new(17.0, egui::FontFamily::Proportional), INK_FAINT);
            }
        }

        // Boutons du bas.
        let btn_h = if big { 140.0 } else { 108.0 };
        let bottom = Rect::from_min_max(pos2(r.left(), r.bottom() - btn_h), r.max);
        // Suivante et ce qui change.
        let nx = Rect::from_min_max(pos2(r.left(), cur.bottom() + 14.0), pos2(r.right(), bottom.top() - 14.0));
        p.rect_filled(nx, 14.0, Color32::from_rgb(0x11, 0x11, 0x13));
        p.rect_stroke(nx, 14.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        let x = nx.left() + 22.0;
        match next {
            Some(k) => {
                let s = &self.rack.session.snapshots[k];
                p.text(pos2(x, nx.top() + 32.0), Align2::LEFT_CENTER, format!("SUIVANTE · {}", k + 1), FontId::new(14.0, strong()), INK_DIM);
                let lw = p.layout_no_wrap(format!("SUIVANTE · {}", k + 1), FontId::new(14.0, strong()), INK).size().x;
                let tf = FontId::new(if big { 32.0 } else { 26.0 }, strong());
                p.text(pos2(x + lw + 14.0, nx.top() + 32.0), Align2::LEFT_CENTER, fit(&p, &s.name, &tf, nx.width() - lw - 60.0), tf, INK);
                let (changes, safe) = self.go_changes(k);
                let top = nx.top() + 62.0;
                let foot = if safe.is_empty() { 0.0 } else { 30.0 };
                if changes.is_empty() {
                    p.text(pos2(x, top + 10.0), Align2::LEFT_CENTER, "Au GO, aucun plugin ne change d'état.", FontId::new(16.0, egui::FontFamily::Proportional), INK_DIM);
                } else {
                    p.text(pos2(x, top + 6.0), Align2::LEFT_CENTER, "Ce qui va changer au GO :", FontId::new(15.0, egui::FontFamily::Proportional), INK_DIM);
                    let cols = if nx.width() > 560.0 { 2 } else { 1 };
                    let cw = (nx.width() - 44.0 - 8.0 * (cols as f32 - 1.0)) / cols as f32;
                    let ch = 42.0;
                    let room = ((nx.bottom() - foot - 14.0 - (top + 22.0)) / (ch + 8.0)).floor().max(1.0) as usize * cols;
                    let shown = if changes.len() > room { room - 1 } else { changes.len() };
                    for (j, c) in changes.iter().take(shown).enumerate() {
                        let cr = Rect::from_min_size(pos2(x + (j % cols) as f32 * (cw + 8.0), top + 22.0 + (j / cols) as f32 * (ch + 8.0)), vec2(cw, ch));
                        p.rect_filled(cr, 8.0, Color32::from_rgb(0x18, 0x18, 0x1B));
                        p.rect_filled(Rect::from_center_size(pos2(cr.left() + 14.0, cr.center().y), vec2(5.0, 24.0)), 3.0, c.color);
                        let wf = FontId::new(13.0, egui::FontFamily::Proportional);
                        let ww = p.layout_no_wrap(c.what.to_string(), wf.clone(), INK).size().x;
                        p.text(pos2(cr.right() - 12.0, cr.center().y), Align2::RIGHT_CENTER, c.what, wf, INK_DIM);
                        if let Some(l) = c.led {
                            p.circle_filled(pos2(cr.right() - 22.0 - ww, cr.center().y), 4.5, l);
                        }
                        let pf = FontId::new(15.0, strong());
                        let label = format!("{} · {}", c.plugin, c.rack);
                        p.text(pos2(cr.left() + 26.0, cr.center().y), Align2::LEFT_CENTER, fit(&p, &label, &pf, cr.width() - 60.0 - ww), pf, INK);
                    }
                    if shown < changes.len() {
                        let j = shown;
                        let cr = Rect::from_min_size(pos2(x + (j % cols) as f32 * (cw + 8.0), top + 22.0 + (j / cols) as f32 * (ch + 8.0)), vec2(cw, ch));
                        p.text(pos2(cr.left() + 12.0, cr.center().y), Align2::LEFT_CENTER, format!("et {} autre{}…", changes.len() - shown, if changes.len() - shown > 1 { "s" } else { "" }), FontId::new(14.0, egui::FontFamily::Proportional), INK_DIM);
                    }
                }
                if !safe.is_empty() {
                    let sf = FontId::new(13.0, egui::FontFamily::Proportional);
                    let txt = format!("{} protégé{} : aucune scène n'y touche.", safe.join(", "), if safe.len() > 1 { "s" } else { "" });
                    p.text(pos2(x, nx.bottom() - 20.0), Align2::LEFT_CENTER, fit(&p, &txt, &sf, nx.width() - 44.0), sf, INK_DIM);
                }
            }
            None => {
                let msg = if n == 0 { "Pas encore de scène." } else { "Fin du conducteur : pas de scène suivante." };
                p.text(pos2(x, nx.top() + 32.0), Align2::LEFT_CENTER, msg, FontId::new(18.0, strong()), INK_DIM);
            }
        }

        // Précédente.
        let pw = (bottom.width() * 0.3).clamp(170.0, 260.0);
        let pr = Rect::from_min_size(bottom.min, vec2(pw, bottom.height()));
        let resp = ui.interact(pr, egui::Id::unique("show_prev"), if prev.is_some() { Sense::click() } else { Sense::hover() });
        p.rect_filled(pr, 14.0, if prev.is_some() && resp.hovered() { HIGHLIGHT } else { Color32::from_rgb(0x11, 0x11, 0x13) });
        p.rect_stroke(pr, 14.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
        p.text(pr.left_top() + vec2(20.0, 20.0), Align2::LEFT_TOP, "‹ Précédente", FontId::new(14.0, egui::FontFamily::Proportional), if prev.is_some() { INK_DIM } else { TICK });
        if let Some(k) = prev {
            let f = FontId::new(22.0, strong());
            p.text(pr.left_bottom() + vec2(20.0, -20.0), Align2::LEFT_BOTTOM, fit(&p, &self.rack.session.snapshots[k].name, &f, pw - 40.0), f, INK);
        }
        if resp.hint("Scène précédente · Page précédente").clicked() {
            actions.push(Action::Run(Target::Previous));
        }

        // GO.
        let gr = Rect::from_min_max(pos2(pr.right() + 14.0, bottom.top()), bottom.max);
        let resp = ui.interact(gr, egui::Id::unique("show_go"), if next.is_some() { Sense::click() } else { Sense::hover() });
        let dark = Color32::from_rgb(0x04, 0x12, 0x0A);
        if let Some(k) = next {
            let fill = if resp.is_pointer_button_down_on() { LED_GREEN.gamma_multiply(0.75) } else if resp.hovered() { Color32::from_rgb(0x4A, 0xE5, 0x7C) } else { LED_GREEN };
            p.rect_filled(gr, 14.0, fill);
            let mut keys = "Espace ou Page suivante".to_string();
            if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Next) {
                keys += &format!(" · MIDI {}", short_trigger(t));
            }
            let gf = FontId::new(if big { 64.0 } else { 48.0 }, strong());
            let gw = p.layout_no_wrap("GO".into(), gf.clone(), INK).size().x;
            p.text(pos2(gr.right() - 30.0, gr.center().y), Align2::RIGHT_CENTER, "GO", gf, dark);
            let tx = gr.left() + 28.0;
            let tw = gr.width() - gw - 80.0;
            let kf = FontId::new(14.0, strong());
            p.text(pos2(tx, gr.center().y - 18.0), Align2::LEFT_CENTER, fit(&p, &keys, &kf, tw), kf, dark.gamma_multiply(0.85));
            let nf = FontId::new(if big { 26.0 } else { 22.0 }, strong());
            p.text(pos2(tx, gr.center().y + 14.0), Align2::LEFT_CENTER, fit(&p, &format!("› {}", self.rack.session.snapshots[k].name), &nf, tw), nf, dark);
        } else {
            p.rect_stroke(gr, 14.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
            p.text(gr.center(), Align2::CENTER_CENTER, if n == 0 { "Aucune scène" } else { "Fin du conducteur" }, FontId::new(22.0, strong()), INK_FAINT);
        }
        if resp.hint("GO : scène suivante · Espace ou Page suivante").clicked() {
            actions.push(Action::Run(Target::Next));
        }
    }

    /// Droite : chaque rack avec son niveau et un gros M, puis Couper tout.
    fn direct_racks(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        cap(&p, r.left_top() + vec2(2.0, 8.0), Align2::LEFT_CENTER, "Racks · accès direct");
        let cut_h = 72.0;
        let list = Rect::from_min_max(r.left_top() + vec2(0.0, 24.0), pos2(r.right(), r.bottom() - cut_h - 12.0));
        let n = self.rack.chains.len();
        let row_h = ((list.height() - 8.0 * (n as f32 - 1.0).max(0.0)) / n.max(1) as f32).clamp(64.0, 92.0);
        let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt("show_racks").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for k in 0..n {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                let cfg = &self.rack.session.racks[k];
                let id = self.rack.chains[k].id;
                let (on, mute, solo) = (cfg.on, cfg.mute, cfg.solo);
                let name = cfg.name.clone();
                let color = rack_color(cfg.color);
                let pp = ui.painter().clone();
                let dim = !on;
                pp.rect_filled(row, 12.0, Color32::from_rgb(0x11, 0x11, 0x13));
                pp.rect_stroke(row, 12.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
                pp.rect_filled(
                    Rect::from_min_size(row.min, vec2(7.0, row.height())),
                    egui::CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 },
                    if dim { color.gamma_multiply(0.35) } else { color },
                );
                let mb = Rect::from_min_size(pos2(row.right() - 64.0, row.center().y - 26.0), vec2(54.0, 52.0));
                let x0 = row.left() + 20.0;
                let tw = mb.left() - 12.0 - x0;
                let nf = FontId::new(17.0, strong());
                pp.text(pos2(x0, row.center().y - 18.0), Align2::LEFT_CENTER, fit(&pp, &name, &nf, tw), nf, if dim { INK_DIM } else { INK });
                let m = self.rack_meters.entry(id).or_default();
                let mut st = MeterState::default();
                st.level = m[2].level.max(m[3].level);
                st.hold = m[2].hold.max(m[3].hold);
                hbar(&pp, Rect::from_min_size(pos2(x0, row.center().y - 3.0), vec2(tw, 7.0)), &st);
                let plugs = self.rack.chains[k].plugins.len();
                let state = if !on {
                    "éteint : son sans traitement".to_string()
                } else if mute {
                    "coupé".to_string()
                } else if solo {
                    "en solo".to_string()
                } else {
                    format!("actif · {plugs} plugin{}", if plugs > 1 { "s" } else { "" })
                };
                pp.text(pos2(x0, row.center().y + 18.0), Align2::LEFT_CENTER, state, FontId::new(12.0, egui::FontFamily::Proportional), if mute { RED_INK } else { INK_DIM });
                let resp = flat_button(
                    ui,
                    mb,
                    egui::Id::unique(("show_m", id)),
                    "M",
                    FontId::new(18.0, strong()),
                    if mute { LED_RED } else { WELL },
                    if mute { Color32::WHITE } else { INK },
                    false,
                );
                if resp.hint(if mute { "Rack coupé · clic : rétablir" } else { "Couper ce rack" }).clicked() {
                    actions.push(Action::RackMute(k, !mute));
                }
            }
        });

        // Couper tout.
        let br = Rect::from_min_max(pos2(r.left(), r.bottom() - cut_h), r.max);
        let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
        let resp = ui.interact(br, egui::Id::unique("show_cut_all"), Sense::click());
        if muted {
            p.rect_filled(br, 12.0, if resp.hovered() { LED_RED.gamma_multiply(0.88) } else { LED_RED });
            p.text(br.center(), Align2::CENTER_CENTER, "SORTIE COUPÉE · RÉTABLIR", FontId::new(17.0, strong()), Color32::WHITE);
        } else {
            p.rect_filled(br, 12.0, if resp.hovered() { LED_RED.gamma_multiply(0.15) } else { Color32::TRANSPARENT });
            p.rect_stroke(br, 12.0, Stroke::new(1.5, LED_RED), egui::StrokeKind::Inside);
            p.text(br.center(), Align2::CENTER_CENTER, "COUPER TOUT", FontId::new(18.0, strong()), RED_INK);
        }
        if resp.hint(if muted { "Clic : rétablir le son" } else { "Coupe immédiatement tout le son de sortie" }).clicked() {
            self.rack.engine.controls.mute.store(!muted, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn clock_reads_like_a_stopwatch() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(102), "01:42");
        assert_eq!(clock(3725), "1:02:05");
    }
}
