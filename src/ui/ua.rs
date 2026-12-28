//! Pièces de la console façon Universal Audio : matières (argent brossé, anthracite, noir),
//! puits encastrés, boutons biseautés, boutons rotatifs noirs, fader chromé et vumètre à LED
//! (LED éteintes visibles, graduation au milieu, saturation en haut, crête en chiffres).

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Response, Sense, Stroke};
use eframe::egui::emath::GuiRounding;

use crate::ui::theme::strong;
use crate::ui::widgets::{self, MeterState};

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

// Encres
pub const INK_S: Color32 = hex(0x1F2023);
pub const INK_S2: Color32 = hex(0x4A4D52);
pub const INK_D: Color32 = hex(0xE4E5E8);
pub const INK_D2: Color32 = hex(0x9A9DA3);
pub const INK_D3: Color32 = hex(0x8C9096);
pub const LCD: Color32 = hex(0xEDEEF0);
/// Petits textes sur fond noir (8 pour 1), et graduations sur le sombre.
pub const SOFT: Color32 = hex(0xA9ADB4);
pub const SCALE_INK: Color32 = hex(0xB6BAC0);
/// Texte d'une ligne en train de partir (plugin qu'on fait glisser).
pub const SEC_FADE: Color32 = hex(0x7C8086);
/// Encre noire : sur les couleurs de rack et sur tout ce qui est allumé.
pub const INK: Color32 = hex(0x101113);
/// Rouge lisible sur fond sombre ou noir (« COUPER TOUT », le 0 des vumètres).
pub const RED_SOFT: Color32 = hex(0xFF8A82);
/// « En marche », mais sans courant : l'audio est arrêté.
pub const GREEN_DIM: Color32 = hex(0x3F7A55);
// Couleurs qui ont un sens
pub const GREEN: Color32 = hex(0x27D85E);
pub const RED: Color32 = hex(0xFF3B30);
pub const RED_INK: Color32 = hex(0xFF6A60);
pub const YELLOW: Color32 = hex(0xFFE500);
pub const CYAN: Color32 = hex(0x00AEEF);
pub const MAGENTA: Color32 = hex(0xEC008C);
pub const MAGENTA_INK: Color32 = hex(0xF58AC8);
pub const AMBER: Color32 = hex(0xFFB020);
// Fonds
pub const BAR_BG: Color32 = hex(0x0F1011);
pub const WELL_BG: Color32 = hex(0x0D0E0F);

pub fn caps(size: f32) -> FontId {
    FontId::new(size, strong())
}

// ---------------------------------------------------------------------------
// Dégradés
// ---------------------------------------------------------------------------

/// Dégradé vertical par paliers (0 = haut, 1 = bas).
pub fn vgrad(p: &Painter, r: Rect, stops: &[(f32, Color32)]) {
    let mut m = Mesh::default();
    for (i, (t, c)) in stops.iter().enumerate() {
        let y = r.top() + r.height() * t;
        m.colored_vertex(pos2(r.left(), y), *c);
        m.colored_vertex(pos2(r.right(), y), *c);
        if i > 0 {
            let b = (2 * i) as u32;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(egui::Shape::mesh(m));
}

/// Dégradé horizontal par paliers (0 = gauche, 1 = droite).
pub fn hgrad(p: &Painter, r: Rect, stops: &[(f32, Color32)]) {
    let mut m = Mesh::default();
    for (i, (t, c)) in stops.iter().enumerate() {
        let x = r.left() + r.width() * t;
        m.colored_vertex(pos2(x, r.top()), *c);
        m.colored_vertex(pos2(x, r.bottom()), *c);
        if i > 0 {
            let b = (2 * i) as u32;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(egui::Shape::mesh(m));
}

// ---------------------------------------------------------------------------
// Matières
// ---------------------------------------------------------------------------

/// Argent brossé (tranches des racks).
pub fn silver(p: &Painter, r: Rect) {
    hgrad(p, r, &[(0.0, hex(0xA9ACB1)), (0.05, hex(0xCDD0D4)), (0.5, hex(0xC2C5C9)), (0.95, hex(0xCBCED2)), (1.0, hex(0xA2A5AA))]);
    let mut y = r.top() + 1.0;
    while y < r.bottom() {
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, Color32::from_white_alpha(9)));
        y += 3.0;
    }
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, Color32::from_white_alpha(140)));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, hex(0x6C6F74)));
}

/// Anthracite (tranches de sortie).
pub fn anthracite(p: &Painter, r: Rect) {
    hgrad(p, r, &[(0.0, hex(0x24262A)), (0.05, hex(0x34373B)), (0.5, hex(0x2E3034)), (0.95, hex(0x33363A)), (1.0, hex(0x222428))]);
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, Color32::from_white_alpha(20)));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, hex(0x111111)));
}

/// Noir du maître.
pub fn master_bg(p: &Painter, r: Rect) {
    hgrad(p, r, &[(0.0, hex(0x1C1D20)), (0.06, hex(0x27292C)), (0.94, hex(0x232528)), (1.0, hex(0x1A1B1E))]);
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, Color32::BLACK));
}

/// Puits noir encastré : ombre dedans, reflet en bas (plus marqué sur l'argent).
pub fn well(p: &Painter, r: Rect, on_silver: bool) {
    p.rect_filled(r, 3.0, WELL_BG);
    p.line_segment([r.left_top() + vec2(2.0, 0.5), r.right_top() + vec2(-2.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
    let lip = if on_silver { Color32::from_white_alpha(140) } else { Color32::from_white_alpha(20) };
    p.line_segment([r.left_bottom() + vec2(2.0, 0.5), r.right_bottom() + vec2(-2.0, 0.5)], Stroke::new(1.0, lip));
}

/// Bandeau de section (« SORTIE », « MAÎTRE ») : gris foncé, texte en capitales.
pub fn band(p: &Painter, r: Rect, text: &str) {
    vgrad(p, r, &[(0.0, hex(0x3A3D41)), (1.0, hex(0x2D2F33))]);
    band_edges(p, r);
    p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, text, caps(13.0), hex(0xF4F5F6));
}

fn band_edges(p: &Painter, r: Rect) {
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, hex(0x2A2C2F)));
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, hex(0x1B1C1E)));
}

