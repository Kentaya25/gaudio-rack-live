//! Composants dessinés à la main : vu-mètres LED, faders, modules de rack,
//! LED-boutons et boutons de scène rétroéclairés.

use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui};

use super::theme::*;

// ---------------------------------------------------------------------------
// Dessin de base
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------

/// Aide au survol : plutôt qu'une bulle par-dessus l'interface, le texte s'affiche
/// sur la petite ligne en bas de la fenêtre, tant que la souris est sur l'élément.
pub trait Hint {
    fn hint(self, text: impl Into<String>) -> Self;
}

fn hint_id() -> egui::Id {
    egui::Id::NULL.with("gaudio_hint")
}

impl Hint for Response {
    fn hint(self, text: impl Into<String>) -> Self {
        // contains_pointer : vrai aussi pour les zones « survol seul » (emplacement vide…).
        if self.hovered() || self.contains_pointer() {
            let t: String = text.into();
            self.ctx.data_mut(|d| d.insert_temp(hint_id(), t));
        }
        self
    }
}

/// Aide posée pendant l'image précédente (et effacée), à afficher en bas.
pub fn take_hint(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(hint_id()))
}

/// Bouton (direction Régie) : filet appuyé, coins arrondis, fond éclairci au survol ;
/// allumé : aplat de sa couleur et encre foncée.
pub fn hw_button(ui: &mut Ui, text: &str, lit: Option<Color32>) -> Response {
    let font = FontId::new(13.5, strong());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), INK);
    let size = vec2(galley.size().x + 24.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    let fill = match lit {
        Some(c) if resp.hovered() => c.gamma_multiply(0.88),
        Some(c) => c,
        None if pressed => PANEL_TOP,
        None if resp.hovered() => HIGHLIGHT,
        None => PANEL_BOTTOM,
    };
    p.rect_filled(rect, 6.0, fill);
    if lit.is_none() {
        p.rect_stroke(rect, 6.0, Stroke::new(1.0, if resp.hovered() { INK_FAINT } else { EDGE_STRONG }), egui::StrokeKind::Inside);
    }
    let text_color = if lit.is_some() { CHASSIS_DEEP } else { INK };
    p.text(rect.center() + vec2(0.0, if pressed { 1.0 } else { 0.0 }), egui::Align2::CENTER_CENTER, text, font, text_color);
    resp
}

/// Bouton de scène : numéro et nom, allumé (bleu de sélection) quand la scène est active.
pub fn scene_button(ui: &mut Ui, number: usize, name: &str, lit: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let p = ui.painter();
    // Scène active : à plat, couleur « en cours » de la charte ; sinon surface et filet.
    p.rect_filled(rect, 8.0, if lit { ACCENT } else if resp.hovered() { HIGHLIGHT } else { PANEL_BOTTOM });
    if !lit {
        p.rect_stroke(rect, 8.0, Stroke::new(1.0, if resp.hovered() { INK_FAINT } else { EDGE_STRONG }), egui::StrokeKind::Inside);
    }
    let (num_c, name_c) = if lit { (Color32::from_rgb(0xD6, 0xE2, 0xFF), Color32::WHITE) } else { (ACCENT_INK, INK) };
    p.text(rect.left_top() + vec2(10.0, 7.0), egui::Align2::LEFT_TOP, number.to_string(), FontId::monospace(12.0), num_c);
    // Nom tronqué proprement s'il est trop long.
    let max_w = rect.width() - 20.0;
    let mut shown = name.to_string();
    let font = FontId::new(16.0, strong());
    while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), name_c).size().x > max_w {
        shown.pop();
        shown = shown.trim_end().to_string();
        shown.pop();
        shown.push('…');
    }
    p.text(rect.left_bottom() + vec2(10.0, -8.0), egui::Align2::LEFT_BOTTOM, shown, font, name_c);
    resp
}

/// Petite icône dessinée (croix de fermeture).
#[derive(Clone, Copy)]
pub enum Icon {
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
    ui.painter().layout_no_wrap(text.to_string(), FontId::new(13.5, strong()), INK).size().x + 24.0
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
