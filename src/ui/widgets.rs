//! Composants dessinés à la main : vu-mètres LED, faders, modules de rack,
//! LED-boutons et boutons de scène rétroéclairés.

use std::time::Instant;

use eframe::egui::{self, vec2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui};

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

/// Balistique d'un vu-mètre crête, la même partout (vitesse B, choisie le 22/12) : montée
/// instantanée, retombée de 80 dB/s ; le trait de crête reste 0,6 s puis redescend de 40 dB/s ;
/// le chiffre reste 1,5 s, le temps de le lire ; saturation verrouillée jusqu'au clic.
pub struct MeterState {
    pub level: f32,
    /// Trait de crête.
    pub hold: f32,
    /// Crête affichée en chiffres.
    pub digits: f32,
    hold_age: f32,
    digits_age: f32,
    last: Instant,
    pub clip: bool,
}

/// Vumètre au repos : barre et trait de crête.
pub const NO_LEVEL: (f32, f32) = (-120.0, -120.0);

/// Le plus fort de deux vumètres (barre, trait).
pub fn loudest(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0.max(b.0), a.1.max(b.1))
}

const FALL: f32 = 80.0;
const HOLD: f32 = 0.6;
const HOLD_FALL: f32 = 40.0;
const DIGITS_HOLD: f32 = 1.5;

impl Default for MeterState {
    fn default() -> Self {
        MeterState { level: -120.0, hold: -120.0, digits: -120.0, hold_age: 0.0, digits_age: 0.0, last: Instant::now(), clip: false }
    }
}

impl MeterState {
    pub fn feed(&mut self, peak_linear: f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.2);
        self.last = now;
        self.step(to_db(peak_linear), dt);
        if peak_linear >= 0.999 {
            self.clip = true;
        }
    }

    /// Barre et trait de crête, en dB.
    pub fn bar(&self) -> (f32, f32) {
        (self.level, self.hold)
    }

    /// Une image : `db` est la crête reçue depuis `dt` secondes.
    fn step(&mut self, db: f32, dt: f32) {
        self.level = db.max(self.level - FALL * dt);
        self.hold_age += dt;
        if self.level >= self.hold {
            self.hold = self.level;
            self.hold_age = 0.0;
        } else if self.hold_age > HOLD {
            // Seule la durée passée après le maintien compte, même si une image a duré longtemps.
            self.hold = self.level.max(self.hold - HOLD_FALL * dt.min(self.hold_age - HOLD));
        }
        self.digits_age += dt;
        if self.level >= self.digits || self.digits_age > DIGITS_HOLD {
            self.digits = self.level;
            self.digits_age = 0.0;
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
        let t: String = text.into();
        // Accessibilité (lecteurs d'écran, tests qui cliquent chaque contrôle) : l'aide devient la
        // description du contrôle, et son nom s'il n'en a pas (zone dessinée à la main).
        if !self.ctx.has_accesskit_node(self.id) {
            self.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, self.enabled(), &t));
        }
        self.ctx.accesskit_node_builder(self.id, |n| n.set_description(t.clone()));
        // contains_pointer : vrai aussi pour les zones « survol seul » (emplacement vide…).
        if self.hovered() || self.contains_pointer() {
            self.ctx.data_mut(|d| d.insert_temp(hint_id(), t));
        }
        if self.has_focus() {
            focus_ring(&self);
        }
        self
    }
}

/// Anneau du contrôle choisi au clavier (Tab) : bleu bordé de clair, visible sur l'argent comme sur le noir.
fn focus_ring(resp: &Response) {
    let p = resp.ctx.layer_painter(resp.layer_id).with_clip_rect(resp.interact_rect.expand(5.0));
    p.rect_stroke(resp.rect.expand(1.0), 5.0, Stroke::new(3.0, ACCENT), egui::StrokeKind::Outside);
    p.rect_stroke(resp.rect, 4.0, Stroke::new(1.0, Color32::from_rgb(0xDC, 0xE6, 0xFF)), egui::StrokeKind::Outside);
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

#[cfg(test)]
mod tests {
    use super::MeterState;

    #[test]
    fn meter_falls_fast_and_peak_line_follows() {
        let mut m = MeterState::default();
        let dt = 0.01;
        m.step(-6.0, dt);
        assert_eq!((m.level, m.hold, m.digits), (-6.0, -6.0, -6.0), "montée immédiate");
        let run = |m: &mut MeterState, secs: f32| (0..(secs / dt).round() as usize).for_each(|_| m.step(-120.0, dt));
        run(&mut m, 0.25);
        assert!((m.level + 26.0).abs() < 0.5, "80 dB par seconde : {}", m.level);
        assert_eq!(m.hold, -6.0, "le trait reste");
        run(&mut m, 0.60);
        assert!((m.hold + 16.0).abs() < 1.0, "puis 40 dB par seconde : {}", m.hold);
        assert_eq!(m.digits, -6.0, "le chiffre reste lisible");
        run(&mut m, 0.80);
        assert!(m.digits < -90.0, "le chiffre lâche après 1,5 s : {}", m.digits);
        // Le trait ne passe jamais sous la barre.
        m.step(-20.0, dt);
        (0..300).for_each(|_| m.step(-20.0, dt));
        assert_eq!((m.level, m.hold, m.digits), (-20.0, -20.0, -20.0));
    }
}
