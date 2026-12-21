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
    p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(6.0, track.height())), 3.0, PANEL_EDGE);
    // Repère 0 dB.
    let y0 = usable.top() + fader_pos(0.0) * usable.height();
    p.line_segment([pos2(x - 12.0, y0), pos2(x + 12.0, y0)], Stroke::new(1.0, TICK));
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

/// Encres de la console : cyan pour le traitement, magenta pour les départs.
const PROC: Color32 = Color32::from_rgb(0x00, 0xAE, 0xEF);
const PROC_INK: Color32 = Color32::from_rgb(0x7F, 0xD4, 0xF5);
const PROC_BG: Color32 = Color32::from_rgb(0x0F, 0x27, 0x33);
const PROC_EDGE: Color32 = Color32::from_rgb(0x15, 0x5A, 0x75);
const SEND: Color32 = Color32::from_rgb(0xEC, 0x00, 0x8C);
const SEND_INK: Color32 = Color32::from_rgb(0xF2, 0x7B, 0xC2);
const SEND_WELL: Color32 = Color32::from_rgb(0x2A, 0x0F, 0x20);

/// Pourcentage à la française.
fn pct(v: f32) -> String {
    format!("{} %", (v * 100.0).round() as i32)
}

/// Petite flèche vers le bas (liste déroulante), dessinée : la police n'a pas le glyphe.
pub(super) fn caret(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)], color, Stroke::NONE));
}

/// Symbole marche/arrêt, dessiné.
fn power_icon(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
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
        p.rect_stroke(r, rad, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
    }
    let ink = if on { ink_on } else { INK_DIM };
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
    let track = Rect::from_center_size(r.center(), vec2(r.width(), 6.0));
    p.rect_filled(track, 3.0, if lit { SEND_WELL } else { WELL });
    let x = r.left() + r.width() * (1.0 - fader_pos(nd));
    p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), 3.0, if lit { SEND } else { EDGE_STRONG });
    let x0 = r.left() + r.width() * (1.0 - fader_pos(0.0));
    p.line_segment([pos2(x0, track.top() - 3.0), pos2(x0, track.bottom() + 3.0)], Stroke::new(1.0, TICK));
    p.circle_filled(pos2(x, track.center().y), if resp.hovered() || resp.dragged() { 7.0 } else { 6.0 }, Color32::WHITE);
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    ((nd != db).then_some(nd), resp)
}

