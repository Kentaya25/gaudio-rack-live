//! Page Console : une tranche par rack, qui se lit de haut en bas comme le son.
//! Entrée (gain, phase), chaîne (chaque plugin avec son dosage), départs (un niveau par
//! sortie), puis le fader, Muet et Solo. Tout se règle ici, sans ouvrir d'autre page.
//! Couleurs : cyan = traitement, magenta = départs, vert = marche, rouge = muet.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::regie::{hbar, level_color};
use super::{Action, App};
use crate::rack::pair_label;
use crate::session::OutPair;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint, MeterState};

/// Loi du fader : (dB, position depuis le haut, de 0 à 1). Plus de précision autour de 0 dB.
const FADER_LAW: [(f32, f32); 8] = [(12.0, 0.0), (6.0, 0.08), (0.0, 0.24), (-6.0, 0.40), (-12.0, 0.56), (-24.0, 0.76), (-48.0, 0.94), (-60.0, 1.0)];

fn fader_pos(db: f32) -> f32 {
    let db = db.clamp(-60.0, 12.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if db <= d0 && db >= d1 {
            return p0 + (p1 - p0) * (d0 - db) / (d0 - d1);
        }
    }
    1.0
}

fn fader_db(pos: f32) -> f32 {
    let pos = pos.clamp(0.0, 1.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if pos >= p0 && pos <= p1 {
            return d0 + (d1 - d0) * (pos - p0) / (p1 - p0);
        }
    }
    -60.0
}

/// Écrit un niveau en dB à la française : « −1,5 dB », « −∞ ».
fn db_text(db: f32) -> String {
    if db <= -59.95 {
        "−∞ dB".into()
    } else {
        format!("{} dB", format!("{:+.1}", db).replace('.', ",").replace('-', "−"))
    }
}

/// Fader vertical : glisser, molette, double-clic pour revenir à 0 dB.
fn fader(ui: &mut egui::Ui, track: Rect, id: egui::Id, v: &mut f32) -> bool {
    let cap_h = 24.0;
    let usable = track.shrink2(vec2(0.0, cap_h / 2.0));
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        let pos = fader_pos(nv) + resp.drag_delta().y / usable.height();
        nv = fader_db(pos);
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            nv = fader_db((pp.y - usable.top()) / usable.height());
        }
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            nv += scroll.signum() * 0.5;
        }
    }
    if resp.double_clicked() {
        nv = 0.0;
    }
    nv = (nv.clamp(-60.0, 12.0) * 10.0).round() / 10.0;
    let changed = nv != *v;
    *v = nv;
    let p = ui.painter();
    let x = track.center().x;
    p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(8.0, track.height())), 4.0, WELL);
    // Repère 0 dB.
    let y0 = usable.top() + fader_pos(0.0) * usable.height();
    p.line_segment([pos2(x - 18.0, y0), pos2(x + 18.0, y0)], Stroke::new(1.0, INK_FAINT.gamma_multiply(0.6)));
    let y = usable.top() + fader_pos(*v) * usable.height();
    let cap = Rect::from_center_size(pos2(x, y), vec2(track.width(), cap_h));
    let light = if resp.hovered() || resp.dragged() { Color32::WHITE } else { Color32::from_rgb(0xE3, 0xE5, 0xE8) };
    p.rect_filled(cap, 4.0, light);
    p.rect_filled(Rect::from_min_max(pos2(cap.left(), cap.bottom() - 3.0), cap.max), egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, Color32::from_rgb(0xA0, 0xA4, 0xAB));
    p.line_segment([pos2(cap.left() + 6.0, y - 1.5), pos2(cap.right() - 6.0, y - 1.5)], Stroke::new(1.0, Color32::from_rgb(0x55, 0x58, 0x5E)));
    if resp.dragged() || resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    resp.hint("Volume de sortie : glisse, ou molette · double-clic : 0 dB");
    changed
}

/// Indicateur vertical d'un canal.
fn vmeter(p: &Painter, r: Rect, m: &MeterState) {
    p.rect_filled(r, 2.0, WELL);
    let pos = widgets::meter_pos(m.level);
    if pos > 0.005 {
        let f = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * pos), r.max);
        p.rect_filled(f, 2.0, level_color(m.level));
    }
    if m.hold > widgets::METER_FLOOR {
        let y = r.bottom() - r.height() * widgets::meter_pos(m.hold);
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(2.0, level_color(m.hold)));
    }
}