/// Bandeau d'une partie qui s'ouvre et se referme (« CHAÎNE », « DÉPARTS ») : chevron, titre, nombre.
pub fn band_fold(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, right: &str, open: bool) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), open, text));
    let p = ui.painter();
    let (a, b) = if resp.is_pointer_button_down_on() {
        (hex(0x36393D), hex(0x45484D))
    } else if resp.hovered() {
        (hex(0x5E6167), hex(0x4B4E53))
    } else {
        (hex(0x505358), hex(0x3E4145))
    };
    vgrad(p, r, &[(0.0, a), (1.0, b)]);
    band_edges(p, r);
    let c = pos2(r.left() + 13.0, r.center().y);
    let pts = if open { vec![c + vec2(-4.0, -2.0), c + vec2(0.0, 2.0), c + vec2(4.0, -2.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(2.0, 0.0), c + vec2(-2.0, 4.0)] };
    p.add(egui::Shape::line(pts, Stroke::new(1.8, INK_D)));
    p.text(pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, text, caps(13.0), hex(0xF4F5F6));
    p.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, right, caps(13.0), hex(0xD5D7DA));
    resp
}

/// Afficheur noir avec un texte clair.
pub fn lcd(p: &Painter, r: Rect, text: &str, color: Color32, size: f32, on_silver: bool) {
    well(p, r, on_silver);
    p.text(r.center(), Align2::CENTER_CENTER, text, caps(size), color);
}


// ---------------------------------------------------------------------------
// Boutons
// ---------------------------------------------------------------------------

pub enum Label<'a> {
    Text(&'a str),
    Power,
}

/// Bouton biseauté : clair sur l'argent, gris sur le sombre ; allumé = aplat de couleur qui brille.
pub fn button(ui: &mut egui::Ui, r: Rect, id: egui::Id, label: Label, lit: Option<Color32>, ink_lit: Color32, dark: bool, size: f32) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    let name = match &label {
        Label::Text(t) => t.to_string(),
        Label::Power => "Marche".to_string(),
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), lit.is_some(), &name));
    let p = ui.painter();
    let hov = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let ink = match lit {
        Some(c) if down => {
            vgrad_rounded(p, r, lerp(c, Color32::BLACK, 0.34), lerp(c, Color32::BLACK, 0.16));
            p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_black_alpha(140)), egui::StrokeKind::Inside);
            sunk(p, r);
            ink_lit
        }
        None if down => {
            let (a, b, edge, ink) = if dark { (hex(0x26282B), hex(0x34373B), hex(0x17181A), hex(0xECEDEF)) } else { (hex(0xA9ACB1), hex(0xC2C5C9), hex(0x6B6E73), hex(0x1C1D1F)) };
            vgrad_rounded(p, r, a, b);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
            sunk(p, r);
            ink
        }
        Some(c) => {
            p.rect_filled(r.expand(3.0), 6.0, c.gamma_multiply(0.18));
            let top = if hov { lerp(c, Color32::WHITE, 0.12) } else { c };
            let bot = c.gamma_multiply(0.86);
            vgrad_rounded(p, r, top, bot);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_black_alpha(140)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(110)));
            ink_lit
        }
        None if dark => {
            let (a, b) = if hov { (hex(0x6A6D72), hex(0x4A4D52)) } else { (hex(0x5A5D62), hex(0x3D4044)) };
            vgrad_rounded(p, r, a, b);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, hex(0x17181A)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(45)));
            hex(0xECEDEF)
        }
        None => {
            let (a, b) = if hov { (hex(0xFFFFFF), hex(0xD6D8DB)) } else { (hex(0xF4F5F6), hex(0xC8CACD)) };
            vgrad_rounded(p, r, a, b);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, hex(0x6B6E73)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::WHITE));
            hex(0x1C1D1F)
        }
    };
    match label {
        Label::Text(t) => {
            p.text(r.center(), Align2::CENTER_CENTER, t, caps(size), ink);
        }
        Label::Power => power_icon(p, r.center() + vec2(0.0, 0.5), (r.height() * 0.2).min(6.5), ink),
    }
    resp
}

/// Ombre du bord haut d'un bouton enfoncé.
fn sunk(p: &Painter, r: Rect) {
    vgrad(p, Rect::from_min_max(r.min + vec2(1.0, 1.0), pos2(r.right() - 1.0, r.top() + 6.0)), &[(0.0, Color32::from_black_alpha(120)), (1.0, Color32::TRANSPARENT)]);
}

/// Trait allumé au pied d'un bouton sombre : un réglage actif, sans l'éclat d'un état à surveiller.
pub fn active_bar(p: &Painter, r: Rect) {
    let b = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 6.0), pos2(r.right() - 8.0, r.bottom() - 3.0));
    p.rect_filled(b.expand(1.5), 3.0, Color32::from_white_alpha(36));
    p.rect_filled(b, 1.5, hex(0xF4F5F6));
}

/// Bouton sombre dont le texte a sa propre couleur (retirer : rouge).
pub fn button_ink(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, ink: Color32, size: f32) -> Response {
    button_ink_on(ui, r, id, text, ink, true, size)
}

/// Le même, sur l'argent (`dark` faux) ou sur le sombre.
pub fn button_ink_on(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, ink: Color32, dark: bool, size: f32) -> Response {
    let resp = button(ui, r, id, Label::Text(""), None, ink, dark, size);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, caps(size), ink);
    resp
}