impl App {
    pub(super) fn overview(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink2(vec2(12.0, 10.0));
        let n = self.rack.chains.len();
        let gap = 8.0;
        let add_w = 84.0;
        let col_w = ((inner.width() - add_w - gap * n as f32) / n.max(1) as f32).clamp(200.0, 250.0);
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
                        p.rect_filled(r, 12.0, PANEL_BOTTOM);
                    }
                    p.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { TICK }), 6.0, 5.0));
                    p.text(r.center(), Align2::CENTER_CENTER, "+ Rack", FontId::new(15.0, strong()), if resp.hovered() { INK } else { INK_DIM });
                    if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
                        actions.push(Action::AddRack);
                    }
                });
            });
        });
    }

    /// Entrées proposées : chaque canal seul, puis les paires stéréo.
    fn input_choices(&self) -> Vec<(usize, usize)> {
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

    /// Une tranche, de haut en bas : nom et marche, entrée, chaîne, départs, fader, M et S.
    fn strip(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let color = rack_color(cfg.color);
        let on = cfg.on;
        let current = k == self.rack.cur();
        let p = ui.painter().clone();
        p.rect_filled(r, 12.0, if current { Color32::from_rgb(0x1A, 0x1D, 0x25) } else { PANEL_BOTTOM });
        p.rect_stroke(r, 12.0, Stroke::new(if current { 1.5 } else { 1.0 }, if current { ACCENT } else { PANEL_EDGE }), egui::StrokeKind::Inside);
        let x0 = r.left() + 10.0;
        let x1 = r.right() - 10.0;
        let w = x1 - x0;
        let mut y = r.top() + 10.0;
        let cap_font = FontId::new(10.0, strong());
        let small = FontId::new(12.0, egui::FontFamily::Proportional);
        let dim = |c: Color32| if on { c } else { c.gamma_multiply(0.55) };

        // 1. Nom, couleur et marche.
        p.rect_filled(Rect::from_min_size(pos2(x0, y + 3.0), vec2(4.0, 22.0)), 2.0, color);
        let onr = Rect::from_min_size(pos2(x1 - 36.0, y + 2.0), vec2(36.0, 24.0));
        let name_r = Rect::from_min_max(pos2(x0 + 10.0, y), pos2(onr.left() - 6.0, y + 28.0));
        let nf = FontId::new(15.0, strong());
        let nresp = ui.interact(name_r, egui::Id::unique(("cs_name", id)), Sense::click());
        p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, name_r.width()), nf, if nresp.hovered() { color } else { dim(INK) });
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
        y += 36.0;

        // 2. Entrée : canal, gain, niveau, phase.
        let in_r = Rect::from_min_size(pos2(x0, y), vec2(w, 26.0));
        let iresp = ui.interact(in_r, egui::Id::unique(("cs_in", id)), Sense::click());
        p.rect_filled(in_r, 6.0, if iresp.hovered() { PANEL_EDGE } else { PANEL_TOP });
        p.rect_stroke(in_r, 6.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        let in_txt = format!("Entrée {} · {}", pair_label(cfg.in_l, cfg.in_r), if cfg.in_l == cfg.in_r { "mono" } else { "stéréo" });
        p.text(in_r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, fit(&p, &in_txt, &small, w - 26.0), small.clone(), dim(INK));
        caret(&p, in_r.right_center() - vec2(12.0, 0.0), INK_DIM);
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
        y += 32.0;
        let kr = Rect::from_min_size(pos2(x0, y), vec2(34.0, 34.0));
        let (mut changed, kresp) = knob(ui, kr, egui::Id::unique(("cs_gain", id)), &mut self.rack.session.racks[k].in_gain_db, -24.0, 24.0);
        kresp.hint("Gain d'entrée : glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        let gain = self.rack.session.racks[k].in_gain_db;
        let phr = Rect::from_min_size(pos2(x1 - 26.0, y + 5.0), vec2(26.0, 24.0));
        let mid_l = kr.right() + 8.0;
        let mid_w = phr.left() - 8.0 - mid_l;
        p.text(pos2(mid_l, y + 9.0), Align2::LEFT_CENTER, "GAIN", cap_font.clone(), INK_FAINT);
        p.text(pos2(mid_l + mid_w, y + 9.0), Align2::RIGHT_CENTER, db_text(gain), FontId::monospace(11.0), if gain == 0.0 { dim(INK_DIM) } else { PROC_INK });
        let states = self.rack_meters.entry(id).or_default();
        hbar(&p, Rect::from_min_size(pos2(mid_l, y + 19.0), vec2(mid_w, 4.0)), &states[0]);
        hbar(&p, Rect::from_min_size(pos2(mid_l, y + 25.0), vec2(mid_w, 4.0)), &states[1]);
        let (out_l, out_r, out_hl, out_hr) = (states[2].level, states[3].level, states[2].hold, states[3].hold);
        let in_level = states[0].level.max(states[1].level);
        let clip = states[2].clip || states[3].clip;
        if pill(ui, phr, egui::Id::unique(("cs_phase", id)), "ø", cfg.invert, PROC, Color32::from_rgb(0x03, 0x14, 0x1C))
            .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
            .clicked()
        {
            self.rack.set_rack_invert(k, !cfg.invert);
        }
        y += 44.0;

        // 3. Chaîne : chaque plugin avec sa LED et son dosage.
        p.text(pos2(x0, y), Align2::LEFT_TOP, "CHAÎNE", cap_font.clone(), dim(PROC_INK));
        y += 16.0;
        let plugs: Vec<(u64, String, bool, bool, bool, f32)> = self.rack.chains[k]
            .plugins
            .iter()
            .map(|pl| (pl.uid, pl.entry.name.clone(), pl.flags.bypass.load(Ordering::Relaxed), pl.flags.faulted.load(Ordering::Relaxed), pl.has_editor(), pl.mix()))
            .collect();
        // Même nombre de lignes pour toutes les tranches : les départs et les faders restent alignés.
        let most = self.rack.chains.iter().map(|c| c.plugins.len()).max().unwrap_or(0);
        let rows = (most + 1).max(6);
        let row_h = 28.0;
        let n_outs = self.rack.session.racks.iter().map(|c| c.outs.len()).max().unwrap_or(1).max(1);
        let foot = 18.0 + n_outs as f32 * 30.0 + 20.0 + 160.0 + 46.0;
        let list_h = (rows as f32 * (row_h + 4.0)).min((r.bottom() - foot - y).max(row_h * 3.0));
        let list = Rect::from_min_size(pos2(x0, y), vec2(w, list_h));
        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
            let ui = &mut child;
            egui::ScrollArea::vertical().id_salt(("cs_list", id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (i, (uid, name, bypass, faulted, has_editor, mix)) in plugs.iter().enumerate() {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let active = !bypass && on && !faulted;
                    let pp = ui.painter().clone();
                    pp.rect_filled(row, 6.0, if active { PROC_BG } else { PANEL_TOP });
                    // Dosage : la part traitée remplit la ligne.
                    if active && *mix < 0.999 {
                        let mut fr = row.shrink(1.0);
                        fr.set_width(fr.width() * mix);
                        pp.rect_filled(fr, 5.0, PROC.gamma_multiply(0.16));
                    }
                    pp.rect_stroke(row, 6.0, Stroke::new(1.0, if resp.hovered() { INK_DIM } else if active { PROC_EDGE } else { PANEL_EDGE }), egui::StrokeKind::Inside);
                    pp.circle_filled(pos2(row.left() + 11.0, row.center().y), 4.0, if *faulted { LED_RED } else if active { PROC } else { EDGE_STRONG });
                    // Zone de dosage à droite : glisser de gauche à droite.
                    let mz = Rect::from_min_max(pos2(row.right() - 46.0, row.top()), row.max);
                    let mt = if *faulted { "erreur".to_string() } else { pct(*mix) };
                    pp.text(mz.right_center() - vec2(7.0, 0.0), Align2::RIGHT_CENTER, &mt, FontId::monospace(10.0), if *faulted { LED_RED } else if active { PROC_INK } else { INK_FAINT });
                    let f = FontId::new(12.5, strong());
                    let shown = fit(&pp, name, &f, row.width() - 24.0 - 50.0);
                    let tr = pp.text(pos2(row.left() + 22.0, row.center().y), Align2::LEFT_CENTER, shown, f, if active { INK } else { INK_FAINT });
                    if !active && !faulted {
                        pp.line_segment([pos2(tr.left(), tr.center().y), pos2(tr.right(), tr.center().y)], Stroke::new(1.0, INK_FAINT));
                    }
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
                    }
                    mresp.hint(format!("Dosage de {name} : {} traité · glisse de gauche à droite · double-clic : 100 %", pct(*mix)));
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
                for _ in plugs.len()..rows {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let pp = ui.painter();
                    pp.add(egui::Shape::dashed_line(&[row.left_top(), row.right_top(), row.right_bottom(), row.left_bottom(), row.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { PANEL_EDGE }), 4.0, 4.0));
                    pp.text(row.center(), Align2::CENTER_CENTER, "+", FontId::new(13.0, strong()), if resp.hovered() { INK } else { TICK });
                    if resp.hint("Ajouter un plugin : ouvre ce rack avec la bibliothèque").clicked() {
                        actions.push(Action::SelectRack(k));
                    }
                }
            });
        }
        y = list.bottom() + 10.0;

        // 4. Départs : un niveau par sortie.
        p.text(pos2(x0, y), Align2::LEFT_TOP, "DÉPARTS", cap_font.clone(), dim(SEND_INK));
        let add_r = Rect::from_min_size(pos2(x1 - 64.0, y - 3.0), vec2(64.0, 16.0));
        let aresp = ui.interact(add_r, egui::Id::unique(("cs_addout", id)), Sense::click());
        p.text(add_r.right_center(), Align2::RIGHT_CENTER, "+ sortie", FontId::new(11.0, egui::FontFamily::Proportional), if aresp.hovered() { INK } else { INK_FAINT });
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
        y += 18.0;
        for (j, o) in cfg.outs.iter().enumerate() {
            let label = if o.micro_place().is_some() { self.rack.out_label(o) } else { format!("Carte {}", self.rack.out_label(o)) };
            let db = cfg.out_db(o);
            let lf = FontId::new(11.5, strong());
            let lr = Rect::from_min_size(pos2(x0, y), vec2(w, 14.0));
            let lresp = ui.interact(lr, egui::Id::unique(("cs_outlbl", id, j)), Sense::click());
            p.text(lr.left_center(), Align2::LEFT_CENTER, fit(&p, &label, &lf, w - 60.0), lf, dim(Color32::from_rgb(0xF2, 0xC6, 0xE2)));
            p.text(lr.right_center(), Align2::RIGHT_CENTER, db_text(db).replace(" dB", ""), FontId::monospace(10.0), if db == 0.0 { INK_DIM } else { SEND_INK });
            let o2 = *o;
            let lresp = lresp.hint(format!("{label} · clic droit : retirer cette sortie"));
            lresp.context_menu(|ui| {
                if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    ui.close();
                }
            });
            let sr = Rect::from_min_size(pos2(x0 + 4.0, y + 16.0), vec2(w - 8.0, 10.0));
            let (nd, sresp) = send_slider(ui, sr, egui::Id::unique(("cs_send", id, j)), db, on);
            sresp.hint(format!("Niveau envoyé vers {label} : glisse · double-clic : 0 dB"));
            if let Some(nd) = nd {
                self.rack.set_out_level(k, o2, nd);
            }
            y += 30.0;
        }
        if cfg.outs.is_empty() {
            p.text(pos2(x0, y + 6.0), Align2::LEFT_CENTER, "aucune sortie : rien ne s'entend", small.clone(), LED_AMBER);
            y += 20.0;
        }

        // 5. Fader et indicateurs de sortie.
        let foot_top = r.bottom() - 46.0;
        let fz_top = y + 12.0;
        let group_w = 26.0 + 12.0 + 44.0 + 12.0 + 23.0;
        let gx = r.center().x - group_w / 2.0 - 14.0;
        let track = Rect::from_min_max(pos2(gx + 38.0, fz_top), pos2(gx + 82.0, (foot_top - 8.0).max(fz_top + 60.0)));
        let usable = track.shrink2(vec2(0.0, 12.0));
        for (db, label) in [(6.0, "+6"), (0.0, "0"), (-6.0, "−6"), (-12.0, "−12"), (-24.0, "−24"), (-48.0, "−48")] {
            let yy = usable.top() + fader_pos(db) * usable.height();
            if usable.height() > 90.0 || db == 0.0 {
                p.text(pos2(gx + 26.0, yy), Align2::RIGHT_CENTER, label, FontId::monospace(9.0), INK_FAINT);
            }
        }
        changed |= fader(ui, track, egui::Id::unique(("cs_fader", id)), &mut self.rack.session.racks[k].out_gain_db);
        let ml = Rect::from_min_max(pos2(gx + 94.0, track.top()), pos2(gx + 102.0, track.bottom()));
        let mr = ml.translate(vec2(11.0, 0.0));
        let mut sl = MeterState::default();
        sl.level = out_l;
        sl.hold = out_hl;
        let mut sr_ = MeterState::default();
        sr_.level = out_r;
        sr_.hold = out_hr;
        vmeter(&p, ml, &sl);
        vmeter(&p, mr, &sr_);
        if in_level > widgets::METER_FLOOR && on {
            let yy = ml.bottom() - ml.height() * widgets::meter_pos(in_level);
            p.line_segment([pos2(ml.left() - 3.0, yy), pos2(mr.right() + 3.0, yy)], Stroke::new(2.0, Color32::WHITE));
        }
        let mhit = ui.interact(Rect::from_min_max(ml.min - vec2(4.0, 0.0), mr.max + vec2(4.0, 0.0)), egui::Id::unique(("cs_meter", id)), Sense::click());
        if clip {
            widgets::led(&p, pos2((ml.left() + mr.right()) / 2.0, track.top() - 5.0), 3.5, LED_RED, true);
        }
        if mhit.hint(if clip { "Sortie : saturation détectée, clic pour effacer · trait blanc = niveau d'entrée" } else { "Sortie gauche et droite · trait blanc = niveau d'entrée" }).clicked() {
            if let Some(s) = self.rack_meters.get_mut(&id) {
                s[2].clip = false;
                s[3].clip = false;
            }
        }
        let vol = self.rack.session.racks[k].out_gain_db;
        p.text(pos2(mr.right() + 8.0, track.bottom() - 6.0), Align2::LEFT_CENTER, db_text(vol).replace(" dB", ""), FontId::monospace(12.0), if vol == 0.0 { dim(INK) } else { ACCENT_INK });

        // 6. Muet et Solo.
        let half = (w - 6.0) / 2.0;
        let mr_ = Rect::from_min_size(pos2(x0, foot_top + 4.0), vec2(half, 32.0));
        let sr2 = Rect::from_min_size(pos2(mr_.right() + 6.0, mr_.top()), vec2(half, 32.0));
        if pill(ui, mr_, egui::Id::unique(("cs_mute", id)), "M", cfg.mute, LED_RED, Color32::WHITE)
            .hint(if cfg.mute { "Muet : clic pour rétablir le son" } else { "Couper la sortie de ce rack" })
            .clicked()
        {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        if pill(ui, sr2, egui::Id::unique(("cs_solo", id)), "S", cfg.solo, LED_AMBER, CHASSIS_DEEP).hint("Solo : seuls les racks en solo sonnent").clicked() {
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
