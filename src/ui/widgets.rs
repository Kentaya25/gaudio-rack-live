//! Composants dessinés à la main : vu-mètres LED, faders, modules de rack,
//! LED-boutons et boutons de scène rétroéclairés.

use std::time::Instant;

use eframe::egui::{self, epaint::Mesh, pos2, vec2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};

use super::theme::*;

// ---------------------------------------------------------------------------
// Dessin de base
// ---------------------------------------------------------------------------

/// Rectangle en dégradé vertical (façades, capuchons de fader).
pub fn vgradient(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.left_bottom(), bottom);
    m.colored_vertex(r.right_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(Shape::mesh(m));
}

/// Vis de rack (tête cruciforme vue de face).
pub fn screw(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c + vec2(0.0, 0.8), r, PANEL_EDGE);
    p.circle_filled(c, r, Color32::from_rgb(0x7C, 0x84, 0x8F));
    p.circle_filled(c - vec2(0.0, r * 0.15), r * 0.8, Color32::from_rgb(0x95, 0x9C, 0xA6));
    let s = Stroke::new(1.2, Color32::from_rgb(0x4A, 0x50, 0x58));
    p.line_segment([c - vec2(r * 0.55, 0.0), c + vec2(r * 0.55, 0.0)], s);
    p.line_segment([c - vec2(0.0, r * 0.55), c + vec2(0.0, r * 0.55)], s);
}

/// LED ronde, avec halo quand elle est allumée.
pub fn led(p: &Painter, c: Pos2, r: f32, color: Color32, on: bool) {
    if on {
        p.circle_filled(c, r * 2.2, color.gamma_multiply(0.10));
        p.circle_filled(c, r * 1.5, color.gamma_multiply(0.22));
        p.circle_filled(c, r, color);
        p.circle_filled(c - vec2(r * 0.3, r * 0.3), r * 0.35, Color32::from_white_alpha(150));
    } else {
        p.circle_filled(c, r, color.gamma_multiply(0.18));
        p.circle_stroke(c, r, Stroke::new(1.0, PANEL_EDGE));
    }
}

/// Façade de module 1U : dégradé, oreilles et vis, arêtes.
pub fn rack_panel(p: &Painter, r: Rect, ear: f32) {
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 2.0, Color32::from_black_alpha(90));
    vgradient(p, r, PANEL_TOP, PANEL_BOTTOM);
    for x in [r.left(), r.right() - ear] {
        let er = Rect::from_min_size(pos2(x, r.top()), vec2(ear, r.height()));
        vgradient(p, er, EAR, PANEL_BOTTOM);
        let cx = er.center().x;
        screw(p, pos2(cx, r.top() + 11.0), 4.2);
        screw(p, pos2(cx, r.bottom() - 11.0), 4.2);
    }
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, HIGHLIGHT));
    p.rect_stroke(r, 2.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
}

// ---------------------------------------------------------------------------
// Vu-mètres
// ---------------------------------------------------------------------------

pub const METER_FLOOR: f32 = -60.0;

pub fn to_db(v: f32) -> f32 {
    if v <= 1e-6 {
        -120.0
    } else {
        20.0 * v.log10()
    }
}

/// Balistique d'un vu-mètre crête : montée instantanée, retombée de 24 dB/s,
/// maintien de crête 1,5 s, témoin de saturation verrouillé jusqu'au clic.
pub struct MeterState {
    pub level: f32,
    pub hold: f32,
    hold_at: Instant,
    last: Instant,
    pub clip: bool,
}

impl Default for MeterState {
    fn default() -> Self {
        MeterState { level: -120.0, hold: -120.0, hold_at: Instant::now(), last: Instant::now(), clip: false }
    }
}