/// Rectangle arrondi en dégradé vertical (deux couleurs) : aplat + reflet du haut.
pub fn vgrad_rounded(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    p.rect_filled(r, 4.0, bottom);
    let inner = Rect::from_min_max(r.min + vec2(1.0, 1.0), pos2(r.right() - 1.0, r.center().y + 2.0));
    vgrad(p, Rect::from_min_max(inner.min + vec2(2.0, 0.0), inner.max - vec2(2.0, 0.0)), &[(0.0, top), (1.0, lerp(top, bottom, 0.5))]);
    let low = Rect::from_min_max(pos2(r.left() + 3.0, r.center().y + 2.0), r.max - vec2(3.0, 2.0));
    if low.height() > 0.0 {
        vgrad(p, low, &[(0.0, lerp(top, bottom, 0.5)), (1.0, bottom)]);
    }
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// Rectangle à grand rayon en dégradé vertical, sans bord net sur les coins (un maillage en éventail).
pub fn round_grad(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    // Calé sur les pixels, comme le contour qui vient par-dessus.
    let r = r.round_to_pixels(p.pixels_per_point());
    let k = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let at = |y: f32| lerp(top, bottom, ((y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0));
    let mut m = Mesh::default();
    m.colored_vertex(r.center(), at(r.center().y));
    let corners = [(r.right() - k, r.top() + k, -90.0), (r.right() - k, r.bottom() - k, 0.0), (r.left() + k, r.bottom() - k, 90.0), (r.left() + k, r.top() + k, 180.0f32)];
    for (cx, cy, a0) in corners {
        for i in 0..=6 {
            let a = (a0 + 15.0 * i as f32).to_radians();
            let q = pos2(cx + k * a.cos(), cy + k * a.sin());
            m.colored_vertex(q, at(q.y));
        }
    }
    let n = m.vertices.len() as u32 - 1;
    for i in 1..=n {
        m.add_triangle(0, i, i % n + 1);
    }
    p.add(egui::Shape::mesh(m));
}

/// Arrondit après coup les coins d'une plaque : `bg` est la couleur derrière elle.
pub fn round_off(p: &Painter, r: Rect, k: f32, bg: Color32) {
    let r = r.round_to_pixels(p.pixels_per_point());
    let mut m = Mesh::default();
    for (c, o, a0) in [
        (r.left_top(), vec2(k, k), 180.0f32),
        (r.right_top(), vec2(-k, k), 270.0),
        (r.right_bottom(), vec2(-k, -k), 0.0),
        (r.left_bottom(), vec2(k, -k), 90.0),
    ] {
        let i0 = m.vertices.len() as u32;
        m.colored_vertex(c, bg);
        for i in 0..=5 {
            let a = (a0 + 18.0 * i as f32).to_radians();
            m.colored_vertex(c + o + vec2(a.cos(), a.sin()) * k, bg);
        }
        for i in 1..=5 {
            m.add_triangle(i0, i0 + i, i0 + i + 1);
        }
    }
    p.add(egui::Shape::mesh(m));
}

/// La marque : trois encres qui se calent. `k` = 1 : 21 px de large.
pub fn logo(p: &Painter, c: Pos2, k: f32) {
    for (d, col) in [(vec2(-3.5, -2.0), CYAN), (vec2(3.5, -2.0), MAGENTA), (vec2(0.0, 3.5), YELLOW)] {
        p.circle_filled(c + d * k, 7.0 * k, col.gamma_multiply(0.85));
    }
}

/// Symbole marche/arrêt.
pub fn power_icon(p: &Painter, c: Pos2, r: f32, color: Color32) {
    let pts: Vec<Pos2> = (0..=20)
        .map(|i| {
            // Le cercle s'ouvre en haut, là où passe le trait.
            let a = (-55.0 + 290.0 * i as f32 / 20.0f32).to_radians();
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.8, color)));
    p.line_segment([c - vec2(0.0, r + 1.5), c - vec2(0.0, r * 0.15)], Stroke::new(1.8, color));
}

/// Petite flèche vers le bas (liste déroulante).
pub fn caret(p: &Painter, c: Pos2, color: Color32) {
    p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.5, -2.5), c + vec2(4.5, -2.5), c + vec2(0.0, 3.0)], color, Stroke::NONE));
}

/// LED ronde.
pub fn led(p: &Painter, c: Pos2, r: f32, color: Color32, on: bool) {
    if on {
        // Halo fondu, pas un anneau.
        for (k, a) in [(2.3, 0.05), (1.9, 0.07), (1.5, 0.10)] {
            p.circle_filled(c, r * k, color.gamma_multiply(a));
        }
        p.circle_filled(c, r, color);
    } else {
        p.circle_filled(c, r, hex(0x3A3D41));
    }
}

/// LED éteinte : un anneau creux (contourné, caché).
pub fn led_off(p: &Painter, c: Pos2, r: f32) {
    p.circle_stroke(c, r - 0.5, Stroke::new(1.4, hex(0x7C8086)));
}

// ---------------------------------------------------------------------------
// Bouton rotatif
// ---------------------------------------------------------------------------

/// Bouton rotatif noir à pointeur blanc. `t` = position de 0 à 1, l'anneau part de `t0`.
/// Glisser vers le haut ou le bas, molette (un cran = `step`). Le double-clic est laissé à l'appelant.
pub fn knob(ui: &mut egui::Ui, r: Rect, id: egui::Id, t: &mut f32, t0: f32, ring: Color32, dark_bg: bool, step: f32) -> (bool, Response) {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let mut nt = *t;
    // Position exacte gardée pendant le glissé : l'appelant arrondit la valeur sans bloquer les petits gestes.
    let acc_id = id.with("acc");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(acc_id, *t));
    }
    if resp.dragged() {
        let acc = (ui.data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(*t) - resp.drag_delta().y / 220.0).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(acc_id, acc));
        nt = acc;
    }
    if resp.hovered() {
        let scroll = wheel(ui);
        if scroll != 0.0 {
            nt += scroll.signum() * step;
        }
    }
    nt = nt.clamp(0.0, 1.0);
    let changed = nt != *t;
    *t = nt;
    draw_knob(ui.painter(), r, *t, t0, ring, dark_bg, resp.hovered() || resp.dragged());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    (changed, resp)
}

