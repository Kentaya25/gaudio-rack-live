//! Composants dessinés à la main : vu-mètres LED, faders, modules de rack,
//! LED-boutons et boutons de scène rétroéclairés.

use std::time::Instant;

use eframe::egui::{self, vec2, Color32, Rect, Response, Sense, Stroke, Ui};

use super::theme::*;

// ---------------------------------------------------------------------------
// Dessin de base
// ---------------------------------------------------------------------------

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

/// Valeur d'un réglage, en toutes lettres, pour les lecteurs d'écran.
pub const VALUE: &str = "gaudio_valeur";

fn focus_hint_id() -> egui::Id {
    egui::Id::NULL.with("gaudio_hint_focus")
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
        if let Some(v) = self.ctx.data_mut(|d| d.remove_temp::<String>(self.id.with(VALUE))) {
            self.ctx.accesskit_node_builder(self.id, |n| {
                n.set_role(egui::accesskit::Role::Slider);
                n.set_label(t.clone());
                n.set_value(v);
            });
        }
        // contains_pointer : vrai aussi pour les zones « survol seul » (emplacement vide…).
        if self.hovered() || self.contains_pointer() {
            self.ctx.data_mut(|d| d.insert_temp(hint_id(), t.clone()));
        }
        if self.has_focus() {
            // Choisi avec Tab : son aide se lit aussi, tant que la souris ne survole rien d'autre.
            self.ctx.data_mut(|d| d.insert_temp(focus_hint_id(), t.clone()));
            focus_ring(&self);
        }
        self
    }
}

/// Anneau du contrôle choisi au clavier (Tab) : bleu entre un filet clair et un filet sombre, visible sur l'argent comme sur le noir.
pub fn focus_ring(resp: &Response) {
    let p = resp.ctx.layer_painter(resp.layer_id).with_clip_rect(resp.interact_rect.expand(6.0));
    p.rect_stroke(resp.rect.expand(4.0), 7.0, Stroke::new(1.5, Color32::from_rgb(0x10, 0x11, 0x13)), egui::StrokeKind::Outside);
    p.rect_stroke(resp.rect.expand(1.0), 5.0, Stroke::new(3.0, ACCENT), egui::StrokeKind::Outside);
    p.rect_stroke(resp.rect, 4.0, Stroke::new(1.0, Color32::from_rgb(0xDC, 0xE6, 0xFF)), egui::StrokeKind::Outside);
}

/// Aide posée sans survol : pendant qu'on fait glisser quelque chose.
pub fn set_hint(ctx: &egui::Context, text: impl Into<String>) {
    ctx.data_mut(|d| d.insert_temp(hint_id(), text.into()));
}

/// Aide posée pendant l'image précédente (et effacée), à afficher en bas.
pub fn take_hint(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| {
        let focus = d.remove_temp::<String>(focus_hint_id());
        d.remove_temp::<String>(hint_id()).or(focus)
    })
}

/// Barre de progression fine (jamais déformée, même à 0 %).
pub fn progress(ui: &mut Ui, frac: f32, label: &str) {
    ui.add(egui::Label::new(egui::RichText::new(label).size(13.0).color(TEXT_DIM)).truncate());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 2.0, WELL);
    let w = r.width() * frac.clamp(0.0, 1.0);
    if w >= 2.0 {
        p.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), 2.0, TEXT);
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