impl MeterState {
    pub fn feed(&mut self, peak_linear: f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.2);
        self.last = now;
        let db = to_db(peak_linear);
        self.level = if db >= self.level { db } else { (self.level - 24.0 * dt).max(db) };
        if db >= self.hold || now.duration_since(self.hold_at).as_secs_f32() > 1.5 {
            self.hold = db.max(self.level);
            self.hold_at = now;
        }
        if peak_linear >= 0.999 {
            self.clip = true;
        }
    }
}

fn seg_color(db: f32) -> Color32 {
    if db > -3.0 {
        LED_RED
    } else if db > -12.0 {
        LED_AMBER
    } else {
        LED_GREEN
    }
}

/// Échelle non linéaire : plus de précision en haut, comme une console.
pub fn meter_pos(db: f32) -> f32 {
    let db = db.clamp(METER_FLOOR, 0.0);
    if db > -24.0 {
        0.40 + 0.60 * (db + 24.0) / 24.0
    } else {
        0.40 * (db - METER_FLOOR) / (-24.0 - METER_FLOOR)
    }
}

/// Échelle LED verticale segmentée.
pub fn ladder(p: &Painter, r: Rect, m: &MeterState) {
    p.rect_filled(r.expand(2.0), 2.0, GROOVE);
    let n = 40;
    let gap = 1.5;
    let h = (r.height() - gap * (n as f32 - 1.0)) / n as f32;
    let hold_seg = ((meter_pos(m.hold) * n as f32).ceil() as usize).min(n);
    for i in 0..n {
        let frac_top = (i + 1) as f32 / n as f32;
        // dB correspondant au haut du segment (inverse de meter_pos).
        let db = if frac_top > 0.40 {
            -24.0 + (frac_top - 0.40) / 0.60 * 24.0
        } else {
            METER_FLOOR + frac_top / 0.40 * (-24.0 - METER_FLOOR)
        };
        let y1 = r.bottom() - i as f32 * (h + gap);
        let sr = Rect::from_min_max(pos2(r.left(), y1 - h), pos2(r.right(), y1));
        let lit = meter_pos(m.level) >= (i as f32 + 0.5) / n as f32;
        let held = m.hold > METER_FLOOR && i + 1 == hold_seg && !lit;
        let c = seg_color(db);
        p.rect_filled(sr, 1.0, if lit || held { c } else { c.gamma_multiply(0.13) });
        if lit {
            p.rect_filled(Rect::from_min_size(sr.min, vec2(sr.width(), 1.0)), 0.0, Color32::from_white_alpha(40));
        }
    }
}

/// Graduations dB entre deux échelles.
pub fn scale(p: &Painter, r: Rect) {
    for db in [0.0, -3.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0, -60.0] {
        let y = r.bottom() - meter_pos(db) * r.height();
        let label = if db == 0.0 { "0".to_string() } else { format!("{}", db as i32).replace('-', "−") };
        p.text(pos2(r.right() - 6.0, y), egui::Align2::RIGHT_CENTER, label, FontId::monospace(10.0), INK_FAINT);
        p.line_segment([pos2(r.right() - 3.0, y), pos2(r.right(), y)], Stroke::new(1.0, TICK));
    }
}

/// Mini-vu-mètre horizontal (entrée/sortie d'un module).
pub fn mini_meter(p: &Painter, r: Rect, level_linear: f32) {
    p.rect_filled(r.expand(1.0), 1.5, GROOVE);
    let n = 18;
    let gap = 1.0;
    let w = (r.width() - gap * (n as f32 - 1.0)) / n as f32;
    let pos = meter_pos(to_db(level_linear));
    for i in 0..n {
        let x = r.left() + i as f32 * (w + gap);
        let sr = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
        let frac = (i + 1) as f32 / n as f32;
        let db = if frac > 0.40 { -24.0 + (frac - 0.40) / 0.60 * 24.0 } else { METER_FLOOR + frac / 0.40 * 36.0 };
        let c = seg_color(db);
        let lit = pos >= (i as f32 + 0.5) / n as f32;
        p.rect_filled(sr, 0.5, if lit { c } else { c.gamma_multiply(0.13) });
    }
}

// ---------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------