/// Dessin d'un bouton rotatif : `t` = position (0 à 1), `t0` = départ de l'anneau.
pub fn draw_knob(p: &Painter, r: Rect, t: f32, t0: f32, ring: Color32, dark_bg: bool, hot: bool) {
    let c = r.center();
    let size = r.width().min(r.height()) - 12.0;
    let rad = size / 2.0;
    let ring_r = rad + 3.5;
    let ang = |t: f32| (135.0 + 270.0 * t).to_radians();
    let arc = |a: f32, b: f32| -> Vec<Pos2> {
        (0..=32)
            .map(|i| {
                let x = ang(a + (b - a) * i as f32 / 32.0);
                c + vec2(x.cos(), x.sin()) * ring_r
            })
            .collect()
    };
    p.add(egui::Shape::line(arc(0.0, 1.0), Stroke::new(2.6, if dark_bg { Color32::from_white_alpha(26) } else { Color32::from_black_alpha(56) })));
    let (a0, a1) = if t >= t0 { (t0, t) } else { (t, t0) };
    if a1 - a0 > 0.004 {
        p.add(egui::Shape::line(arc(a0, a1), Stroke::new(2.6, ring)));
    }
    // Corps : ombre, puis disques de plus en plus clairs vers le reflet en haut à gauche.
    p.circle_filled(c + vec2(0.0, 2.0), rad + 0.5, Color32::from_black_alpha(110));
    p.circle_filled(c, rad, hex(0x050506));
    p.circle_filled(c, rad - 1.0, hex(0x111213));
    p.circle_filled(c - vec2(rad * 0.10, rad * 0.14), rad * 0.78, hex(0x1C1D1F));
    p.circle_filled(c - vec2(rad * 0.20, rad * 0.30), rad * 0.45, if hot { hex(0x3A3C40) } else { hex(0x2B2C2F) });
    p.circle_stroke(c, rad - 0.5, Stroke::new(1.0, Color32::from_white_alpha(28)));
    let a = ang(t);
    let dir = vec2(a.cos(), a.sin());
    p.line_segment([c + dir * rad * 0.18, c + dir * rad * 0.80], Stroke::new(2.4, hex(0xF4F4F4)));
}

// ---------------------------------------------------------------------------
// Fader
// ---------------------------------------------------------------------------

/// Loi du fader : (dB, position depuis le haut). Plus de précision autour de 0 dB.
const FADER_LAW: [(f32, f32); 8] = [(12.0, 0.0), (6.0, 0.08), (0.0, 0.24), (-6.0, 0.40), (-12.0, 0.56), (-24.0, 0.76), (-48.0, 0.94), (-60.0, 1.0)];

pub fn fader_pos(db: f32) -> f32 {
    let db = db.clamp(-60.0, 12.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if db <= d0 && db >= d1 {
            return p0 + (p1 - p0) * (d0 - db) / (d0 - d1);
        }
    }
    1.0
}

pub fn fader_db(pos: f32) -> f32 {
    let pos = pos.clamp(0.0, 1.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if pos >= p0 && pos <= p1 {
            return d0 + (d1 - d0) * (pos - p0) / (p1 - p0);
        }
    }
    -60.0
}

/// Écrit un niveau en dB à la française : « −1,5 dB », « −∞ dB ».
pub fn db_text(db: f32) -> String {
    if db <= -59.95 {
        "−∞ dB".into()
    } else {
        format!("{} dB", format!("{:+.1}", db).replace('.', ",").replace('-', "−"))
    }
}

pub const FADER_W: f32 = 68.0;
const CAP_H: f32 = 46.0;

/// Vrai fader : graduation imprimée à gauche, fente noire, capuchon chromé à rainures.
/// `r` : 68 px de large. Glisser, cliquer, molette ; double-clic = 0 dB.
pub fn fader(ui: &mut egui::Ui, r: Rect, id: egui::Id, v: &mut f32, dark: bool) -> (bool, Response) {
    let usable = r.shrink2(vec2(0.0, CAP_H / 2.0 - 4.0));
    let hit = Rect::from_min_max(pos2(r.left() + 28.0, r.top()), r.max);
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        nv = fader_db(fader_pos(nv) + resp.drag_delta().y / usable.height());
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            let cap_y = usable.top() + fader_pos(nv) * usable.height();
            if (pp.y - cap_y).abs() > CAP_H / 2.0 {
                nv = fader_db((pp.y - usable.top()) / usable.height());
            }
        }
    }
    if resp.hovered() {
        let scroll = wheel(ui);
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
    let ink = if dark { SCALE_INK } else { INK_S };
    // Peu de place : les repères se raréfient, ils ne rapetissent pas ; le 0 et les bouts d'abord.
    let mut placed: Vec<f32> = Vec::new();
    for (db, t) in [(0.0, "0"), (-60.0, "−∞"), (12.0, "+12"), (-12.0, "−12"), (-24.0, "−24"), (-6.0, "−6"), (6.0, "+6"), (-48.0, "−48")] {
        let y = usable.top() + fader_pos(db) * usable.height();
        if placed.iter().any(|q| (q - y).abs() < 14.0) {
            continue;
        }
        placed.push(y);
        p.line_segment([pos2(r.left() + 26.0, y), pos2(r.left() + 30.0, y)], Stroke::new(if db == 0.0 { 2.0 } else { 1.0 }, ink));
        p.text(pos2(r.left() + 24.0, y), Align2::RIGHT_CENTER, t, caps(if t == "−∞" { 17.0 } else { 13.0 }), ink);
    }
    let slot = Rect::from_min_size(pos2(r.left() + 45.0, r.top()), vec2(6.0, r.height()));
    p.rect_filled(slot, 3.0, WELL_BG);
    p.line_segment([slot.left_bottom() + vec2(1.0, 0.5), slot.right_bottom() + vec2(-1.0, 0.5)], Stroke::new(1.0, if dark { Color32::from_white_alpha(20) } else { Color32::from_white_alpha(140) }));
    let y = usable.top() + fader_pos(*v) * usable.height();
    let cap = Rect::from_min_size(pos2(r.left() + 31.0, y - CAP_H / 2.0), vec2(34.0, CAP_H));
    let hot = resp.hovered() || resp.dragged();
    chrome_cap(p, cap, hot, vec2(0.0, 4.0));
    for dy in [9.0, CAP_H - 9.0] {
        p.line_segment([pos2(cap.left() + 4.0, cap.top() + dy), pos2(cap.right() - 4.0, cap.top() + dy)], Stroke::new(1.0, Color32::from_black_alpha(64)));
    }
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    (changed, resp)
}