/// Nombre de dB sans l'unité, à la française : « +4,0 », « −1,5 », « −∞ ».
fn db_num(db: f32) -> String {
    if db.abs() < 0.05 {
        return "0,0".into();
    }
    db_text(db).trim_end_matches(" dB").to_string()
}

/// Titre de groupe de la charte : petit carré de couleur et majuscules en 12 px.
fn section_label(p: &Painter, at: egui::Pos2, text: &str, dot: Color32, ink: Color32) {
    p.rect_filled(Rect::from_min_size(at + vec2(0.0, 5.0), vec2(8.0, 8.0)), 2.0, dot);
    p.text(at + vec2(16.0, 9.0), Align2::LEFT_CENTER, text, FontId::new(12.0, strong()), ink);
}

/// Bouton d'état de la charte (Muet, Solo) : aplat de couleur quand il est actif, gris sinon, sans contour.
pub(super) fn state_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, on: bool, color: Color32, ink_on: Color32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let fill = if on { if resp.hovered() { color.gamma_multiply(0.88) } else { color } } else if resp.hovered() { HIGHLIGHT } else { PANEL_TOP };
    p.rect_filled(r, 10.0, fill);
    p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(17.0, strong()), if on { ink_on } else { INK_DIM });
    resp
}

/// Pourcentage à la française.
pub(super) fn pct(v: f32) -> String {
    format!("{} %", (v * 100.0).round() as i32)
}

/// Petite flèche vers le bas (liste déroulante), dessinée : la police n'a pas le glyphe.
pub(super) fn caret(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)], color, Stroke::NONE));
}

/// Symbole marche/arrêt, dessiné.
pub(super) fn power_icon(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
    let pts: Vec<egui::Pos2> = (0..=20).map(|i| { let a = (-60.0 + 300.0 * i as f32 / 20.0 - 90.0f32).to_radians(); c + vec2(a.cos(), a.sin()) * r }).collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.8, color)));
    p.line_segment([c - vec2(0.0, r + 1.5), c - vec2(0.0, r * 0.15)], Stroke::new(1.8, color));
}

/// Bouton arrondi (pilule) : allumé = aplat de couleur.
pub(super) fn pill(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, on: bool, color: Color32, ink_on: Color32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let rad = r.height() / 2.0;
    if on {
        p.rect_filled(r, rad, if resp.hovered() { color.gamma_multiply(0.88) } else { color });
    } else {
        p.rect_filled(r, rad, if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
    }
    let ink = if on { ink_on } else { INK_DIM };
    let _ = Stroke::NONE;
    if text == "⏻" {
        power_icon(p, r.center() + vec2(0.0, 0.5), r.height() * 0.24, ink);
    } else {
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new((r.height() * 0.45).clamp(11.0, 15.0), strong()), ink);
    }
    resp
}

/// Bouton rond de gain : glisser vers le haut ou le bas, molette, double-clic = 0 dB.
fn knob(ui: &mut egui::Ui, r: Rect, id: egui::Id, v: &mut f32, min: f32, max: f32) -> (bool, egui::Response) {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        nv -= resp.drag_delta().y * (max - min) / 200.0;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            nv += scroll.signum() * 0.5;
        }
    }
    if resp.double_clicked() {
        nv = 0.0;
    }
    nv = (nv.clamp(min, max) * 2.0).round() / 2.0;
    let changed = nv != *v;
    *v = nv;
    let p = ui.painter();
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0 - 2.0;
    let ang = |t: f32| (135.0 + 270.0 * t).to_radians();
    let arc = |t0: f32, t1: f32| -> Vec<egui::Pos2> {
        (0..=24)
            .map(|i| {
                let a = ang(t0 + (t1 - t0) * i as f32 / 24.0);
                c + vec2(a.cos(), a.sin()) * rad
            })
            .collect()
    };
    p.add(egui::Shape::line(arc(0.0, 1.0), Stroke::new(3.0, PANEL_EDGE)));
    let t = (*v - min) / (max - min);
    let t0 = (0.0 - min) / (max - min);
    let (a0, a1) = if t >= t0 { (t0, t) } else { (t, t0) };
    if a1 - a0 > 0.003 {
        p.add(egui::Shape::line(arc(a0, a1), Stroke::new(3.0, PROC)));
    }
    p.circle_filled(c, rad * 0.62, if resp.hovered() || resp.dragged() { PANEL_EDGE } else { PANEL_TOP });
    let a = ang(t);
    p.line_segment([c, c + vec2(a.cos(), a.sin()) * rad * 0.55], Stroke::new(2.0, INK));
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    (changed, resp)
}