/// Fader vertical : glisser, molette, double-clic pour revenir à 0 dB.
pub fn fader(ui: &mut Ui, id: egui::Id, value: &mut f32, min: f32, max: f32, size: egui::Vec2) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let _ = id;
    let p = ui.painter_at(rect.expand(4.0));
    let track = Rect::from_center_size(rect.center(), vec2(5.0, rect.height() - 24.0));
    let to_y = |v: f32| track.bottom() - (v - min) / (max - min) * track.height();
    // Repère du 0 dB (position neutre du fader).
    let y0 = to_y(0.0f32.clamp(min, max));
    p.line_segment([pos2(track.left() - 8.0, y0), pos2(track.right() + 8.0, y0)], Stroke::new(1.0, INK_DIM));
    p.text(pos2(track.right() + 10.0, y0), egui::Align2::LEFT_CENTER, "0", FontId::monospace(10.0), INK_DIM);
    p.rect_filled(track, 2.5, GROOVE);
    p.rect_stroke(track, 2.5, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Outside);

    if resp.dragged() {
        let dy = resp.drag_delta().y;
        let fine = ui.input(|i| i.modifiers.shift);
        let scale = (max - min) / track.height() * if fine { 0.2 } else { 1.0 };
        *value = (*value - dy * scale).clamp(min, max);
        resp.mark_changed();
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            *value = (*value + scroll.signum() * 0.5).clamp(min, max);
            resp.mark_changed();
        }
    }
    if resp.double_clicked() {
        *value = 0.0f32.clamp(min, max);
        resp.mark_changed();
    }

    // Capuchon
    let cy = to_y(*value);
    let cap = Rect::from_center_size(pos2(track.center().x, cy), vec2(size.x.min(34.0), 22.0));
    p.rect_filled(cap.translate(vec2(0.0, 2.0)), 3.0, Color32::from_black_alpha(110));
    vgradient(&p, cap.shrink2(vec2(0.0, 1.0)), Color32::from_rgb(0xC9, 0xCD, 0xD2), Color32::from_rgb(0x6E, 0x75, 0x7E));
    p.rect_stroke(cap, 3.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
    p.line_segment(
        [pos2(cap.left() + 3.0, cy), pos2(cap.right() - 3.0, cy)],
        Stroke::new(2.0, if resp.dragged() || resp.hovered() { LAMP } else { CHASSIS_DEEP }),
    );
    resp.on_hover_text("Glisser · Maj pour régler finement · double-clic : 0 dB")
}

/// Interrupteur LED (bypass d'un module) : allumé vert = le module traite le son.
pub fn led_switch(ui: &mut Ui, on: bool, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let p = ui.painter();
    let c = rect.center();
    p.circle_filled(c, 11.0, if resp.hovered() { HIGHLIGHT } else { EAR });
    p.circle_stroke(c, 11.0, Stroke::new(1.0, PANEL_EDGE));
    led(p, c, 5.0, color, on);
    resp
}

/// Bouton « matériel » : poussoir rectangulaire.
pub fn hw_button(ui: &mut Ui, text: &str, lit: Option<Color32>) -> Response {
    let font = FontId::new(15.0, strong());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, INK);
    let size = vec2(galley.size().x + 22.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    p.rect_filled(rect.translate(vec2(0.0, 1.5)), 3.0, Color32::from_black_alpha(100));
    match lit {
        Some(c) => vgradient(p, rect.shrink(1.0), c, c.gamma_multiply(0.72)),
        None if pressed => vgradient(p, rect.shrink(1.0), PANEL_BOTTOM, PANEL_TOP),
        None if resp.hovered() => vgradient(p, rect.shrink(1.0), HIGHLIGHT, PANEL_TOP),
        None => vgradient(p, rect.shrink(1.0), PANEL_TOP, PANEL_BOTTOM),
    }
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
    let text_color = if lit.is_some() { CHASSIS_DEEP } else { INK };
    p.text(
        rect.center() + vec2(0.0, if pressed { 1.0 } else { 0.0 }),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::new(15.0, strong()),
        text_color,
    );
    resp
}