pub const HFADER_H: f32 = 46.0;
const HCAP_W: f32 = 34.0;

/// Fader couché, avec sa graduation dessous. `r` : 46 px de haut. Mêmes gestes que le fader droit :
/// glisser, cliquer, molette ; double-clic = 0 dB.
pub fn hfader(ui: &mut egui::Ui, r: Rect, id: egui::Id, v: &mut f32) -> (bool, Response) {
    let (x0, usable) = (r.left() + HCAP_W / 2.0, (r.width() - HCAP_W).max(1.0));
    let at = |db: f32| x0 + (1.0 - fader_pos(db)) * usable;
    let resp = ui.interact(Rect::from_min_size(r.min, vec2(r.width(), 26.0)), id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        nv = fader_db(fader_pos(nv) - resp.drag_delta().x / usable);
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            if (pp.x - at(nv)).abs() > HCAP_W / 2.0 {
                nv = fader_db(1.0 - (pp.x - x0) / usable);
            }
        }
    }
    if resp.hovered() {
        let scroll = wheel(ui);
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
    well(p, Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 9.0), pos2(r.right() - 8.0, r.top() + 15.0)), false);
    // Peu de place : les repères se raréfient, le 0 et les bouts d'abord.
    let mut placed: Vec<(f32, f32)> = Vec::new();
    for (db, t) in [(0.0, "0"), (-60.0, "−∞"), (12.0, "+12"), (-12.0, "−12"), (-24.0, "−24"), (-6.0, "−6")] {
        let (x, half) = (at(db), if db == 0.0 { 5.0 } else { 13.0 });
        if placed.iter().any(|(q, h)| (q - x).abs() < half + h + 5.0) {
            continue;
        }
        placed.push((x, half));
        p.line_segment([pos2(x, r.top() + 24.0), pos2(x, r.top() + 30.0)], Stroke::new(1.0, SCALE_INK));
        p.text(pos2(x, r.top() + 37.5), Align2::CENTER_CENTER, t, caps(if t == "−∞" { 16.0 } else { 13.0 }), SCALE_INK);
    }
    let cap = Rect::from_min_size(pos2(at(*v) - HCAP_W / 2.0, r.top()), vec2(HCAP_W, 24.0));
    let hot = resp.hovered() || resp.dragged();
    chrome_cap(p, cap, hot, vec2(0.0, 3.0));
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    (changed, resp)
}

/// Capuchon chromé, un trait noir au milieu ; `shadow` : décalage de son ombre.
fn chrome_cap(p: &Painter, cap: Rect, hot: bool, shadow: egui::Vec2) {
    p.rect_filled(cap.translate(shadow).expand(1.0), 4.0, Color32::from_black_alpha(90));
    let lift = if hot { 1.06 } else { 1.0 };
    let g = |c: u32| {
        let c = hex(c);
        Color32::from_rgb((c.r() as f32 * lift).min(255.0) as u8, (c.g() as f32 * lift).min(255.0) as u8, (c.b() as f32 * lift).min(255.0) as u8)
    };
    let cap = cap.round_to_pixels(p.pixels_per_point());
    let stops = [(0.0, 0xFBFBFB), (0.14, 0xD9DADC), (0.36, 0xA3A5A9), (0.48, 0x6E7074), (0.495, 0x2A2B2D), (0.505, 0x2A2B2D), (0.52, 0x6E7074), (0.66, 0xB4B6B9), (0.88, 0xE9EAEB), (1.0, 0xC2C3C6)].map(|(t, c)| (t, g(c)));
    // Trois fois le même dégradé, rogné en marches d'escalier : les coins sont ronds.
    for (dx, dy) in [(3.0, 0.0), (1.0, 1.0), (0.0, 3.0)] {
        let q = p.with_clip_rect(cap.shrink2(vec2(dx, dy)).intersect(p.clip_rect()));
        if cap.width() > cap.height() {
            hgrad(&q, cap, &stops);
        } else {
            vgrad(&q, cap, &stops);
        }
    }
    p.rect_stroke(cap, 3.0, Stroke::new(1.0, Color32::from_black_alpha(90)), egui::StrokeKind::Inside);
}

// ---------------------------------------------------------------------------
// Vumètre D
// ---------------------------------------------------------------------------

/// Le rouge commence là sur tous les vumètres (choix du 28/12).
const RED_DB: f32 = -3.0;
/// Fin du vert (−12) et fin du jaune (`RED_DB`), en part de la hauteur (depuis le bas).
const ZG: f32 = 0.70;
const ZY: f32 = 0.935;
/// Graduation : dB sous 0 dBFS → position depuis le bas.
const SCALE: [(f32, &str); 10] = [(0.0, "0"), (-3.0, "3"), (-6.0, "6"), (-9.0, "9"), (-12.0, "12"), (-18.0, "18"), (-24.0, "24"), (-36.0, "36"), (-48.0, "48"), (-60.0, "60")];