/// Réglette horizontale (départ) : glisser, molette, double-clic = 0 dB. Renvoie le nouveau niveau.
fn send_slider(ui: &mut egui::Ui, r: Rect, id: egui::Id, db: f32, lit: bool) -> (Option<f32>, egui::Response) {
    let resp = ui.interact(r.expand2(vec2(0.0, 5.0)), id, Sense::click_and_drag());
    let mut pos = 1.0 - fader_pos(db);
    if resp.dragged() {
        pos += resp.drag_delta().x / r.width();
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            pos = (pp.x - r.left()) / r.width();
        }
    }
    let mut nd = if resp.dragged() || resp.clicked() { fader_db(1.0 - pos) } else { db };
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            nd += scroll.signum() * 0.5;
        }
    }
    if resp.double_clicked() {
        nd = 0.0;
    }
    nd = (nd.clamp(-60.0, 12.0) * 2.0).round() / 2.0;
    let p = ui.painter();
    let track = Rect::from_center_size(r.center(), vec2(r.width(), 8.0));
    p.rect_filled(track, 4.0, if lit { SEND_BG } else { WELL });
    let x = r.left() + r.width() * (1.0 - fader_pos(nd));
    p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), 4.0, if lit { SEND } else { EDGE_STRONG });
    let x0 = r.left() + r.width() * (1.0 - fader_pos(0.0));
    p.line_segment([pos2(x0, track.top() - 3.0), pos2(x0, track.bottom() + 3.0)], Stroke::new(2.0, INK_FAINT.gamma_multiply(0.6)));
    p.circle_filled(pos2(x, track.center().y), if resp.hovered() || resp.dragged() { 10.0 } else { 9.0 }, Color32::WHITE);
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    ((nd != db).then_some(nd), resp)
}