/// Bouton de scène rétroéclairé : numéro et nom, allumé quand la scène est active.
pub fn scene_button(ui: &mut Ui, number: usize, name: &str, lit: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect.translate(vec2(0.0, 2.0)), 4.0, Color32::from_black_alpha(110));
    if lit {
        p.rect_filled(rect.expand(3.0), 6.0, LAMP.gamma_multiply(0.12));
        vgradient(p, rect.shrink(1.0), Color32::from_rgb(0xFF, 0xD2, 0x7A), LAMP);
    } else if resp.hovered() {
        vgradient(p, rect.shrink(1.0), HIGHLIGHT, PANEL_BOTTOM);
    } else {
        vgradient(p, rect.shrink(1.0), PANEL_TOP, PANEL_BOTTOM);
    }
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, if lit { Color32::from_rgb(0xB8, 0x7E, 0x1E) } else { PANEL_EDGE }), egui::StrokeKind::Inside);
    let (num_c, name_c) = if lit { (Color32::from_rgb(0x6B, 0x45, 0x05), CHASSIS_DEEP) } else { (LAMP.gamma_multiply(0.85), INK) };
    p.text(rect.left_top() + vec2(10.0, 7.0), egui::Align2::LEFT_TOP, number.to_string(), FontId::monospace(12.0), num_c);
    // Nom tronqué proprement s'il est trop long.
    let max_w = rect.width() - 20.0;
    let mut shown = name.to_string();
    let font = FontId::new(18.0, strong());
    while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), name_c).size().x > max_w {
        shown.pop();
        shown = shown.trim_end().to_string();
        shown.pop();
        shown.push('…');
    }
    p.text(rect.left_bottom() + vec2(10.0, -8.0), egui::Align2::LEFT_BOTTOM, shown, font, name_c);
    resp
}

/// Petite icône dessinée (triangles, croix).
#[derive(Clone, Copy)]
pub enum Icon {
    Up,
    Down,
    Close,
}

pub fn icon_button(ui: &mut Ui, icon: Icon, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let hovered = enabled && resp.hovered();
    if hovered {
        p.rect_filled(rect, 3.0, HIGHLIGHT);
    }
    let col = if !enabled {
        TICK.gamma_multiply(0.7)
    } else if hovered {
        INK
    } else {
        INK_DIM
    };
    let c = rect.center();
    let s = 4.5;
    match icon {
        Icon::Up => {
            p.add(Shape::convex_polygon(vec![pos2(c.x, c.y - s), pos2(c.x + s, c.y + s * 0.6), pos2(c.x - s, c.y + s * 0.6)], col, Stroke::NONE));
        }
        Icon::Down => {
            p.add(Shape::convex_polygon(vec![pos2(c.x - s, c.y - s * 0.6), pos2(c.x + s, c.y - s * 0.6), pos2(c.x, c.y + s)], col, Stroke::NONE));
        }
        Icon::Close => {
            let st = Stroke::new(1.6, col);
            p.line_segment([pos2(c.x - s, c.y - s), pos2(c.x + s, c.y + s)], st);
            p.line_segment([pos2(c.x + s, c.y - s), pos2(c.x - s, c.y + s)], st);
        }
    }
    resp
}

/// Largeur qu'occupera un `hw_button` pour ce texte (mise en page anticipée).
pub fn hw_button_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::new(15.0, strong()), INK).size().x + 22.0
}

/// Barre de progression fine (jamais déformée, même à 0 %).
pub fn progress(ui: &mut Ui, frac: f32, label: &str) {
    ui.label(egui::RichText::new(label).size(13.0).color(INK_DIM));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 2.0, GROOVE);
    let w = r.width() * frac.clamp(0.0, 1.0);
    if w >= 2.0 {
        p.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), 2.0, LAMP);
    }
}
