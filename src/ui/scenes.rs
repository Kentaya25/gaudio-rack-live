//! Page Scènes façon Universal Audio (maquette validée le 21/12) : à gauche le conducteur,
//! au centre la scène en cours, la suivante avec ce qui change au GO, puis Précédente et GO,
//! à droite les racks en accès direct et Couper tout. C'est aussi l'écran du mode scène (F11),
//! sans le menu des pages.

use std::sync::atomic::Ordering;
use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, UiBuilder};

use super::baie::{dark_button, regular, section, COL_BG, SEC_INK};
use super::console::{LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::regie::short_trigger;
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::control::{self, Target};
use crate::session::Scope;
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{self, Hint};

const CUE_H: f32 = 64.0;
const CARD_H: f32 = 73.0;
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 10.0;

/// Ce que GO fait à un plugin.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    Settings,
    Bypass,
    On,
}

/// Une ligne de « Au GO, ça change ».
struct GoLine {
    color: Color32,
    rack: String,
    plugin: String,
    change: Change,
}

/// Durée lisible : « 01:42 », « 1:02:05 ».
fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

impl App {
    pub(super) fn scenes_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, stage: bool) {
        let area = ui.max_rect();
        let w = area.width();
        let nav_w = if stage { 0.0 } else { NAV_W };
        let left_w = if w < 1400.0 { 300.0 } else { 380.0 };
        let right_w = if w < 1180.0 { 0.0 } else if w < 1400.0 { 240.0 } else { 290.0 };
        let nav = Rect::from_min_size(area.min, vec2(nav_w, area.height()));
        let left = Rect::from_min_size(pos2(nav.right(), area.top()), vec2(left_w, area.height()));
        let right = Rect::from_min_max(pos2(area.right() - right_w, area.top()), area.max);
        let center = Rect::from_min_max(pos2(left.right(), area.top()), pos2(right.left(), area.bottom()));

        // Temps passé dans la scène en cours.
        let active = self.rack.session.active_snapshot.filter(|a| *a < self.rack.session.snapshots.len());
        if self.scene_since.map(|(k, _)| k) != Some(active) {
            self.scene_since = Some((active, Instant::now()));
        }

        if !stage {
            self.ua_nav(ui, nav, actions, false);
        }
        self.sc_left(ui, left, stage, actions);
        self.sc_center(ui, center, actions);
        if right_w > 0.0 {
            self.sc_right(ui, right, actions);
        }
    }

    // -----------------------------------------------------------------------
    // Conducteur
    // -----------------------------------------------------------------------
    fn sc_left(&mut self, ui: &mut egui::Ui, r: Rect, stage: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, COL_BG);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let inner = r.shrink(12.0);
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 16.0));
        section(&p, head, "CONDUCTEUR", &format!("{n} scène{}", if n > 1 { "s" } else { "" }));

        let full_h = if stage { 0.0 } else { 32.0 + 8.0 };
        let cap_r = Rect::from_min_size(pos2(inner.left(), inner.bottom() - full_h - 40.0), vec2(inner.width(), 40.0));
        if dark_button(ui, cap_r, egui::Id::unique("sc_capture"), "+ CAPTURER UNE SCÈNE", true, 13.0)
            .hint("Nouvelle scène avec les réglages actuels de tous les racks : elle se rappelle d'un clic, d'une touche, du GO ou en MIDI")
            .clicked()
        {
            actions.push(Action::SnapNew);
        }
        if !stage {
            let fr = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 32.0), vec2(inner.width(), 32.0));
            if dark_button(ui, fr, egui::Id::unique("sc_full"), "PLEIN ÉCRAN · F11", true, 12.0)
                .hint("Mode scène : cette page en plein écran, verrouillable pendant le concert")
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.set_stage(&ctx, true);
            }
        }

        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + 8.0), pos2(inner.right(), cap_r.top() - 10.0));
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("sc_list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for i in 0..n {
                    self.sc_cue(ui, i, active, next, actions);
                }
                if n == 0 {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Aucune scène").font(regular(15.0)).color(SEC_INK));
                }
            });
        });
    }

    /// Une scène du conducteur : numéro, nom, pense-bête, commande MIDI, témoin.
    fn sc_cue(&mut self, ui: &mut egui::Ui, i: usize, active: Option<usize>, next: Option<usize>, actions: &mut Vec<Action>) {
        let n = self.rack.session.snapshots.len();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CUE_H), Sense::click());
        let s = self.rack.session.snapshots[i].clone();
        let cur = active == Some(i);
        let nxt = next == Some(i);
        let p = ui.painter().clone();
        let bg = if cur { hex(0x35383C) } else if resp.hovered() { hex(0x2A2C30) } else { hex(0x232528) };
        p.rect_filled(r, 5.0, bg);
        if cur {
            p.rect_stroke(r, 5.0, Stroke::new(2.0, ua::YELLOW), egui::StrokeKind::Inside);
        } else {
            p.rect_stroke(r, 5.0, Stroke::new(1.0, hex(0x2E3034)), egui::StrokeKind::Inside);
        }
        let cy = r.center().y;
        let nr = Rect::from_min_size(pos2(r.left() + 14.0, cy - 17.0), vec2(38.0, 34.0));
        ua::well(&p, nr, false);
        p.text(nr.center(), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::new(18.0, strong()), if cur { ua::YELLOW } else { ua::LCD });

        // Témoin : en cours (jaune), suivante (vert).
        let lx = r.right() - 40.0;
        let (lc, label) = if cur {
            (ua::YELLOW, "EN COURS")
        } else if nxt {
            (ua::GREEN, "SUIVANTE")
        } else {
            (ua::INK_S2, "")
        };
        if label.is_empty() {
            ua::led(&p, pos2(lx, cy), 5.0, lc, false);
        } else {
            ua::led(&p, pos2(lx, cy - 8.0), 5.0, lc, true);
            p.text(pos2(lx, cy + 8.0), Align2::CENTER_CENTER, label, caps(10.0), lc);
        }
        let mut right = lx - 36.0;
        if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(i)) {
            let txt = short_trigger(t).replace(' ', " · ").to_uppercase();
            let g = p.layout_no_wrap(txt.clone(), caps(11.0), ua::AMBER);
            let mr = Rect::from_min_max(pos2(right - g.size().x - 14.0, cy - 10.0), pos2(right, cy + 10.0));
            ua::well(&p, mr, false);
            p.text(mr.center(), Align2::CENTER_CENTER, txt, caps(11.0), ua::AMBER);
            right = mr.left() - 10.0;
        }

        let tx = nr.right() + 12.0;
        let maxw = (right - tx).max(20.0);
        let renaming = matches!(&self.renaming, Some((ri, _)) if *ri == i);
        if renaming {
            let er = Rect::from_min_max(pos2(tx - 4.0, cy - 14.0), pos2(right, cy + 14.0));
            let mut done = false;
            if let Some((_, text)) = &mut self.renaming {
                ui.scope_builder(UiBuilder::new().max_rect(er), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(er.width()).font(FontId::new(17.0, strong())));
                    if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                        done = true;
                    } else {
                        te.request_focus();
                    }
                });
            }
            if done {
                if let Some((_, t)) = self.renaming.take() {
                    let t = t.trim().to_string();
                    if !t.is_empty() {
                        self.rack.session.snapshots[i].name = t;
                        self.rack.mark_dirty();
                    }
                }
            }
        } else {
            let note = s.note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
            let nf = FontId::new(18.0, strong());
            if note.is_empty() {
                p.text(pos2(tx, cy), Align2::LEFT_CENTER, fit(&p, &s.name, &nf, maxw), nf, LIT);
            } else {
                p.text(pos2(tx, cy - 9.0), Align2::LEFT_CENTER, fit(&p, &s.name, &nf, maxw), nf, LIT);
                let sf = regular(13.0);
                p.text(pos2(tx, cy + 12.0), Align2::LEFT_CENTER, fit(&p, &note, &sf, maxw), sf, SEC_INK);
            }
        }

        // Pas de double-clic ici : son premier clic rappellerait la scène avant de la renommer.
        let resp = resp.hint("Clic : rappeler · clic droit : renommer, modifier, MIDI, déplacer, supprimer");
        if self.learn_spot(&resp, Target::Scene(i), actions) {
        } else if resp.clicked() && !renaming {
            actions.push(Action::SnapRecall(i));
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
            if ui.button("Modifier : ce qu'elle change, pense-bête…").clicked() {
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
            if ui.button(RichText::new("Supprimer…").color(ua::RED_INK)).clicked() {
                self.confirm_scene_delete = Some(i);
                ui.close();
            }
        });
    }

    // -----------------------------------------------------------------------
    // Centre : en cours, suivante, Précédente et GO
    // -----------------------------------------------------------------------
    fn sc_center(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let inner = r.shrink(12.0);
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        let prev = control::previous_scene(active, n);
        let big = inner.height() > 820.0;
        let disp_h = if big { 216.0 } else { 176.0 };
        let go_h = if big { 120.0 } else { 100.0 };
        let disp = Rect::from_min_size(inner.min, vec2(inner.width(), disp_h));
        let go = Rect::from_min_max(pos2(inner.left(), inner.bottom() - go_h), inner.max);
        let nx = Rect::from_min_max(pos2(inner.left(), disp.bottom() + 12.0), pos2(inner.right(), go.top() - 12.0));
        self.sc_display(ui, disp, active, n, big, actions);
        self.sc_next(ui, nx, next, n);
        self.sc_go(ui, go, prev, next, n, big, actions);
    }

    /// Afficheur de la scène en cours : grand nom, temps passé, pense-bête.
    fn sc_display(&mut self, ui: &mut egui::Ui, r: Rect, active: Option<usize>, n: usize, big: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let w = r.shrink(16.0);
        p.rect_filled(w, 6.0, ua::WELL_BG);
        // Lueur chaude en haut de l'afficheur.
        ua::vgrad(&p, Rect::from_min_max(w.min + vec2(6.0, 1.0), pos2(w.right() - 6.0, w.center().y)), &[(0.0, hex(0x17170F)), (1.0, ua::WELL_BG)]);
        p.line_segment([w.left_top() + vec2(4.0, 0.5), w.right_top() + vec2(-4.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
        p.line_segment([w.left_bottom() + vec2(4.0, 0.5), w.right_bottom() + vec2(-4.0, 0.5)], Stroke::new(1.0, Color32::from_white_alpha(20)));

        let x = w.left() + 26.0;
        let hy = w.top() + if big { 32.0 } else { 26.0 };
        let ny = w.bottom() - if big { 30.0 } else { 24.0 };
        let head = match active {
            Some(k) => format!("EN COURS · {} / {n}", k + 1),
            None => "EN COURS".into(),
        };
        p.text(pos2(x, hy), Align2::LEFT_CENTER, head, caps(14.0), ua::YELLOW);
        if let (Some(_), Some((_, t0))) = (active, self.scene_since) {
            p.text(pos2(w.right() - 26.0, hy), Align2::RIGHT_CENTER, format!("depuis {}", clock(t0.elapsed().as_secs())), FontId::new(16.0, strong()), ua::LCD);
        }
        let my = (hy + ny) / 2.0 + 2.0;
        match active {
            Some(k) => {
                let s = self.rack.session.snapshots[k].clone();
                let f = FontId::new(if big { 84.0 } else { 62.0 }, strong());
                let name = fit(&p, &s.name, &f, w.width() - 52.0);
                // Halo jaune discret autour du nom, comme un afficheur lumineux.
                let glow = Color32::from_rgba_unmultiplied(0xFF, 0xE5, 0x00, 10);
                for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0), (-1.5, -1.5), (1.5, 1.5), (-1.5, 1.5), (1.5, -1.5)] {
                    p.text(pos2(x - 2.0 + dx, my + dy), Align2::LEFT_CENTER, &name, f.clone(), glow);
                }
                p.text(pos2(x - 2.0, my), Align2::LEFT_CENTER, &name, f, hex(0xFFF6C2));

                let note = s.note.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
                let nf = regular(17.0);
                let nr = Rect::from_min_max(pos2(x, ny - 13.0), pos2(w.right() - 26.0, ny + 13.0));
                let resp = ui.interact(nr, egui::Id::unique("sc_note"), Sense::click());
                if note.is_empty() {
                    p.text(nr.left_center(), Align2::LEFT_CENTER, "+ ajouter un pense-bête", nf, if resp.hovered() { ua::LCD } else { SEC_INK });
                } else {
                    p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &note, &nf, nr.width()), nf, if resp.hovered() { ua::LCD } else { hex(0xE3E5E8) });
                }
                if resp.hint("Pense-bête de la scène · clic : le modifier").clicked() {
                    actions.push(Action::EditScene(k));
                }
            }
            None => {
                let f = FontId::new(if big { 40.0 } else { 32.0 }, strong());
                p.text(pos2(x, my), Align2::LEFT_CENTER, "Aucune scène rappelée", f, ua::INK_D2);
            }
        }
    }

    /// Ce que GO va changer en passant à la scène `next`, et les plugins protégés.
    fn go_lines(&self, next: usize) -> (Vec<GoLine>, Vec<String>) {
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
            let change = if e.bypass != now_bypass {
                if e.bypass {
                    Change::Bypass
                } else {
                    Change::On
                }
            } else if e.scope == Scope::Full
                && active.and_then(|a| a.entries.iter().find(|x| x.uid == e.uid)).is_some_and(|a| a.comp != e.comp || a.ctrl != e.ctrl)
            {
                Change::Settings
            } else {
                continue;
            };
            out.push(GoLine { color: rack_color(cfg.color), rack: cfg.name.clone(), plugin: plug.entry.name.clone(), change });
        }
        safe.dedup();
        (out, safe)
    }

    /// Scène suivante et ce qui change au GO.
    fn sc_next(&mut self, ui: &mut egui::Ui, r: Rect, next: Option<usize>, n: usize) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let x = r.left() + 16.0;
        let hy = r.top() + 30.0;
        let Some(k) = next else {
            let lr = p.text(pos2(x, hy + 3.0), Align2::LEFT_CENTER, "SUIVANTE", caps(13.0), SEC_INK);
            let msg = if n == 0 { "Pas encore de scène" } else { "Fin du conducteur" };
            p.text(pos2(lr.right() + 14.0, hy), Align2::LEFT_CENTER, msg, FontId::new(30.0, strong()), ua::INK_D2);
            return;
        };
        let lr = p.text(pos2(x, hy + 3.0), Align2::LEFT_CENTER, format!("SUIVANTE · {}", k + 1), caps(13.0), ua::GREEN);
        let tf = FontId::new(30.0, strong());
        let name = self.rack.session.snapshots[k].name.clone();
        p.text(pos2(lr.right() + 14.0, hy), Align2::LEFT_CENTER, fit(&p, &name, &tf, r.right() - 16.0 - lr.right() - 14.0), tf, ua::INK_D);

        let sr = Rect::from_min_size(pos2(x, hy + 26.0), vec2(r.width() - 32.0, 16.0));
        section(&p, sr, "AU GO, ÇA CHANGE", "");
        let (lines, safe) = self.go_lines(k);
        let foot = if safe.is_empty() { 0.0 } else { 30.0 };
        let top = sr.bottom() + 10.0;
        if lines.is_empty() {
            p.text(pos2(x + 2.0, top + 14.0), Align2::LEFT_CENTER, "Aucun plugin ne change.", regular(15.0), SEC_INK);
        } else {
            let room = (((r.bottom() - 16.0 - foot - top + ROW_GAP) / (ROW_H + ROW_GAP)).floor().max(1.0)) as usize;
            let shown = if lines.len() > room { room - 1 } else { lines.len() };
            let row_w = r.width() - 32.0;
            for (j, l) in lines.iter().take(shown).enumerate() {
                let rr = Rect::from_min_size(pos2(x, top + j as f32 * (ROW_H + ROW_GAP)), vec2(row_w, ROW_H));
                let cy = rr.center().y;
                p.rect_filled(rr, 4.0, hex(0x232528));
                p.rect_filled(Rect::from_center_size(pos2(rr.left() + 15.0, cy), vec2(6.0, 22.0)), 2.0, l.color);
                let rf = FontId::new(14.0, strong());
                p.text(pos2(rr.left() + 30.0, cy), Align2::LEFT_CENTER, fit(&p, &l.rack, &rf, 124.0), rf, ua::INK_D);
                let (word, lit) = match l.change {
                    Change::Settings => ("RÉGLAGES", true),
                    Change::Bypass => ("CONTOURNÉ", false),
                    Change::On => ("ALLUMÉ", true),
                };
                let col = if lit { ua::GREEN } else { SEC_INK };
                let sx = rr.right() - 102.0;
                ua::led(&p, pos2(sx - 13.0, cy), 4.0, if lit { ua::GREEN } else { hex(0x7C8086) }, true);
                p.text(pos2(sx, cy), Align2::LEFT_CENTER, word, caps(12.0), col);
                let pf = regular(14.0);
                let px = rr.left() + 162.0;
                p.text(pos2(px, cy), Align2::LEFT_CENTER, fit(&p, &l.plugin, &pf, sx - 26.0 - px), pf, hex(0xC9CBCF));
            }
            if shown < lines.len() {
                let more = lines.len() - shown;
                let y = top + shown as f32 * (ROW_H + ROW_GAP) + ROW_H / 2.0;
                p.text(pos2(x + 2.0, y), Align2::LEFT_CENTER, format!("et {more} autre{}…", if more > 1 { "s" } else { "" }), regular(14.0), SEC_INK);
            }
        }
        if !safe.is_empty() {
            let sf = regular(13.0);
            let txt = format!("{} {} protégé{} : aucune scène n'y touche.", safe.join(", "), if safe.len() > 1 { "sont" } else { "est" }, if safe.len() > 1 { "s" } else { "" });
            p.text(pos2(x, r.bottom() - 22.0), Align2::LEFT_CENTER, fit(&p, &txt, &sf, r.width() - 32.0), sf, SEC_INK);
        }
    }

    /// Précédente (gris) et GO (vert).
    #[allow(clippy::too_many_arguments)]
    fn sc_go(&mut self, ui: &mut egui::Ui, r: Rect, prev: Option<usize>, next: Option<usize>, n: usize, big: bool, actions: &mut Vec<Action>) {
        let pw = (r.width() * 0.3).clamp(170.0, 220.0);
        let pr = Rect::from_min_size(r.min, vec2(pw, r.height()));
        let resp = ua::button(ui, pr, egui::Id::unique("sc_prev"), Label::Text(""), None, LIT_INK, true, 12.0);
        let learnt = self.learn_spot(&resp, Target::Previous, actions);
        let p = ui.painter().clone();
        p.text(pr.left_top() + vec2(16.0, 22.0), Align2::LEFT_CENTER, "‹ PRÉCÉDENTE", caps(12.0), hex(0xC9CBCF));
        match prev {
            Some(k) => {
                let f = FontId::new(20.0, strong());
                p.text(pr.left_bottom() + vec2(16.0, -24.0), Align2::LEFT_CENTER, fit(&p, &self.rack.session.snapshots[k].name, &f, pw - 32.0), f, hex(0xECEDEF));
                if resp.hint("Scène précédente · Page précédente").clicked() && !learnt {
                    actions.push(Action::Run(Target::Previous));
                }
            }
            None => {
                p.rect_filled(pr, 4.0, Color32::from_black_alpha(130));
            }
        }

        let gr = Rect::from_min_max(pos2(pr.right() + 12.0, r.top()), r.max);
        let Some(k) = next else {
            let off = dark_button(ui, gr, egui::Id::unique("sc_go_off"), if n == 0 { "AUCUNE SCÈNE" } else { "FIN DU CONDUCTEUR" }, false, 18.0);
            self.learn_spot(&off, Target::Next, actions);
            return;
        };
        let ink = hex(0x04140A);
        let resp = ua::button(ui, gr, egui::Id::unique("sc_go"), Label::Text(""), Some(ua::GREEN), ink, true, 12.0);
        if resp.is_pointer_button_down_on() {
            p.rect_filled(gr, 4.0, Color32::from_black_alpha(40));
        }
        let gf = FontId::new(if big { 72.0 } else { 56.0 }, strong());
        let gor = p.text(pos2(gr.right() - 26.0, gr.center().y + 2.0), Align2::RIGHT_CENTER, "GO", gf, ink);
        let mut keys = "ESPACE · PAGE SUIVANTE".to_string();
        if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Next) {
            keys += &format!(" · MIDI {}", short_trigger(t).to_uppercase());
        }
        let tx = gr.left() + 26.0;
        let tw = (gor.left() - 20.0 - tx).max(40.0);
        let kf = caps(13.0);
        p.text(pos2(tx, gr.center().y - 20.0), Align2::LEFT_CENTER, fit(&p, &keys, &kf, tw), kf, ink);
        let nf = FontId::new(if big { 30.0 } else { 24.0 }, strong());
        p.text(pos2(tx, gr.center().y + 12.0), Align2::LEFT_CENTER, fit(&p, &format!("› {}", self.rack.session.snapshots[k].name), &nf, tw), nf, ink);
        let resp = resp.hint("GO : scène suivante · Espace ou Page suivante");
        if !self.learn_spot(&resp, Target::Next, actions) && resp.clicked() {
            actions.push(Action::Run(Target::Next));
        }
    }

    // -----------------------------------------------------------------------
    // Racks en accès direct
    // -----------------------------------------------------------------------
    fn sc_right(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let inner = r.shrink(12.0);
        section(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 16.0)), "RACKS · ACCÈS DIRECT", "");

        let cut = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 64.0), vec2(inner.width(), 64.0));
        let list = Rect::from_min_max(pos2(inner.left(), inner.top() + 24.0), pos2(inner.right(), cut.top() - 12.0));
        let n = self.rack.chains.len();
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("sc_racks").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for k in 0..n {
                    self.sc_card(ui, k, actions);
                }
            });
        });

        // Couper tout, comme sur le maître de la Console.
        let ctl = self.rack.engine.controls.clone();
        let muted = ctl.mute.load(Ordering::Relaxed);
        let resp = ui.interact(cut, egui::Id::unique("sc_cut"), Sense::click());
        if muted {
            p.rect_filled(cut, 6.0, ua::RED);
            p.text(cut.center(), Align2::CENTER_CENTER, "SORTIE COUPÉE", caps(18.0), Color32::WHITE);
        } else {
            p.rect_filled(cut, 6.0, ua::RED.gamma_multiply(if resp.hovered() { 0.16 } else { 0.08 }));
            p.rect_stroke(cut, 6.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
            p.text(cut.center(), Align2::CENTER_CENTER, "COUPER TOUT", caps(18.0), ua::RED_INK);
        }
        let resp = resp.hint(if muted { "Sortie coupée : clic pour rétablir le son" } else { "Coupe immédiatement tout le son de sortie" });
        if !self.learn_spot(&resp, Target::Mute, actions) && resp.clicked() {
            actions.push(Action::Run(Target::Mute));
        }
    }

    /// Carte d'un rack : couleur, nom, niveau, état, gros M.
    fn sc_card(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CARD_H), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(110));
        ua::silver(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(6.0, r.height())), CornerRadius { nw: 3, sw: 3, ne: 0, se: 0 }, rack_color(cfg.color));

        let mb = Rect::from_min_size(pos2(r.right() - 10.0 - 46.0, r.center().y - 23.0), vec2(46.0, 46.0));
        let x = r.left() + 16.0;
        let tw = mb.left() - 10.0 - x;
        let nf = FontId::new(15.0, strong());
        p.text(pos2(x, r.top() + 19.0), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, tw), nf, ua::INK_S);
        let lvl = if !cfg.on || cfg.mute { widgets::NO_LEVEL } else { self.rack_meters.get(&id).map_or(widgets::NO_LEVEL, |m| widgets::loudest(m[2].bar(), m[3].bar())) };
        ua::hmeter(&p, Rect::from_min_size(pos2(x, r.top() + 33.0), vec2((tw - 30.0).max(60.0), 8.0)), &[lvl], true);
        let (st, stc) = if cfg.mute {
            ("COUPÉ", ua::RED)
        } else if cfg.solo {
            ("EN SOLO", ua::INK_S2)
        } else if !cfg.on {
            ("ÉTEINT", ua::INK_S2)
        } else {
            ("ACTIF", ua::INK_S2)
        };
        p.text(pos2(x, r.top() + 56.0), Align2::LEFT_CENTER, st, caps(11.0), stc);
        resp.hint(format!("{} · {}", cfg.name, self.route_text(k)));

        let mresp = ua::button(ui, mb, egui::Id::unique(("sc_m", id)), Label::Text("M"), cfg.mute.then_some(ua::RED), Color32::WHITE, false, 16.0);
        let mresp = mresp.hint(if cfg.mute { "Rack coupé · clic : rétablir" } else { "Couper ce rack" });
        if !self.learn_spot(&mresp, Target::RackMute(id), actions) && mresp.clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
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