impl App {
    pub(super) fn overview(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink2(vec2(16.0, 14.0));
        let n = self.rack.chains.len();
        let gap = 12.0;
        let add_w = 96.0;
        let col_w = ((inner.width() - add_w - gap * n as f32) / n.max(1) as f32).clamp(220.0, 260.0);
        let h = inner.height();
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for k in 0..n {
                        let (r, _) = ui.allocate_exact_size(vec2(col_w, h - 6.0), Sense::hover());
                        self.strip(ui, k, r, actions);
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(add_w, h - 6.0), Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 14.0, PANEL_BOTTOM);
                    }
                    p.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { EDGE_STRONG }), 6.0, 5.0));
                    p.text(r.center(), Align2::CENTER_CENTER, "+ Rack", FontId::new(15.0, strong()), if resp.hovered() { INK } else { INK_DIM });
                    if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
                        actions.push(Action::AddRack);
                    }
                });
            });
        });
    }

    /// Entrées proposées : chaque canal seul, puis les paires stéréo.
    pub(super) fn input_choices(&self) -> Vec<(usize, usize)> {
        let (n_in, _) = self.channel_counts();
        let mut v: Vec<(usize, usize)> = (0..n_in).map(|j| (j, j)).collect();
        v.extend((0..n_in / 2).map(|j| (2 * j, 2 * j + 1)));
        v
    }

    /// Sorties proposées : paires de la carte, puis les sorties Windows installées.
    fn output_choices(&self) -> Vec<OutPair> {
        let (_, n_out) = self.channel_counts();
        let mut v: Vec<OutPair> = (0..n_out.div_ceil(2).min(16)).map(|j| OutPair { l: 2 * j, r: (2 * j + 1).min(n_out.max(1) - 1) }).collect();
        v.extend(self.rack.micros.iter().map(|m| OutPair::micro(m.info.place)));
        v
    }

    /// Une tranche, de haut en bas : nom et marche, entrée, chaîne, départs, volume, Muet et Solo.
    /// Charte de lisibilité : des fonds plutôt que des cadres, rien sous 12 px, le volume en grand.
    fn strip(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let color = rack_color(cfg.color);
        let on = cfg.on;
        let current = k == self.rack.cur();
        let p = ui.painter().clone();
        p.rect_filled(r, 14.0, if current { SELECT_PANEL } else { PANEL_BOTTOM });
        if current {
            p.rect_stroke(r, 14.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
        }
        // Liseré de la couleur du rack.
        p.rect_filled(Rect::from_min_max(pos2(r.left() + 14.0, r.top()), pos2(r.right() - 14.0, r.top() + 4.0)), egui::CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, color);
        let x0 = r.left() + 14.0;
        let x1 = r.right() - 14.0;
        let w = x1 - x0;
        let mut y = r.top() + 18.0;
        let body = FontId::new(14.0, egui::FontFamily::Proportional);
        let bold = |s: f32| FontId::new(s, strong());
        // Une tranche éteinte : tout ce qui traite est atténué.
        let dim = |c: Color32| if on { c } else { c.gamma_multiply(0.45) };

        // 1. Nom et marche.
        let onr = Rect::from_min_size(pos2(x1 - 44.0, y), vec2(44.0, 32.0));
        let name_r = Rect::from_min_max(pos2(x0, y), pos2(onr.left() - 8.0, y + 32.0));
        let nf = bold(19.0);
        let nresp = ui.interact(name_r, egui::Id::unique(("cs_name", id)), Sense::click());
        p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, name_r.width()), nf, if nresp.hovered() { color } else if on { INK } else { INK_DIM });
        let nresp = nresp.hint(format!("{} · clic : le choisir · double-clic : l'ouvrir en grand · clic droit : couleur, copie, MIDI", cfg.name));
        if nresp.double_clicked() {
            actions.push(Action::SelectRack(k));
        } else if nresp.clicked() {
            self.rack.set_current(k);
        }
        nresp.context_menu(|ui| self.rack_menu(ui, k, actions));
        if pill(ui, onr, egui::Id::unique(("cs_on", id)), "⏻", on, LED_GREEN, ON_GREEN)
            .hint(if on { "Allumé : la chaîne traite le son · clic : éteindre (le son passe sans traitement)" } else { "Éteint : le son passe sans traitement · clic : rallumer" })
            .clicked()
        {
            actions.push(Action::RackOn(k, !on));
        }
        y += 32.0 + 12.0;
        if !on {
            let ef = bold(13.0);
            let et = if w >= 230.0 { "Éteint : le son passe sans traitement" } else { "Éteint : son non traité" };
            p.text(pos2(x0, y - 4.0), Align2::LEFT_TOP, fit(&p, et, &ef, w), ef, INK_DIM);
            y += 20.0;
        }

        // 2. Entrée : canal, gain, niveau, phase.
        let in_r = Rect::from_min_size(pos2(x0, y), vec2(w, 38.0));
        let iresp = ui.interact(in_r, egui::Id::unique(("cs_in", id)), Sense::click());
        p.rect_filled(in_r, 8.0, if iresp.hovered() { HIGHLIGHT } else { PANEL_TOP });
        let g = p.layout_no_wrap(format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r)), bold(14.0), dim(INK));
        let gw = g.size().x;
        p.galley(pos2(in_r.left() + 12.0, in_r.center().y - g.size().y / 2.0), g, INK);
        p.text(pos2(in_r.left() + 12.0 + gw, in_r.center().y), Align2::LEFT_CENTER, if cfg.in_l == cfg.in_r { " · mono" } else { " · stéréo" }, body.clone(), dim(INK_DIM));
        caret(&p, in_r.right_center() - vec2(14.0, 0.0), INK_DIM);
        let iresp = iresp.hint("Entrée de la carte qui alimente ce rack · clic : changer");
        let choices = self.input_choices();
        egui::Popup::menu(&iresp).show(|ui| {
            for (l, rr) in choices {
                let label = format!("Entrée {} · {}", pair_label(l, rr), if l == rr { "mono" } else { "stéréo" });
                if ui.selectable_label(cfg.in_l == l && cfg.in_r == rr, label).clicked() {
                    actions.push(Action::SetRoute(k, (l, rr), cfg.outs.clone()));
                }
            }
        });
        y += 38.0 + 12.0;
        let kr = Rect::from_min_size(pos2(x0, y), vec2(40.0, 40.0));
        let (mut changed, kresp) = knob(ui, kr, egui::Id::unique(("cs_gain", id)), &mut self.rack.session.racks[k].in_gain_db, -24.0, 24.0);
        kresp.hint("Gain d'entrée : glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        let gain = self.rack.session.racks[k].in_gain_db;
        let phr = Rect::from_min_size(pos2(x1 - 38.0, y + 1.0), vec2(38.0, 38.0));
        let mid_l = kr.right() + 12.0;
        let mid_w = phr.left() - 12.0 - mid_l;
        p.text(pos2(mid_l, y + 12.0), Align2::LEFT_CENTER, "Gain", FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);
        let unit = p.text(pos2(mid_l + mid_w, y + 12.0), Align2::RIGHT_CENTER, "dB", FontId::new(12.0, strong()), INK_FAINT);
        p.text(pos2(unit.left() - 4.0, y + 12.0), Align2::RIGHT_CENTER, db_num(gain), bold(16.0), dim(if gain == 0.0 { INK_DIM } else { INK }));
        let states = self.rack_meters.entry(id).or_default();
        hbar(&p, Rect::from_min_size(pos2(mid_l, y + 26.0), vec2(mid_w, 6.0)), &MeterState::at(states[0].level.max(states[1].level), states[0].hold.max(states[1].hold)));
        let (out_l, out_r, out_hl, out_hr) = (states[2].level, states[3].level, states[2].hold, states[3].hold);
        let in_level = states[0].level.max(states[1].level);
        let clip = states[2].clip || states[3].clip;
        let phresp = ui.interact(phr, egui::Id::unique(("cs_phase", id)), Sense::click());
        p.rect_filled(phr, 8.0, if cfg.invert { PROC } else if phresp.hovered() { HIGHLIGHT } else { PANEL_TOP });
        p.text(phr.center(), Align2::CENTER_CENTER, "ø", bold(17.0), if cfg.invert { Color32::from_rgb(0x03, 0x14, 0x1C) } else { INK_DIM });
        if phresp.hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" }).clicked() {
            self.rack.set_rack_invert(k, !cfg.invert);
        }
        y += 40.0 + 12.0;
        p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, PANEL_EDGE));
        y += 12.0;

        // Place disponible : la chaîne défile si elle ne tient pas, le volume garde au moins sa valeur et un court fader.
        let n_outs = cfg.outs.len().max(1) as f32;
        let sends_h = 1.0 + 12.0 + 18.0 + 12.0 + n_outs * 44.0 + 20.0;
        let foot_h = 34.0 + 70.0 + 12.0 + 44.0 + 14.0;
        let row_h = 34.0;
        let want = (self.rack.chains[k].plugins.len() + 1) as f32 * (row_h + 6.0);
        let avail = r.bottom() - foot_h - sends_h - y - 18.0 - 12.0;
        let list_h = want.min(avail.max(row_h + 6.0));

        // 3. Chaîne.
        section_label(&p, pos2(x0, y), "CHAÎNE", PROC, dim(PROC_INK));
        y += 18.0 + 12.0;
        let plugs: Vec<(u64, String, bool, bool, bool, f32)> = self.rack.chains[k]
            .plugins
            .iter()
            .map(|pl| (pl.uid, pl.entry.name.clone(), pl.flags.bypass.load(Ordering::Relaxed), pl.flags.faulted.load(Ordering::Relaxed), pl.has_editor(), pl.mix()))
            .collect();
        let list = Rect::from_min_size(pos2(x0, y), vec2(w, list_h));
        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
            let ui = &mut child;
            egui::ScrollArea::vertical().id_salt(("cs_list", id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for (i, (uid, name, bypass, faulted, has_editor, mix)) in plugs.iter().enumerate() {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let active = !bypass && !faulted;
                    let pp = ui.painter().clone();
                    let a = |c: Color32| if on { c } else { c.gamma_multiply(0.45) };
                    let f = FontId::new(14.0, strong());
                    let mz = Rect::from_min_max(pos2(row.right() - 52.0, row.top()), row.max);
                    if *faulted {
                        pp.rect_filled(row, 8.0, LED_RED.gamma_multiply(0.18));
                        pp.text(pos2(row.left() + 12.0, row.center().y), Align2::LEFT_CENTER, fit(&pp, name, &f, row.width() - 80.0), f, INK);
                        pp.text(row.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "erreur", FontId::new(12.0, strong()), LED_RED);
                    } else if active {
                        pp.rect_filled(row, 8.0, a(if *mix < 0.999 { PANEL_TOP } else { PROC_BG }));
                        if *mix < 0.999 {
                            let mut fr = row;
                            fr.set_width(row.width() * mix);
                            pp.rect_filled(fr, 8.0, a(PROC.gamma_multiply(0.18)));
                            pp.text(mz.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, pct(*mix), FontId::new(13.0, strong()), a(PROC_INK));
                        }
                        pp.rect_filled(Rect::from_min_max(row.min, pos2(row.left() + 3.0, row.bottom())), egui::CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, a(PROC));
                        pp.text(pos2(row.left() + 14.0, row.center().y), Align2::LEFT_CENTER, fit(&pp, name, &f, row.width() - 72.0), f, a(INK));
                    } else {
                        pp.rect_filled(row, 8.0, PANEL_BOTTOM);
                        pp.rect_stroke(row, 8.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
                        let tf = FontId::new(14.0, egui::FontFamily::Proportional);
                        pp.text(pos2(row.left() + 14.0, row.center().y), Align2::LEFT_CENTER, fit(&pp, name, &tf, row.width() - 100.0), tf, INK_FAINT);
                        pp.text(row.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "contourné", FontId::new(12.0, egui::FontFamily::Proportional), INK_FAINT);
                    }
                    if resp.hovered() {
                        pp.rect_stroke(row, 8.0, Stroke::new(1.0, INK_DIM), egui::StrokeKind::Inside);
                    }
                    // Dosage : glisser de gauche à droite sur la droite de la ligne.
                    if active {
                        let mresp = ui.interact(mz, egui::Id::unique(("cs_mix", *uid)), Sense::click_and_drag());
                        if mresp.dragged() {
                            let nm = (mix + mresp.drag_delta().x / 120.0).clamp(0.0, 1.0);
                            self.rack.set_plugin_mix(*uid, (nm * 100.0).round() / 100.0);
                        }
                        if mresp.double_clicked() {
                            self.rack.set_plugin_mix(*uid, 1.0);
                        }
                        if mresp.hovered() || mresp.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            if *mix >= 0.999 {
                                pp.text(mz.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "100 %", FontId::new(13.0, strong()), PROC_INK);
                            }
                        }
                        mresp.hint(format!("Dosage de {name} : {} traité · glisse de gauche à droite · double-clic : 100 %", pct(*mix)));
                    }
                    let hint = if *faulted {
                        format!("{name} : en erreur · clic : réessayer")
                    } else if *bypass {
                        format!("{name} : contourné · clic : rallumer · double-clic : interface · clic droit : menu")
                    } else {
                        format!("{name} · clic : contourner · double-clic : interface · clic droit : menu")
                    };
                    let resp = resp.hint(hint);
                    if resp.double_clicked() && *has_editor {
                        actions.push(Action::Editor(k, i));
                    } else if resp.clicked() {
                        if *faulted {
                            actions.push(Action::SelectRack(k));
                            actions.push(Action::ResetFault(i));
                        } else {
                            actions.push(Action::Bypass(k, i, !bypass));
                        }
                    }
                    resp.context_menu(|ui| {
                        if *has_editor && ui.button("Ouvrir l'interface").clicked() {
                            actions.push(Action::Editor(k, i));
                            ui.close();
                        }
                        if ui.button(if *bypass { "Rallumer" } else { "Contourner" }).clicked() {
                            actions.push(Action::Bypass(k, i, !bypass));
                            ui.close();
                        }
                        ui.menu_button("Dosage", |ui| {
                            for v in [1.0, 0.75, 0.5, 0.25] {
                                if ui.selectable_label((mix - v).abs() < 0.005, pct(v)).clicked() {
                                    self.rack.set_plugin_mix(*uid, v);
                                    ui.close();
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Voir dans le rack").clicked() {
                            actions.push(Action::SelectRack(k));
                            ui.close();
                        }
                    });
                }
                // Une seule ligne pour ajouter, au lieu de cases vides.
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let pp = ui.painter();
                pp.add(egui::Shape::dashed_line(&[row.left_top(), row.right_top(), row.right_bottom(), row.left_bottom(), row.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { EDGE_STRONG }), 4.0, 4.0));
                pp.text(pos2(row.left() + 12.0, row.center().y), Align2::LEFT_CENTER, "+ Plugin", FontId::new(14.0, strong()), if resp.hovered() { INK } else { INK_FAINT });
                if resp.hint("Ajouter un plugin : ouvre ce rack avec la bibliothèque").clicked() {
                    actions.push(Action::SelectRack(k));
                }
            });
        }
        y = list.bottom() + 12.0;
        p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, PANEL_EDGE));
        y += 12.0;

        // 4. Départs : un niveau par sortie.
        section_label(&p, pos2(x0, y), "DÉPARTS", SEND, dim(SEND_INK));
        y += 18.0 + 12.0;
        for (j, o) in cfg.outs.iter().enumerate() {
            let label = if o.micro_place().is_some() { self.rack.out_label(o) } else { format!("Carte {}", self.rack.out_label(o)) };
            let db = cfg.out_db(o);
            let lr = Rect::from_min_size(pos2(x0, y), vec2(w, 18.0));
            let lresp = ui.interact(lr, egui::Id::unique(("cs_outlbl", id, j)), Sense::click());
            let unit = p.text(lr.right_center(), Align2::RIGHT_CENTER, " dB", FontId::new(12.0, strong()), INK_FAINT);
            let val = p.text(pos2(unit.left(), lr.center().y), Align2::RIGHT_CENTER, db_num(db), bold(14.0), dim(if db == 0.0 { INK_DIM } else { INK }));
            let lf = bold(14.0);
            p.text(lr.left_center(), Align2::LEFT_CENTER, fit(&p, &label, &lf, val.left() - lr.left() - 8.0), lf, dim(INK_DIM));
            let o2 = *o;
            let lresp = lresp.hint(format!("{label} · clic droit : retirer cette sortie"));
            lresp.context_menu(|ui| {
                if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    ui.close();
                }
            });
            let sr = Rect::from_min_size(pos2(x0 + 2.0, y + 24.0), vec2(w - 4.0, 12.0));
            let (nd, sresp) = send_slider(ui, sr, egui::Id::unique(("cs_send", id, j)), db, on);
            sresp.hint(format!("Niveau envoyé vers {label} : glisse · double-clic : 0 dB"));
            if let Some(nd) = nd {
                self.rack.set_out_level(k, o2, nd);
            }
            y += 44.0;
        }
        if cfg.outs.is_empty() {
            p.text(pos2(x0, y + 8.0), Align2::LEFT_CENTER, "Aucune sortie : rien ne s'entend", bold(13.0), LED_AMBER);
            y += 24.0;
        }
        let add_r = Rect::from_min_size(pos2(x0, y), vec2(90.0, 20.0));
        let aresp = ui.interact(add_r, egui::Id::unique(("cs_addout", id)), Sense::click());
        p.text(add_r.left_center(), Align2::LEFT_CENTER, "+ Sortie", bold(14.0), if aresp.hovered() { INK } else { INK_FAINT });
        let aresp = aresp.hint("Envoyer ce rack vers une autre sortie, ou en retirer une");
        let outs_choice = self.output_choices();
        let labels: Vec<String> = outs_choice.iter().map(|o| if o.micro_place().is_some() { self.rack.out_label(o) } else { format!("Carte {}", self.rack.out_label(o)) }).collect();
        egui::Popup::menu(&aresp).show(|ui| {
            for (o, label) in outs_choice.iter().zip(labels) {
                let used = cfg.outs.contains(o);
                if ui.selectable_label(used, label).clicked() {
                    let mut outs = cfg.outs.clone();
                    if used {
                        outs.retain(|x| x != o);
                    } else {
                        outs.push(*o);
                    }
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                }
            }
        });

        // 5. Volume : la valeur en grand, puis le fader et les indicateurs de sortie.
        let foot_top = r.bottom() - 14.0 - 44.0;
        let vol = self.rack.session.racks[k].out_gain_db;
        let fz_bottom = foot_top - 14.0;
        let fz_top = (fz_bottom - 260.0).max(y + 20.0 + 12.0);
        let vy = fz_top + 14.0;
        let vg = p.layout_no_wrap(db_num(vol), bold(24.0), if cfg.mute { LED_RED } else { dim(INK) });
        let ug = p.layout_no_wrap(" dB".into(), FontId::new(14.0, strong()), INK_FAINT);
        let tw = vg.size().x + ug.size().x;
        let vx = r.center().x - tw / 2.0;
        let vh = vg.size().y;
        p.galley(pos2(vx, vy - vh / 2.0), vg.clone(), INK);
        p.galley(pos2(vx + vg.size().x, vy - ug.size().y / 2.0 + 3.0), ug, INK);
        let group_w = 26.0 + 26.0 + 44.0 + 18.0 + 15.0;
        let gx = r.center().x - group_w / 2.0;
        let track = Rect::from_min_max(pos2(gx + 52.0, vy + 22.0), pos2(gx + 96.0, fz_bottom.max(vy + 22.0 + 50.0)));
        let usable = track.shrink2(vec2(0.0, 12.0));
        let tall = usable.height() > 110.0;
        for (db, label) in [(6.0, "+6"), (0.0, "0"), (-6.0, "−6"), (-12.0, "−12"), (-24.0, "−24"), (-48.0, "−48")] {
            if tall || db == 0.0 {
                let yy = usable.top() + fader_pos(db) * usable.height();
                p.text(pos2(gx + 26.0, yy), Align2::RIGHT_CENTER, label, FontId::new(12.0, egui::FontFamily::Proportional), INK_FAINT);
            }
        }
        changed |= fader(ui, track, egui::Id::unique(("cs_fader", id)), &mut self.rack.session.racks[k].out_gain_db);
        let ml = Rect::from_min_max(pos2(track.right() + 18.0, track.top()), pos2(track.right() + 24.0, track.bottom()));
        let mr = ml.translate(vec2(9.0, 0.0));
        let silent = cfg.mute;
        let sl = MeterState::at(if silent { widgets::METER_FLOOR } else { out_l }, if silent { widgets::METER_FLOOR } else { out_hl });
        let sr_ = MeterState::at(if silent { widgets::METER_FLOOR } else { out_r }, if silent { widgets::METER_FLOOR } else { out_hr });
        vmeter(&p, ml, &sl);
        vmeter(&p, mr, &sr_);
        if in_level > widgets::METER_FLOOR && on && !silent {
            let yy = ml.bottom() - ml.height() * widgets::meter_pos(in_level);
            p.line_segment([pos2(ml.left() - 3.0, yy), pos2(mr.right() + 3.0, yy)], Stroke::new(2.0, Color32::WHITE));
        }
        let mhit = ui.interact(Rect::from_min_max(ml.min - vec2(4.0, 0.0), mr.max + vec2(4.0, 0.0)), egui::Id::unique(("cs_meter", id)), Sense::click());
        if clip {
            widgets::led(&p, pos2((ml.left() + mr.right()) / 2.0, track.top() - 6.0), 3.5, LED_RED, true);
        }
        if mhit.hint(if clip { "Sortie : saturation détectée, clic pour effacer · trait blanc = niveau d'entrée" } else { "Sortie gauche et droite · trait blanc = niveau d'entrée" }).clicked() {
            if let Some(s) = self.rack_meters.get_mut(&id) {
                s[2].clip = false;
                s[3].clip = false;
            }
        }

        // 6. Muet et Solo.
        let half = (w - 8.0) / 2.0;
        let mr_ = Rect::from_min_size(pos2(x0, foot_top), vec2(half, 44.0));
        let sr2 = Rect::from_min_size(pos2(mr_.right() + 8.0, foot_top), vec2(half, 44.0));
        if state_button(ui, mr_, egui::Id::unique(("cs_mute", id)), "M", cfg.mute, LED_RED, Color32::WHITE)
            .hint(if cfg.mute { "Muet : clic pour rétablir le son" } else { "Couper la sortie de ce rack" })
            .clicked()
        {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        if state_button(ui, sr2, egui::Id::unique(("cs_solo", id)), "S", cfg.solo, LED_AMBER, CHASSIS_DEEP).hint("Solo : seuls les racks en solo sonnent").clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }

        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fader_db, fader_pos};

    #[test]
    fn fader_law_round_trips() {
        for db in [12.0, 6.0, 3.0, 0.0, -1.5, -6.0, -18.0, -40.0, -60.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 0.01, "{db} dB");
        }
        assert_eq!(fader_pos(0.0), 0.24);
        assert!(fader_pos(-6.0) > fader_pos(0.0), "plus bas = moins fort");
    }
}