/// Position d'un niveau sur le vumètre (0 en bas, 1 en haut), même loi que la graduation.
pub fn meter_t(db: f32) -> f32 {
    const PTS: [(f32, f32); 10] = [(0.0, 1.0), (-3.0, 0.935), (-6.0, 0.87), (-9.0, 0.80), (-12.0, 0.70), (-18.0, 0.58), (-24.0, 0.46), (-36.0, 0.30), (-48.0, 0.16), (-60.0, 0.03)];
    if db >= 0.0 {
        return 1.0;
    }
    for w in PTS.windows(2) {
        let ((d0, t0), (d1, t1)) = (w[0], w[1]);
        if db <= d0 && db >= d1 {
            return t0 + (t1 - t0) * (d0 - db) / (d0 - d1);
        }
    }
    0.0
}

fn zone(t: f32, lit: bool) -> Color32 {
    let c = if t > ZY { RED } else if t > ZG { hex(0xF2D21B) } else { hex(0x2BD866) };
    if lit {
        c
    } else {
        c.gamma_multiply(0.17)
    }
}

/// Rectangle plein, sans lissage, ajouté à un maillage.
fn quad(m: &mut Mesh, r: Rect, c: Color32) {
    let b = m.vertices.len() as u32;
    for p in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
        m.colored_vertex(p, c);
    }
    m.add_triangle(b, b + 1, b + 2);
    m.add_triangle(b, b + 2, b + 3);
}

/// Barres à LED couchées, sans puits : une par niveau (dB), séparées de 3 px, avec leur trait de crête.
/// `step` : largeur d'une LED et de son écart.
pub fn level_bars(p: &Painter, r: Rect, levels: &[(f32, f32)], step: f32) {
    let n = levels.len().max(1) as f32;
    let bh = ((r.height() - 3.0 * (n - 1.0)) / n).round();
    let mut mesh = Mesh::default();
    for (j, (db, hold)) in levels.iter().enumerate() {
        let y0 = (r.top() + j as f32 * (bh + 3.0)).round();
        let lvl = meter_t(*db);
        let mut x = r.left().round();
        while x + step - 1.0 <= r.right() {
            let t = (x + (step - 1.0) / 2.0 - r.left()) / r.width();
            quad(&mut mesh, Rect::from_min_max(pos2(x, y0), pos2(x + step - 1.0, y0 + bh)), zone(t, t <= lvl));
            x += step;
        }
        if *hold > widgets::METER_FLOOR {
            let pk = meter_t(*hold);
            let px = (r.left() + r.width() * pk).round().clamp(r.left() + 3.0, r.right());
            quad(&mut mesh, Rect::from_min_max(pos2(px - 3.0, y0), pos2(px, y0 + bh)), zone(pk, true));
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Graduation d'une barre couchée de largeur `w` : jamais deux chiffres l'un sur l'autre.
pub fn level_scale(p: &Painter, x: f32, y: f32, w: f32, size: f32) {
    let mut last = f32::MAX;
    for db in [0.0, -3.0, -6.0, -12.0, -24.0, -48.0] {
        let at = meter_t(db) * w;
        if last - at < size * 1.7 {
            continue;
        }
        last = at;
        let c = pos2(x + at.min(w - size * 0.35), y);
        p.text(c, Align2::CENTER_CENTER, format!("{}", -db as i32), caps(size), if db > RED_DB { RED_SOFT } else { SCALE_INK });
    }
}

/// Crête en chiffres : « −5,1 », « 0,0 », « −∞ ».
pub fn peak_text(db: f32) -> String {
    if db <= widgets::METER_FLOOR {
        "−∞".into()
    } else if db > -0.05 && db < 0.05 {
        "0,0".into()
    } else {
        format!("{db:+.1}").replace('.', ",").replace('-', "−")
    }
}

/// Vumètre horizontal à LED dans un puits : une barre (mono) ou deux (gauche, droite), chacune
/// avec son trait de crête, en dB.
pub fn hmeter(p: &Painter, r: Rect, levels: &[(f32, f32)], on_silver: bool) {
    well(p, r, on_silver);
    let inner = r.shrink(2.0);
    let n = levels.len().max(1) as f32;
    let bh = ((inner.height() - (n - 1.0)) / n).max(1.0);
    let mut mesh = Mesh::default();
    for (j, (db, hold)) in levels.iter().enumerate() {
        let y0 = (inner.top() + j as f32 * (bh + 1.0)).round();
        let y1 = (y0 + bh).round().max(y0 + 1.0);
        let lvl = meter_t(*db);
        let mut x = inner.left().round();
        while x + 2.0 <= inner.right() {
            let t = (x + 1.0 - inner.left()) / inner.width();
            quad(&mut mesh, Rect::from_min_max(pos2(x, y0), pos2(x + 2.0, y1)), zone(t, t <= lvl));
            x += 3.0;
        }
        if *hold > widgets::METER_FLOOR {
            let pk = meter_t(*hold);
            let px = (inner.left() + inner.width() * pk).round().clamp(inner.left() + 1.0, inner.right() - 1.0);
            quad(&mut mesh, Rect::from_min_max(pos2(px - 1.0, y0), pos2(px + 1.0, y1)), zone(pk, true));
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Vumètre vertical à LED d'un seul canal, dans un puits, avec son trait de crête (en dB).
pub fn vmeter(p: &Painter, r: Rect, (db, hold): (f32, f32)) {
    well(p, r, false);
    let inner = r.shrink(2.0);
    let lvl = meter_t(db);
    let mut mesh = Mesh::default();
    let (xl, xr) = (inner.left().round(), inner.right().round());
    let bottom = inner.bottom().round();
    let h = inner.height().max(1.0);
    let mut y = bottom;
    while y - 2.0 >= inner.top() {
        let t = (bottom - y + 1.0) / h;
        quad(&mut mesh, Rect::from_min_max(pos2(xl, y - 2.0), pos2(xr, y)), zone(t, t <= lvl));
        y -= 3.0;
    }
    if hold > widgets::METER_FLOOR {
        let pk = meter_t(hold);
        let py = (bottom - h * pk).round().clamp(inner.top() + 1.0, bottom - 1.0);
        quad(&mut mesh, Rect::from_min_max(pos2(xl, py - 1.0), pos2(xr, py + 1.0)), zone(pk, true));
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Repère de défilement toujours visible, à droite d'une liste (le thème cache les barres d'egui).
pub fn scroll_mark(p: &Painter, track: Rect, off: f32, view_h: f32, content_h: f32) {
    if content_h <= view_h + 0.5 {
        return;
    }
    let hh = (track.height() * view_h / content_h).clamp(24.0_f32.min(track.height()), track.height());
    let y = track.top() + (track.height() - hh) * (off / (content_h - view_h).max(1.0)).clamp(0.0, 1.0);
    p.rect_filled(Rect::from_min_size(pos2(track.left(), y), vec2(track.width(), hh)), 2.0, hex(0x8C9096));
}

/// Afficheur réglable (volume en dB) : glisser vers le haut ou le bas, ou molette (0,5 dB par cran).
/// Le double-clic est laissé à l'appelant.
pub fn drag_lcd(ui: &mut egui::Ui, r: Rect, id: egui::Id, v: &mut f32, min: f32, max: f32, color: Color32, size: f32) -> (bool, Response) {
    let (changed, resp) = drag_db(ui, r, id, v, min, max);
    let p = ui.painter();
    lcd(p, r, &db_text(*v), color, size, false);
    if resp.hovered() || resp.dragged() {
        p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
    }
    (changed, resp)
}

/// Réglage d'une valeur en dB sans dessin : glisser vers le haut ou le bas, ou molette (0,5 dB par cran).
pub fn drag_db(ui: &mut egui::Ui, r: Rect, id: egui::Id, v: &mut f32, min: f32, max: f32) -> (bool, Response) {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let acc_id = id.with("acc");
    let mut nv = *v;
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(acc_id, *v));
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        let acc = (ui.data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(*v) + (d.x - d.y) * 0.1).clamp(min, max);
        ui.data_mut(|d| d.insert_temp(acc_id, acc));
        nv = (acc * 2.0).round() / 2.0;
    }
    if resp.hovered() {
        let scroll = wheel(ui);
        if scroll != 0.0 {
            nv = ((nv + scroll.signum() * 0.5) * 2.0).round() / 2.0;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    nv = nv.clamp(min, max);
    let changed = nv != *v;
    *v = nv;
    (changed, resp)
}

/// Panneau anthracite à coins ronds, posé avec une ombre (afficheurs, cartes du routing).
pub fn dark_panel(p: &Painter, r: Rect) {
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 6.0, Color32::from_black_alpha(110));
    p.rect_filled(r, 6.0, hex(0x26282C));
    hgrad(p, r.shrink2(vec2(5.0, 0.0)), &[(0.0, hex(0x2E3034)), (0.08, hex(0x33363A)), (0.5, hex(0x2E3034)), (0.92, hex(0x323539)), (1.0, hex(0x2C2E32))]);
    p.rect_stroke(r, 6.0, Stroke::new(1.0, Color32::from_black_alpha(150)), egui::StrokeKind::Inside);
}

/// Prise jack en métal ; anneau de couleur pour les racks.
pub fn jack(p: &Painter, c: Pos2, ring: Option<Color32>) {
    p.circle_filled(c + vec2(0.0, 1.5), 10.5, Color32::from_black_alpha(150));
    if let Some(col) = ring {
        p.circle_filled(c, 15.0, col.gamma_multiply(0.2));
        p.circle_filled(c, 12.0, col);
    }
    p.circle_filled(c, 10.0, hex(0x5A5D62));
    p.circle_filled(c, 8.6, hex(0x9A9DA2));
    p.circle_filled(c, 6.6, hex(0xE9EAEB));
    p.circle_filled(c, 4.4, hex(0x8E9196));
    p.circle_filled(c, 3.6, hex(0x050506));
}

/// Interrupteur à glissière : vert allumé, puits sombre éteint.
pub fn switch(ui: &mut egui::Ui, r: Rect, id: egui::Id, on: bool) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let rad = r.height() / 2.0;
    if on {
        p.rect_filled(r, rad, hex(0x1FB84E));
        p.rect_filled(Rect::from_min_max(r.min + vec2(rad * 0.6, 2.0), pos2(r.right() - rad * 0.6, r.center().y)), rad * 0.5, Color32::from_white_alpha(28));
    } else {
        p.rect_filled(r, rad, WELL_BG);
    }
    p.rect_stroke(r, rad, Stroke::new(1.0, Color32::from_black_alpha(140)), egui::StrokeKind::Inside);
    let c = pos2(if on { r.right() - rad } else { r.left() + rad }, r.center().y);
    p.circle_filled(c + vec2(0.0, 1.5), rad - 3.0, Color32::from_black_alpha(120));
    p.circle_filled(c, rad - 3.0, if on { hex(0xE4E5E7) } else { hex(0x8C9096) });
    p.circle_filled(c - vec2(0.0, (rad - 3.0) * 0.35), (rad - 3.0) * 0.55, if on { hex(0xFBFBFB) } else { hex(0x9EA2A8) });
    if resp.hovered() {
        p.rect_stroke(r.expand(1.0), rad + 1.0, Stroke::new(1.0, Color32::from_white_alpha(50)), egui::StrokeKind::Outside);
    }
    resp
}

/// Mesures d'un vumètre complet : largeur d'une barre et de la graduation, taille de la crête en
/// chiffres, pas des LED, hauteur de l'afficheur de crête.
#[derive(Clone, Copy)]
pub struct MeterSize {
    bar: f32,
    scale: f32,
    digits: f32,
    led: f32,
    head: f32,
}
/// Dans une tranche, à côté du fader ; en grand au-dessus d'une sortie ; celui du maître.
pub const METER_STRIP: MeterSize = MeterSize { bar: 7.0, scale: 20.0, digits: 13.0, led: 3.0, head: 20.0 };
pub const METER_BIG: MeterSize = MeterSize { bar: 26.0, scale: 22.0, digits: 20.0, led: 4.0, head: 24.0 };
pub const METER_MASTER: MeterSize = MeterSize { bar: 12.0, scale: 22.0, digits: 15.0, led: 3.0, head: 20.0 };

impl MeterSize {
    pub fn width(&self) -> f32 {
        2.0 * self.bar + self.scale + 14.0
    }
}

/// Vumètre complet dans un puits : crête en chiffres en haut, LED de saturation, une barre (mono)
/// ou deux (gauche, droite) à LED fines (éteintes visibles), graduation au milieu ou à droite.
/// `live` faux : l'audio est arrêté, rien ne s'allume.
pub fn meter(p: &Painter, r: Rect, states: &[&MeterState], z: MeterSize, on_silver: bool, live: bool) {
    well(p, r, on_silver);
    let bw = if states.len() > 1 { z.bar } else { r.width() - 14.0 - z.scale };
    let xs = [r.left() + 5.0, r.right() - 5.0 - z.bar];
    let cx = if states.len() > 1 { r.center().x } else { r.right() - 5.0 - z.scale / 2.0 };
    // Crête en chiffres : sur fond rouge tant qu'une saturation n'est pas effacée.
    let hold = if live { states.iter().map(|m| m.digits).fold(-120.0, f32::max) } else { -120.0 };
    let clip = live && states.iter().any(|m| m.clip);
    let ro = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(r.width() - 8.0, z.head));
    if clip {
        p.rect_filled(ro, 2.0, RED);
    }
    let size = if hold <= widgets::METER_FLOOR { z.digits + 6.0 } else { z.digits };
    p.text(ro.center(), Align2::CENTER_CENTER, peak_text(hold), caps(size), if clip { INK } else { LCD });
    let led_h = 6.0;
    let top = ro.bottom() + 6.0;
    let btop = top + led_h + 4.0;
    let bh = r.bottom() - 4.0 - btop;
    if bh < 12.0 {
        return;
    }
    for (m, x) in states.iter().zip(xs) {
        let cl = Rect::from_min_size(pos2(x, top), vec2(bw, led_h));
        if live && m.clip {
            p.rect_filled(cl.expand(2.0), 2.0, RED.gamma_multiply(0.25));
        }
        p.rect_filled(cl, 1.0, if live && m.clip { RED } else { hex(0x3A1714) });
        // LED : allumées, puis 1 px de séparation, en un seul maillage net (sans lissage des bords,
        // qui éclaircirait les LED éteintes en se chevauchant).
        let lvl = if live { meter_t(m.level) } else { 0.0 };
        let pk = if live && m.hold > widgets::METER_FLOOR { meter_t(m.hold) } else { 0.0 };
        let mut mesh = Mesh::default();
        let (xl, xr) = (x.round(), (x + bw).round());
        let bottom = (btop + bh).round();
        let lit_h = z.led - 1.0;
        let mut y = bottom;
        while y - lit_h >= btop {
            let t = (bottom - y + lit_h / 2.0) / bh;
            quad(&mut mesh, Rect::from_min_max(pos2(xl, y - lit_h), pos2(xr, y)), zone(t, t <= lvl));
            y -= z.led;
        }
        if pk > 0.0 {
            let py = (btop + bh * (1.0 - pk)).round();
            quad(&mut mesh, Rect::from_min_max(pos2(xl, py - 1.0), pos2(xr, py + 1.0)), zone(pk, true));
        }
        p.add(egui::Shape::mesh(mesh));
    }
    // Graduation : jamais deux chiffres l'un sur l'autre, jamais plus petits.
    let mut last = -99.0;
    for (db, t) in SCALE {
        let y = (1.0 - meter_t(db)) * bh;
        if y - last < 13.0 || (bh < 150.0 && !matches!(t, "0" | "6" | "12" | "24" | "48")) {
            continue;
        }
        last = y;
        let cy = btop + y.min(bh - 6.0);
        p.text(pos2(cx, cy), Align2::CENTER_CENTER, t, caps(13.0), if db > RED_DB { RED_SOFT } else { SCALE_INK });
    }
}

#[cfg(test)]
mod tests {
    use super::{db_text, fader_db, fader_pos, meter_t, peak_text, zone, RED, RED_DB, ZG, ZY};

    #[test]
    fn red_starts_at_minus_three_on_every_meter() {
        assert_eq!(RED_DB, -3.0);
        assert!((meter_t(RED_DB) - ZY).abs() < 1e-6 && (meter_t(-12.0) - ZG).abs() < 1e-6);
        assert_ne!(zone(meter_t(-3.1), true), RED);
        assert_eq!(zone(meter_t(-2.9), true), RED);
    }

    #[test]
    fn fader_law_round_trips() {
        for db in [12.0, 6.0, 3.0, 0.0, -1.5, -6.0, -18.0, -40.0, -60.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 0.01, "{db} dB");
        }
        assert_eq!(fader_pos(0.0), 0.24);
        assert!(fader_pos(-6.0) > fader_pos(0.0), "plus bas = moins fort");
    }

    #[test]
    fn meter_scale_and_db_text() {
        assert_eq!(meter_t(0.0), 1.0);
        assert!((meter_t(-12.0) - 0.70).abs() < 1e-6);
        assert!(meter_t(-6.0) > meter_t(-12.0));
        assert_eq!(meter_t(-90.0), 0.0);
        assert_eq!(db_text(-1.5), "−1,5 dB");
        assert_eq!(db_text(4.0), "+4,0 dB");
        assert_eq!(db_text(-60.0), "−∞ dB");
        assert_eq!([peak_text(-5.1), peak_text(0.02), peak_text(1.3), peak_text(-90.0)], ["−5,1", "0,0", "+1,3", "−∞"]);
    }
}

/// Molette sur un réglage : un cran à la fois, et la page ne défile pas en même temps.
fn wheel(ui: &egui::Ui) -> f32 {
    ui.input_mut(|i| {
        let notch: f32 = i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum();
        i.smooth_scroll_delta = egui::Vec2::ZERO;
        notch
    })
}
