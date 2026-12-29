//! Page Rack (planches validées le 28/12) : à gauche tous les racks et la bibliothèque de plugins ;
//! au centre le rack choisi, sa plaque de couleur puis un seul meuble (entrée, une unité en argent
//! par plugin, sortie) ; à droite l'unité choisie. Le menu cache chaque colonne.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder};

use super::console::{ms_text, rack_tag, Menu, Tag, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::regie::{family, family_rank};
use super::ua::{self, caps, hex, Course, Label};
use super::{Action, App};
use crate::control::{self, Target};
use crate::engine;
use crate::rack::{Gain, Place, Switch};
use crate::session::{OutPair, RackConfig, Scope};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{self, Hint};
use crate::vst::module::ClassEntry;

/// Plugin du rack que l'on fait glisser pour le déplacer : son identifiant et son nom.
#[derive(Clone)]
struct UnitDrag(u64, String);

pub(super) const SEC_INK: Color32 = ua::INK_D3;
/// Encre secondaire sur l'argent.
const INK_SILVER: Color32 = ua::KEY;
/// Cyan lisible sur le noir.
const CYAN_INK: Color32 = hex(0x6FD3FF);

pub(super) fn regular(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Proportional)
}

/// Hauteur du titre d'un panneau, avec ses boutons à droite.
pub(super) const HEAD: f32 = 46.0;

/// Le premier de ces textes qui tient en entier dans `room`, du plus long au plus court ; aucun : rien.
pub(super) fn first_fit<'a>(p: &Painter, texts: &[&'a str], f: &FontId, room: f32) -> &'a str {
    texts.iter().find(|t| p.layout_no_wrap(t.to_string(), f.clone(), LIT).size().x <= room).copied().unwrap_or("")
}

/// Titre d'un panneau, et ce qu'il compte. Rend son bord droit.
pub(super) fn panel_title(p: &Painter, r: Rect, title: &str, count: &str) -> f32 {
    let t = p.text(pos2(r.left() + 14.0, r.top() + HEAD / 2.0), Align2::LEFT_CENTER, title, caps(14.0), ua::INK_D);
    let c = p.text(pos2(t.right() + 10.0, t.center().y), Align2::LEFT_CENTER, count, caps(14.0), ua::SOFT);
    if count.is_empty() { t.right() } else { c.right() }
}

/// Plaque d'argent d'un rack, sur une ligne : sa couleur, son nom, et `info` à droite.
pub(super) fn rack_plate(p: &Painter, b: Rect, name: &str, color: Color32, info: &str, hot: bool) {
    p.rect_filled(b.translate(vec2(0.0, 1.5)), 4.0, Color32::from_black_alpha(110));
    p.rect_filled(b, 4.0, ua::SILVER_LOW);
    p.rect_filled(b.shrink(1.0), 3.0, if hot { hex(0xDDDFE2) } else { ua::SILVER });
    p.rect_filled(Rect::from_min_size(b.min, vec2(7.0, b.height())), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, color);
    let info = p.text(pos2(b.right() - 9.0, b.center().y), Align2::RIGHT_CENTER, info, regular(13.0), ua::KEY);
    let f = FontId::new(15.0, strong());
    let x = b.left() + 15.0;
    p.text(pos2(x, b.center().y), Align2::LEFT_CENTER, fit(p, name, &f, info.left() - 8.0 - x), f, ua::INK);
}

/// Titre d'une colonne de la page Rack.
fn heading(p: &Painter, r: Rect, left: &str, right: &str) {
    p.text(r.left_center(), Align2::LEFT_CENTER, left, caps(13.0), ua::SCALE_INK);
    if !right.is_empty() {
        p.text(r.right_center(), Align2::RIGHT_CENTER, right, caps(13.0), ua::SCALE_INK);
    }
}

/// Bouton gris sur fond sombre, grisé quand il ne fait rien.
pub(super) fn dark_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, enabled: bool, size: f32) -> egui::Response {
    let resp = ua::button(ui, r, id, Label::Text(text), None, LIT_INK, true, size);
    if !enabled {
        ua::dim(ui, r, &resp, text);
    }
    resp
}

/// Vis de façade.
fn screw(p: &Painter, c: Pos2) {
    p.circle_filled(c, 4.5, ua::EDGE_HOT);
    p.circle_filled(c - vec2(0.4, 0.5), 3.8, ua::INK_D3);
    p.circle_filled(c - vec2(1.2, 1.4), 2.0, ua::PALE_TOP);
    let a = 30f32.to_radians();
    let d = vec2(a.cos(), -a.sin()) * 3.4;
    p.line_segment([c - d, c + d], Stroke::new(1.0, Color32::from_black_alpha(130)));
}

fn width(p: &Painter, text: &str, font: &FontId) -> f32 {
    p.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x
}

/// Étiquette de famille (« DYN », « EQ ») sur un aplat sombre.
fn code_tag(p: &Painter, left_center: Pos2, code: &str, w: f32) -> Rect {
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 10.0), vec2(w, 20.0));
    p.rect_filled(r, 3.0, ua::DARK);
    p.text(r.center(), Align2::CENTER_CENTER, code, caps(13.0), ua::INK_D);
    r
}

/// Un état en toutes lettres : texte, fond, contour, encre (voir `Tag::look`).
pub(super) type Look = (&'static str, Color32, Option<Color32>, Color32);
const FAULTED: Look = ("EN ERREUR", ua::RED, None, ua::INK);
const INVALID: Look = ("VALEURS INVALIDES", ua::AMBER, None, ua::INK);
const MISSING: Look = ("INTROUVABLE", ua::AMBER, None, ua::INK);
const ASIDE: Look = ("MIS DE CÔTÉ", ua::AMBER, None, ua::INK);

pub(super) fn look_w(p: &Painter, l: Look, size: f32, pad: f32) -> f32 {
    (width(p, l.0, &caps(size)) + 2.0 * pad).ceil()
}

pub(super) fn draw_look(p: &Painter, r: Rect, (text, fill, edge, ink): Look, size: f32) {
    p.rect_filled(r, 3.0, fill);
    if let Some(c) = edge {
        p.rect_stroke(r, 3.0, Stroke::new(2.0, c), StrokeKind::Inside);
    }
    p.text(r.center(), Align2::CENTER_CENTER, text, caps(size), ink);
}

pub(super) fn dashed(p: &Painter, r: Rect, c: Color32) {
    p.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], Stroke::new(1.0, c), 3.0, 2.0));
}

/// Barres à LED fines dans leur puits : 3 px allumés, 1 px d'écart.
fn led_bars(p: &Painter, r: Rect, pad: f32, levels: &[(f32, f32)], on_silver: bool) {
    ua::well(p, r, on_silver);
    ua::level_bars(p, r.shrink(pad), levels, 4.0);
}

fn plugins_text(n: usize) -> String {
    match n {
        0 => "vide".into(),
        1 => "1 plugin".into(),
        _ => format!("{n} plugins"),
    }
}

/// Le nom qui suit la souris pendant qu'on fait glisser un plugin.
fn drag_ghost(ctx: &egui::Context, name: &str) {
    let Some(pos) = ctx.pointer_interact_pos() else { return };
    let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("baie_drag")));
    let g = lp.layout_no_wrap(name.to_string(), FontId::new(16.0, strong()), ua::INK);
    let r = Rect::from_min_size(pos + vec2(14.0, 16.0), vec2(g.size().x + 28.0, 34.0));
    lp.rect_filled(r.translate(vec2(0.0, 6.0)).expand(2.0), 6.0, Color32::from_black_alpha(110));
    lp.rect_filled(r, 4.0, ua::LIT);
    lp.galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, ua::INK);
}

// ---------------------------------------------------------------------------
// Ce qui tient dans la fenêtre
// ---------------------------------------------------------------------------

/// Colonnes de part et d'autre du rack (0 : cachée).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cols {
    left: f32,
    right: f32,
}

/// Le rack garde au moins 500 px : la colonne de droite s'efface la première.
fn cols(w: f32, show: [bool; 3]) -> Cols {
    let narrow = w < 1400.0;
    let left = if !show[0] && !show[1] { 0.0 } else if narrow { 240.0 } else { 270.0 };
    let right = if narrow { 300.0 } else { 350.0 };
    Cols { left, right: if show[2] && w - NAV_W - left - right >= 500.0 { right } else { 0.0 } }
}

/// Liste des racks : hauteur d'une ligne, écart, hauteur visible.
fn list_fit(inner_h: f32, n: usize, small: bool, lib: bool) -> (f32, f32, f32) {
    let n = n.max(1) as f32;
    let (row, gap) = if small { (38.0, 4.0) } else { (48.0, 5.0) };
    // Avec la bibliothèque : son titre, sa recherche, ses deux boutons et au moins ces familles restent visibles.
    let families = if small { 4.0 } else { 3.0 };
    let room = inner_h - LIST_TOP - if lib { list_gap(small) + 32.0 + 40.0 + 36.0 + families * 32.0 } else { 0.0 };
    let (row, gap) = if lib { (row, gap) } else { ((room / n - 6.0).clamp(row, 64.0), 6.0) };
    let seen = ((room + gap) / (row + gap)).floor().clamp(1.0, n);
    (row, gap, seen * (row + gap) - gap)
}
/// Titre « RACKS », et l'écart avant la bibliothèque.
const LIST_TOP: f32 = 28.0;
fn list_gap(small: bool) -> f32 {
    if small { 10.0 } else { 16.0 }
}

/// Unités du rack : hauteur, écart, et hauteur de la ligne « + PLUGIN ».
/// Elles se resserrent avant de défiler ; un rack de 24 U est serré d'office.
fn unit_fit(free: f32, n: usize, units: usize, small: bool) -> (f32, f32, f32) {
    let tight = units >= 24;
    let gap = if small || tight { 4.0 } else { 5.0 };
    let (sizes, add): (&[f32], f32) = if tight {
        (&[40.0], 50.0)
    } else if small {
        (&[46.0, 42.0, 40.0], 44.0)
    } else {
        (&[56.0, 50.0, 46.0, 40.0], 50.0)
    };
    let used = |u: f32| n as f32 * (u + gap);
    let min_add = 34.0;
    let u = sizes.iter().copied().find(|u| used(*u) + min_add <= free).unwrap_or(40.0);
    (u, gap, (free - used(u)).clamp(min_add, add))
}

/// Colonne de l'unité choisie : montrer la latence et la charge ? la remarque sur les scènes ? et la
/// hauteur de la liste des scènes, en lignes entières. `room` : place pour ces trois-là.
fn side_fit(room: f32, stats_h: f32, note_h: f32, scenes: usize, row: f32) -> (bool, bool, f32) {
    let wanted = scenes.min(3) as f32 * row;
    let stats = room >= stats_h + note_h + wanted;
    let room = room - if stats { stats_h } else { 0.0 };
    let note = room >= note_h + scenes.min(1) as f32 * row;
    let room = room - if note { note_h } else { 0.0 };
    (stats, note, (room / row).floor().clamp(0.0, scenes as f32) * row)
}

/// Une famille de la bibliothèque (un type ou une marque) et ses plugins.
pub(super) struct Family {
    key: String,
    label: String,
    plugins: Vec<ClassEntry>,
}

/// Les plugins qui répondent à la recherche `f` (en minuscules), par type ou par marque.
fn library(classes: &[ClassEntry], f: &str, by_vendor: bool) -> Vec<Family> {
    let mut out: Vec<Family> = Vec::new();
    let has = |t: &str| t.to_lowercase().contains(f);
    for c in classes.iter().filter(|c| f.is_empty() || has(&c.name) || has(&c.vendor) || has(&c.sub_categories)) {
        let (key, label) = if by_vendor {
            let v = if c.vendor.is_empty() { "Éditeur inconnu" } else { &c.vendor };
            (v, v)
        } else {
            family(&c.sub_categories, &c.name)
        };
        match out.iter_mut().find(|g| g.key == key) {
            Some(g) => g.plugins.push(c.clone()),
            None => out.push(Family { key: key.to_string(), label: label.to_string(), plugins: vec![c.clone()] }),
        }
    }
    if by_vendor {
        out.sort_by_key(|g| g.key.to_lowercase());
    } else {
        out.sort_by_key(|g| family_rank(&g.key));
    }
    for g in &mut out {
        g.plugins.sort_by_key(|c| c.name.to_lowercase());
    }
    out
}

impl App {
    /// Unité choisie : celle cliquée, sinon la première du rack.
    fn sel_place(&self) -> Option<usize> {
        let ch = &self.rack.chains[self.rack.cur()];
        let places = ch.places();
        self.unit_sel.and_then(|u| places.iter().position(|p| ch.uid_at(*p) == u)).or(if places.is_empty() { None } else { Some(0) })
    }

    /// Colonnes à l'écran : racks, bibliothèque, unité choisie (cette dernière si elle tient).
    pub(super) fn baie_shown(&self) -> [bool; 3] {
        let show = self.rack.session.rack_show;
        [show[0], show[1], cols(self.baie_w, show).right > 0.0]
    }

    /// Montre ou cache une colonne (menu « Afficher »).
    pub(super) fn baie_toggle(&mut self, i: usize) {
        let on = self.baie_shown()[i];
        self.rack.session.rack_show[i] = !on;
        if !on && !self.baie_shown()[i] {
            self.rack.status("Pas la place dans cette fenêtre : agrandis-la, ou cache une autre colonne");
        }
        self.rack.mark_dirty();
    }

    pub(super) fn baie_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        self.baie_w = area.width();
        let c = cols(area.width(), self.rack.session.rack_show);
        let small = area.width() < 1400.0 || area.height() < 730.0;
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        let left = Rect::from_min_size(pos2(nav.right(), area.top()), vec2(c.left, area.height()));
        let side = Rect::from_min_max(pos2(area.right() - c.right, area.top()), area.max);
        let center = Rect::from_min_max(pos2(left.right(), area.top()), pos2(side.left(), area.bottom()));
        self.ua_nav(ui, nav, actions, Menu::Rack);
        if c.left > 0.0 {
            self.baie_left(ui, left, small, actions);
        }
        self.baie_center(ui, center, small, actions);
        if c.right > 0.0 {
            self.baie_side(ui, side, small, actions);
        }
    }

    // -----------------------------------------------------------------------
    // Colonne de gauche : racks et bibliothèque
    // -----------------------------------------------------------------------
    fn baie_left(&mut self, ui: &mut egui::Ui, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, ua::DARK);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let inner = r.shrink(if small { 10.0 } else { 12.0 });
        let [racks, lib, _] = self.rack.session.rack_show;
        let mut top = inner.top();
        if racks {
            let n = self.rack.chains.len();
            heading(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 23.0)), "RACKS", &n.to_string());
            let (row, gap, view) = list_fit(inner.height(), n, small, lib);
            let content = n as f32 * (row + gap) - gap;
            let lr = Rect::from_min_size(pos2(inner.left(), inner.top() + LIST_TOP), vec2(inner.width(), view));
            // Repère de défilement à droite, seulement quand il y a de quoi défiler.
            let scrolls = content > view + 0.5;
            let row_w = lr.width() - if scrolls { 10.0 } else { 0.0 };
            let out = ui.scope_builder(UiBuilder::new().max_rect(lr), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical().id_salt("baie_racks").auto_shrink([false, false]).min_scrolled_height(view).max_height(view).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for k in 0..n {
                        let (rr, resp) = ui.allocate_exact_size(vec2(row_w, row), Sense::click());
                        self.baie_row(ui, k, rr, resp, small, actions);
                    }
                })
            });
            if scrolls {
                let track = Rect::from_min_max(pos2(lr.right() - 5.0, lr.top()), lr.max);
                p.rect_filled(track, 3.0, ua::BAR_BG);
                ua::scroll_mark(&p, track, out.inner.state.clamped_offset().y, view, content);
            }
            top = lr.bottom() + list_gap(small);
        }
        if lib {
            self.baie_library(ui, Rect::from_min_max(pos2(inner.left(), top), inner.max), small, actions);
        }
    }

    /// État d'un rack, comme sur la Console.
    fn baie_tag(&self, k: usize) -> Option<Tag> {
        let cfg = &self.rack.session.racks[k];
        let any_solo = self.rack.session.racks.iter().any(|r| r.solo);
        let clip = self.rack.engine.is_running() && self.rack_meters.get(&self.rack.chains[k].id).is_some_and(|s| s[2].clip || s[3].clip);
        rack_tag(cfg.on, cfg.mute, cfg.solo, any_solo, clip)
    }

    /// Étiquette d'un rack ; un clic sur CLIP l'efface.
    fn baie_tag_spot(&mut self, ui: &mut egui::Ui, at: &'static str, k: usize, r: Rect, tag: Tag, size: f32) {
        draw_look(ui.painter(), r, tag.look(), size);
        let id = self.rack.chains[k].id;
        let clip = tag == Tag::Clip;
        let resp = ui.interact(r, egui::Id::unique((at, id)), if clip { Sense::click() } else { Sense::hover() }).hint(tag.hint());
        if clip && resp.clicked() {
            if let Some(s) = self.rack_meters.get_mut(&id) {
                s[2].clip = false;
                s[3].clip = false;
            }
        }
    }

    /// Un rack de la liste : couleur, nom, nombre de plugins ou état, niveau de sortie.
    fn baie_row(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, resp: egui::Response, small: bool, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let id = self.rack.chains[k].id;
        let n_plug = self.rack.chains[k].places().len();
        let sel = k == self.rack.cur();
        if sel && self.scroll_to_tab {
            resp.scroll_to_me(None);
            self.scroll_to_tab = false;
        }
        let tag = self.baie_tag(k);
        // Coupé : l'état prend la place du niveau. Sinon le niveau reste, et l'état va à droite du nom.
        let silent = matches!(tag, Some(Tag::Muted | Tag::BySolo));
        let p = ui.painter().clone();
        p.rect_filled(r, 4.0, if sel { ua::EDGE } else if resp.hovered() { ua::RULE } else { ua::TILE });
        p.rect_filled(Rect::from_min_size(r.min, vec2(8.0, r.height())), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, rack_color(cfg.color));
        p.rect_stroke(r, 4.0, if sel { Stroke::new(2.0, Color32::WHITE) } else { Stroke::new(1.0, ua::KEY) }, StrokeKind::Inside);

        let (x0, x1) = (r.left() + 19.0, r.right() - 10.0);
        let (line_h, low_h, mid) = match (small, silent) {
            (false, false) => (20.0, 9.0, 6.0),
            (false, true) => (20.0, 19.0, 3.0),
            (true, false) => (18.0, 7.0, 4.0),
            (true, true) => (16.0, 17.0, 1.0),
        };
        let y = (r.center().y - (line_h + mid + low_h) / 2.0).round();
        let cy = y + line_h / 2.0;
        let mut right = x1;
        match tag.filter(|_| !silent) {
            Some(t) => {
                let h = if small { 18.0 } else { 20.0 };
                let tr = Rect::from_min_max(pos2(x1 - look_w(&p, t.look(), 13.0, 7.0), cy - h / 2.0), pos2(x1, cy + h / 2.0));
                self.baie_tag_spot(ui, "baie_rowtag", k, tr, t, 13.0);
                right = tr.left();
            }
            None => right = p.text(pos2(x1, cy), Align2::RIGHT_CENTER, plugins_text(n_plug), regular(13.0), ua::SCALE_INK).left().min(right),
        }
        let nf = FontId::new(if small { 15.0 } else { 16.0 }, strong());
        p.text(pos2(x0, cy), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, right - 8.0 - x0), nf, ua::LIT);
        let low = Rect::from_min_size(pos2(x0, y + line_h + mid), vec2(x1 - x0, low_h));
        if let Some(t) = tag.filter(|_| silent) {
            let tr = Rect::from_min_size(low.min, vec2(look_w(&p, t.look(), 13.0, 7.0), low_h));
            self.baie_tag_spot(ui, "baie_rowtag", k, tr, t, 13.0);
        } else {
            let lvl = self.rack_meters.get(&id).filter(|_| self.rack.engine.is_running()).map_or(widgets::NO_LEVEL.0, |m| m[2].level.max(m[3].level));
            p.rect_filled(low, 2.0, ua::WELL_BG);
            ua::level_bars(&p, low.shrink(1.0), &[(lvl, widgets::NO_LEVEL.1)], 4.0);
        }

        let resp = resp.hint(format!("{} · {} · clic : l'afficher · double-clic : renommer · clic droit : couleur, copie, MIDI, retrait", cfg.name, self.route_text(k)));
        if resp.double_clicked() {
            self.renaming_rack = Some((k, cfg.name.clone()));
            if !sel {
                actions.push(Action::SelectRack(k));
            }
        } else if resp.clicked() && !sel {
            actions.push(Action::SelectRack(k));
        }
        resp.context_menu(|ui| self.rack_menu(ui, k, actions));
    }

    /// Bibliothèque : recherche, familles (ou marques) qui s'ouvrent sur leurs plugins.
    fn baie_library(&mut self, ui: &mut egui::Ui, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let hr = Rect::from_min_size(r.min, vec2(r.width(), 24.0));
        heading(&p, hr, "PLUGINS", "");
        // Classement : par type ou par marque.
        let mut xr = hr.right();
        for (label, by_vendor, hint) in [("MARQUE", true, "Classer les plugins par marque"), ("TYPE", false, "Classer les plugins par type")] {
            let tr = Rect::from_min_max(pos2(xr - width(&p, label, &caps(13.0)) - 16.0, hr.center().y - 11.0), pos2(xr, hr.center().y + 11.0));
            let resp = ui.interact(tr, egui::Id::unique(("baie_sort", label)), Sense::click());
            let on = self.lib_by_vendor == by_vendor;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
            if on {
                p.rect_filled(tr, 3.0, LIT);
            } else if resp.hovered() {
                p.rect_filled(tr, 3.0, Color32::from_white_alpha(20));
            }
            p.text(tr.center(), Align2::CENTER_CENTER, label, caps(13.0), if on { LIT_INK } else { ua::SCALE_INK });
            if resp.hint(hint).clicked() {
                self.lib_by_vendor = by_vendor;
            }
            xr = tr.left() - 2.0;
        }

        // Recherche.
        let sr = Rect::from_min_size(pos2(r.left(), hr.bottom() + 8.0), vec2(r.width(), 32.0));
        ua::well(&p, sr, false);
        let lens = pos2(sr.left() + 16.0, sr.center().y - 1.0);
        p.circle_stroke(lens, 4.4, Stroke::new(1.8, ua::SCALE_INK));
        p.line_segment([lens + vec2(3.4, 3.4), lens + vec2(6.8, 6.8)], Stroke::new(1.8, ua::SCALE_INK));
        let typed = !self.filter.is_empty();
        let field = Rect::from_min_max(pos2(sr.left() + 32.0, sr.top() + 4.0), pos2(sr.right() - if typed { 28.0 } else { 6.0 }, sr.bottom() - 4.0));
        ui.scope_builder(UiBuilder::new().max_rect(field), |ui| {
            let te = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .frame(egui::Frame::NONE)
                    .hint_text(RichText::new(if small { "Chercher un plugin" } else { "Chercher : Pro-Q, Waves…" }).color(ua::SCALE_INK))
                    .font(regular(14.0))
                    .text_color(ua::LCD)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::ZERO)
                    .min_size(field.size())
                    .align(egui::Align2::LEFT_CENTER),
            );
            if ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("baie_find_go"))).is_some() {
                te.request_focus();
            }
            te.hint("Nom, marque ou type du plugin · Échap : quitter la recherche");
        });
        if typed {
            // Effacer la recherche : une croix.
            let c = pos2(sr.right() - 15.0, sr.center().y);
            let xresp = ui.interact(Rect::from_center_size(c, vec2(26.0, 28.0)), egui::Id::unique("baie_find_clear"), Sense::click());
            let ink = Stroke::new(1.8, if xresp.hovered() { Color32::WHITE } else { ua::SCALE_INK });
            p.line_segment([c - vec2(4.0, 4.0), c + vec2(4.0, 4.0)], ink);
            p.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], ink);
            if xresp.hint("Effacer la recherche").clicked() {
                self.filter.clear();
            }
        }

        // Nouvelle analyse des plugins installés, au pied.
        let foot = Rect::from_min_max(pos2(r.left(), r.bottom() - 28.0), r.max);
        let idle = self.scan_rx.is_none();
        let b1 = Rect::from_min_size(foot.min, vec2(if small { 84.0 } else { 96.0 }, 28.0));
        let b2 = Rect::from_min_max(pos2(b1.right() + 6.0, foot.top()), foot.max);
        if !idle {
            self.stop_scan(ui, foot);
        } else if dark_button(ui, b1, egui::Id::unique("baie_scan_new"), "ACTUALISER", idle, 13.0).hint("Cherche les plugins installés depuis le dernier scan").clicked() && idle {
            actions.push(Action::Rescan(false));
        }
        if idle && dark_button(ui, b2, egui::Id::unique("baie_scan_all"), "TOUT RESCANNER", idle, 13.0).hint("Rescanne tous les fichiers, même ceux déjà connus").clicked() && idle {
            actions.push(Action::Rescan(true));
        }
        let list_r = Rect::from_min_max(pos2(r.left(), sr.bottom() + 8.0), pos2(r.right(), foot.top() - 8.0));
        ui.scope_builder(UiBuilder::new().max_rect(list_r), |ui| self.baie_lib_list(ui, list_r, actions));
    }

    /// Arrête l'analyse des plugins ; ce qui est déjà trouvé reste.
    pub(super) fn stop_scan(&mut self, ui: &mut egui::Ui, r: Rect) {
        let stopping = self.scan_ctl.as_ref().is_some_and(|c| c.cancel.load(Ordering::Relaxed));
        let t = if stopping { "ARRÊT EN COURS…" } else { "ARRÊTER LE SCAN" };
        if dark_button(ui, r, egui::Id::unique("scan_stop"), t, !stopping, 13.0).hint("Les plugins déjà scannés restent dans la liste").clicked() {
            if let Some(c) = &self.scan_ctl {
                c.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Familles (ou marques) et leurs plugins. Double-clic : monter au bout ; glisser : monter où on veut.
    fn baie_lib_list(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        if let Some((d, t, name)) = &self.scan_progress {
            widgets::progress(ui, if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }, &format!("Scan des plugins : {d} sur {t} ({name})"));
            ui.add_space(6.0);
        }
        // Rangée une fois par recherche, pas à chaque image : la liste peut avoir des centaines de plugins.
        let key = (self.filter.to_lowercase(), self.lib_by_vendor, self.classes_gen);
        if self.lib_list.0 != key {
            self.lib_list = (key.clone(), library(&self.classes, &key.0, key.1).into());
        }
        let (f, by_vendor, _) = key;
        let list = self.lib_list.1.clone();
        let target = self.rack.session.racks.get(self.rack.cur()).map(|r| r.name.clone()).unwrap_or_default();
        let held = egui::DragAndDrop::payload::<ClassEntry>(ui.ctx());
        let view = (r.bottom() - ui.cursor().top()).max(28.0);
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let shown = egui::ScrollArea::vertical().id_salt("baie_lib").auto_shrink([false, false]).min_scrolled_height(view).max_height(view).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.classes.is_empty() && self.scan_rx.is_none() {
                ui.label(RichText::new("Aucun plugin VST3 trouvé. Dossiers parcourus :").font(regular(14.0)).color(ua::INK_D));
                for dir in crate::vst::scan::search_paths(&self.rack.session.extra_vst3_paths) {
                    let exists = dir.is_dir();
                    ui.label(RichText::new(format!("{} {}", if exists { "•" } else { "×" }, dir.display())).font(regular(13.0)).color(if exists { ua::SCALE_INK } else { ua::SOFT }));
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Si tes plugins sont ailleurs, ajoute leur dossier dans Réglages. Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.").font(regular(13.0)).color(ua::SCALE_INK));
            } else if list.is_empty() && !f.is_empty() {
                ui.label(RichText::new("Aucun résultat.").font(regular(14.0)).color(ua::SCALE_INK));
            }
            for Family { key, label, plugins } in list.iter() {
                let store = format!("{}:{key}", if by_vendor { "v" } else { "t" });
                let open = !f.is_empty() || self.open_vendors.contains(&store);
                {
                    let count = plugins.len();
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{label} ({count})")));
                    let p = ui.painter();
                    if open {
                        p.rect_filled(r, 4.0, ua::EDGE);
                    } else if resp.hovered() {
                        p.rect_filled(r, 4.0, ua::RULE);
                    }
                    let mut x = r.left() + 6.0;
                    // Un petit triangle dit que la famille s'ouvre.
                    let (tc, up) = (pos2(x + 5.0, r.center().y), open);
                    let tri = if up { vec![tc + vec2(-4.5, -2.5), tc + vec2(4.5, -2.5), tc + vec2(0.0, 3.5)] } else { vec![tc + vec2(-2.5, -4.5), tc + vec2(3.5, 0.0), tc + vec2(-2.5, 4.5)] };
                    p.add(egui::Shape::convex_polygon(tri, ua::SCALE_INK, Stroke::NONE));
                    x += 16.0;
                    if !by_vendor {
                        x = code_tag(p, pos2(x, r.center().y), key, 42.0).right() + 10.0;
                    }
                    let nf = FontId::new(15.0, strong());
                    let nr = p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), regular(13.0), ua::SCALE_INK);
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, fit(p, label, &nf, nr.left() - 8.0 - x), nf, ua::TITLE);
                    let resp = resp.hint(if open { format!("{label} : clic pour refermer") } else { format!("{label} : clic pour voir les plugins") });
                    if resp.clicked() && f.is_empty() && !self.open_vendors.remove(&store) {
                        self.open_vendors.insert(store);
                    }
                }
                for c in plugins.iter().filter(|_| open) {
                    let r = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover()).0;
                    let resp = ui.interact(r, egui::Id::unique(("baie_plug", &c.path, &c.cid)), Sense::click_and_drag());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.name));
                    if resp.gained_focus() {
                        resp.scroll_to_me(None);
                    }
                    let p = ui.painter();
                    let dragged = held.as_ref().is_some_and(|h| h.path == c.path && h.cid == c.cid);
                    if dragged {
                        p.rect_stroke(r, 4.0, Stroke::new(1.0, ua::EDGE_SILVER), StrokeKind::Inside);
                    } else if resp.hovered() {
                        p.rect_filled(r, 4.0, ua::RULE);
                    }
                    let nf = regular(14.0);
                    let x = r.left() + if by_vendor { 18.0 } else { 58.0 };
                    let end = r.right() - 8.0;
                    let ink = if dragged { ua::SEC_FADE } else { ua::TITLE };
                    let used = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, fit(p, &c.name, &nf, end - x), nf, ink).right();
                    let extra = if by_vendor { family(&c.sub_categories, &c.name).1.to_string() } else { c.vendor.clone() };
                    if end - used - 8.0 > 40.0 && !extra.is_empty() {
                        let sf = regular(13.0);
                        p.text(pos2(used + 8.0, r.center().y), Align2::LEFT_CENTER, fit(p, &extra, &sf, end - used - 8.0), sf, if dragged { ua::SEC_FADE } else { ua::SOFT });
                    }
                    if resp.drag_started() {
                        resp.dnd_set_drag_payload(c.clone());
                    }
                    let hint = format!("{} · double-clic ou Entrée : ajouter à « {target} » · ou glisse-le où tu veux · {}", c.name, if c.sub_categories.is_empty() { c.vendor.clone() } else { c.sub_categories.replace('|', " · ") });
                    let resp = resp.hint(hint);
                    if resp.clicked() && !resp.double_clicked() {
                        self.rack.status(format!("Double-clic sur « {} » pour l'ajouter à « {target} », ou glisse-le où tu veux", c.name));
                    }
                    if resp.double_clicked() || resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        actions.push(Action::Add(c.clone(), usize::MAX));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Ajouter au rack").clicked() {
                            actions.push(Action::Add(c.clone(), usize::MAX));
                            ui.close();
                        }
                    });
                }
            }
        });
        // Même repère que la liste des racks, dans la marge du panneau.
        let track = Rect::from_min_max(pos2(r.right() + 2.0, shown.inner_rect.top()), pos2(r.right() + 5.0, shown.inner_rect.bottom()));
        ua::scroll_mark(&ui.painter().with_clip_rect(track.expand(1.0)), track, shown.state.clamped_offset().y, shown.inner_rect.height(), shown.content_size.y);
        // Sous la souris, même hors de la liste.
        if let Some(c) = held {
            drag_ghost(ui.ctx(), &c.name);
        }
    }

    // -----------------------------------------------------------------------
    // Centre : la plaque et le meuble
    // -----------------------------------------------------------------------
    fn baie_center(&mut self, ui: &mut egui::Ui, r: Rect, small: bool, actions: &mut Vec<Action>) {
        ui.painter().rect_filled(r, 0.0, ua::DEEPER);
        let inner = r.shrink(if small { 10.0 } else { 12.0 });
        let k = self.rack.cur();
        let mut top = inner.top();
        // Sans aucun son d'entrée, le bandeau rouge du haut le dit déjà.
        if self.diag.problem(&self.rack).is_some_and(|p| !matches!(p, crate::diag::Problem::NoInputData)) {
            top = self.input_notice(ui, inner) + 10.0;
        }
        let plate = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), if small { 56.0 } else { 74.0 }));
        self.baie_plate(ui, k, plate, small, actions);
        let cab = Rect::from_min_max(pos2(inner.left(), plate.bottom() + if small { 8.0 } else { 10.0 }), inner.max);
        self.baie_cabinet(ui, k, cab, small, actions);
    }

    /// Entrée muette ou pas choisie : une ligne ambre au-dessus du rack, et ce qu'on peut y faire.
    /// Renvoie le bas de la ligne.
    fn input_notice(&mut self, ui: &mut egui::Ui, inner: Rect) -> f32 {
        let Some(problem) = self.diag.problem(&self.rack) else { return inner.top() - 10.0 };
        let p = ui.painter().clone();
        let why = self.banner_details.then(|| p.layout(problem.message(&self.rack), regular(14.0), ua::INK_D, inner.width() - 32.0));
        let h = 46.0 + why.as_ref().map_or(0.0, |g| g.size().y + 12.0);
        let r = Rect::from_min_size(inner.min, vec2(inner.width(), h));
        let cy = r.top() + 23.0;
        p.rect_filled(r, 6.0, hex(0x2A2214));
        p.rect_stroke(r, 6.0, Stroke::new(1.0, ua::AMBER.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        ua::led(&p, pos2(r.left() + 18.0, cy), 4.5, ua::AMBER, true);
        let mut x = r.right() - 8.0;
        for (id, t, w, aide) in [
            ("set", "RÉGLAGES AUDIO", 142.0, "Ouvrir les réglages de la carte son"),
            ("why", if self.banner_details { "MASQUER" } else { "POURQUOI ?" }, 104.0, "Ce qui peut bloquer l'entrée, et quoi faire"),
        ] {
            let b = Rect::from_min_size(pos2(x - w, cy - 16.0), vec2(w, 32.0));
            x = b.left() - 8.0;
            if dark_button(ui, b, egui::Id::unique(("input_notice", id)), t, true, 13.0).hint(aide).clicked() {
                if id == "set" {
                    self.open_audio_settings();
                } else {
                    self.banner_details = !self.banner_details;
                }
            }
        }
        let f = FontId::new(15.0, strong());
        p.text(pos2(r.left() + 34.0, cy), Align2::LEFT_CENTER, fit(&p, &problem.title(), &f, x - r.left() - 40.0), f, ua::INK_D);
        if let Some(g) = why {
            p.galley(pos2(r.left() + 16.0, r.top() + 46.0), g, ua::INK_D);
        }
        r.bottom()
    }

    /// Plaque de la couleur du rack : nom, place, occupation, charge, état, taille ; puis marche, Solo, Muet.
    fn baie_plate(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let running = self.rack.engine.is_running();
        let tag = self.baie_tag(k);
        let p = ui.painter().clone();
        let (bw, bh, bpad) = if small { (44.0, 38.0, 10.0) } else { (54.0, 46.0, 13.0) };
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(115));
        let block = Rect::from_min_max(pos2(r.right() - 3.0 * bw - 12.0 - 2.0 * bpad, r.top()), r.max);
        let face = Rect::from_min_max(r.min, block.left_bottom());
        p.rect_filled(face, CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, rack_color(cfg.color));
        p.line_segment([face.left_top() + vec2(4.0, 0.5), face.right_top() + vec2(0.0, 0.5)], Stroke::new(1.0, Color32::from_white_alpha(115)));
        ua::anthracite(&p, block);
        ua::round_off(&p, r, 5.0, ua::DEEPER);

        // Marche, Solo, Muet.
        let at = |j: usize| Rect::from_min_size(pos2(block.left() + bpad + j as f32 * (bw + 6.0), r.center().y - bh / 2.0), vec2(bw, bh));
        let lit = cfg.on.then_some(if running { ua::GREEN } else { ua::GREEN_DIM });
        let b = ua::button(ui, at(0), egui::Id::unique(("baie_on", cfg.id)), Label::Power, lit, if running { ua::GO_INK } else { Color32::WHITE }, true, 13.0)
            .hint(if cfg.on { "ON : les inserts traitent le son · clic : bypass (le son passe, sans les plugins)" } else { "Bypass : le son passe, sans les plugins · clic : rallumer" });
        ua::tell(ui, &b, cfg.on, format!("Marche · {}", cfg.name));
        if !self.learn_spot(&b, Target::RackOn(cfg.id), actions) && b.clicked() {
            actions.push(Action::RackOn(k, !cfg.on));
        }
        let b = ua::button(ui, at(1), egui::Id::unique(("baie_solo", cfg.id)), Label::Text("S"), cfg.solo.then_some(ua::YELLOW), LIT_INK, true, 18.0).hint("Solo : seuls les racks en solo s'entendent");
        ua::tell(ui, &b, cfg.solo, format!("Solo · {}", cfg.name));
        if !self.learn_spot(&b, Target::RackSolo(cfg.id), actions) && b.clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }
        // Coupé par le solo d'un autre : M n'est pas enfoncé, juste cerclé de rouge.
        let by_solo = tag == Some(Tag::BySolo);
        let mid = egui::Id::unique(("baie_mute", cfg.id));
        let b = if by_solo {
            let b = ua::button_ink(ui, at(2), mid, "M", ua::MUTE_INK, 18.0);
            p.rect_stroke(at(2), 4.0, Stroke::new(2.0, ua::RED), StrokeKind::Inside);
            b
        } else {
            ua::button(ui, at(2), mid, Label::Text("M"), cfg.mute.then_some(ua::RED), LIT_INK, true, 18.0)
        }
        .hint(if cfg.mute { "En mute · clic : rétablir le son" } else if by_solo { "Un autre rack est en solo : celui-ci ne s'entend pas · clic : le mettre aussi en mute" } else { "Mettre ce rack en mute" });
        ua::tell(ui, &b, cfg.mute, format!("Mute · {}", cfg.name));
        if !self.learn_spot(&b, Target::RackMute(cfg.id), actions) && b.clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }

        // Menu du rack, sa taille, puis son état.
        let pad = if small { 12.0 } else { 16.0 };
        let wide = r.width() >= 560.0;
        let ds = if small { 28.0 } else { 32.0 };
        let dr = Rect::from_min_size(pos2(face.right() - 8.0 - ds, r.center().y - ds / 2.0), vec2(ds, ds));
        let dots = ua::dots(ui, dr, egui::Id::unique(("baie_dots", cfg.id)), &format!("Menu du rack « {} »", cfg.name), ua::INK).hint(super::console::RACK_MENU);
        egui::Popup::menu(&dots).show(|ui| self.rack_menu(ui, k, actions));
        let mut x = dr.left() - 8.0;
        if wide {
            let (uw, uh, us) = if small { (46.0, 28.0, 14.0) } else { (52.0, 32.0, 15.0) };
            for u in [24usize, 12] {
                let br = Rect::from_min_size(pos2(x - uw, r.center().y - uh / 2.0), vec2(uw, uh));
                let on = cfg.units == u;
                let resp = ui.interact(br, egui::Id::unique(("baie_size", u, cfg.id)), Sense::click());
                let t = format!("{u} U");
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &t));
                if on {
                    p.rect_filled(br, 4.0, ua::INK);
                } else if resp.hovered() {
                    p.rect_filled(br, 4.0, Color32::from_black_alpha(if resp.is_pointer_button_down_on() { 60 } else { 28 }));
                }
                p.rect_stroke(br, 4.0, Stroke::new(2.0, ua::INK), StrokeKind::Inside);
                p.text(br.center(), Align2::CENTER_CENTER, t, caps(us), if on { ua::LIT } else { ua::INK });
                let hint = if u == 12 { "Rack de 12 unités : grandes façades (un rack plein grandit tout seul)" } else { "Rack de 24 unités : façades serrées, pour en voir plus d'un coup" };
                if resp.hint(hint).clicked() && !on {
                    self.rack.session.racks[k].units = u;
                    self.rack.mark_dirty();
                }
                x = br.left() - 4.0;
            }
            x -= 10.0;
        }
        if let Some(t) = tag {
            let (th, ts) = if small { (26.0, 15.0) } else { (30.0, 17.0) };
            let tw = look_w(&p, t.look(), ts, 11.0);
            let tr = Rect::from_min_size(pos2(x - tw, r.center().y - th / 2.0), vec2(tw, th));
            self.baie_tag_spot(ui, "baie_tag", k, tr, t, ts);
            x = tr.left() - 14.0;
        }

        // Nom, puis place, occupation et charge.
        let left = face.left() + pad;
        let text_w = (x - left).max(40.0);
        let (ns, nh, ss, sh) = if small { (25.0, 28.0, 14.0, 18.0) } else { (31.0, 36.0, 15.0, 20.0) };
        let y = r.center().y - (nh + sh) / 2.0;
        let name_r = Rect::from_min_size(pos2(left, y), vec2(text_w, nh));
        if matches!(&self.renaming_rack, Some((rk, _)) if *rk == k) {
            self.rack_rename(ui, k, name_r, 20.0);
        } else {
            let nf = FontId::new(ns, strong());
            let nw = p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, text_w), nf, ua::INK).width();
            let nresp = ui.interact(Rect::from_min_size(name_r.min, vec2(nw.max(40.0), nh)), egui::Id::unique(("baie_name", cfg.id)), Sense::click());
            if nresp.clone().hint(format!("{} · double-clic : renommer · clic droit : couleur, copie, MIDI", cfg.name)).double_clicked() {
                self.renaming_rack = Some((k, cfg.name.clone()));
            }
            nresp.context_menu(|ui| self.rack_menu(ui, k, actions));
        }
        let ch = &self.rack.chains[k];
        let n = ch.places().len();
        let mut sub = format!("Rack {} / {} · {}", k + 1, self.rack.chains.len(), plugins_text(n));
        if n > 0 {
            sub += &format!(" sur {} U", cfg.units.max(n));
            if running {
                let (cpu, late) = if cfg.on { (engine::rack_cpu(&ch.controls), ch.latency) } else { (0.0, 0) };
                sub += &format!(" · CPU {} %", (cpu * 100.0).round() as i32);
                if wide {
                    sub += &format!(" · {}", ms_text(late, self.card_rate()));
                }
            }
        }
        let sf = regular(ss);
        let sr = p.text(pos2(left, y + nh + sh / 2.0), Align2::LEFT_CENTER, fit(&p, &sub, &sf, text_w), sf, ua::INK);
        ui.interact(sr, egui::Id::unique(("baie_sub", cfg.id)), Sense::hover()).hint("Place du rack, unités occupées, charge du rack et retard ajouté par ses plugins");
    }

    /// Le nom du rack se tape sur sa plaque, ou au pied de sa tranche.
    pub(super) fn rack_rename(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, size: f32) {
        let (mut done, mut cancel) = (false, false);
        if let Some((_, text)) = &mut self.renaming_rack {
            ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                let te = ui.add(egui::TextEdit::singleline(text).desired_width(r.width().min(360.0)).font(FontId::new(size, strong())));
                if ui.input(|x| x.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                } else if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                    done = true;
                } else {
                    te.request_focus();
                }
            });
        }
        if cancel {
            self.renaming_rack = None;
        } else if done {
            if let Some((_, t)) = self.renaming_rack.take() {
                self.rack.rename_rack(k, &t);
            }
        }
    }

    /// Le meuble : deux montants percés, l'entrée en haut, les plugins, la sortie en bas.
    fn baie_cabinet(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let (rail, in_h, out_h) = if small { (20.0, 50.0, 104.0) } else { (28.0, 60.0, 116.0) };
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(115));
        p.rect_filled(r, 5.0, ua::INK);
        for x in [r.left(), r.right() - rail] {
            let rr = Rect::from_min_size(pos2(x, r.top()), vec2(rail, r.height()));
            ua::hgrad(&p, rr, &[(0.0, ua::EDGE), (0.45, ua::EDGE_MID), (1.0, ua::EDGE)]);
            p.rect_stroke(rr, 0.0, Stroke::new(1.0, Color32::from_black_alpha(115)), StrokeKind::Inside);
            // Perçages carrés, tous les 19 px.
            let mut y = r.top() + 8.0;
            while y + 9.0 <= r.bottom() - 6.0 {
                p.rect_filled(Rect::from_min_size(pos2(rr.center().x - 4.0, y), vec2(8.0, 9.0)), 0.0, ua::BAR_BG);
                y += 19.0;
            }
        }
        let inner = Rect::from_min_max(pos2(r.left() + rail, r.top()), pos2(r.right() - rail, r.bottom()));
        let inb = Rect::from_min_size(inner.min, vec2(inner.width(), in_h));
        let outb = Rect::from_min_max(pos2(inner.left(), inner.bottom() - out_h), inner.max);
        let bay = Rect::from_min_max(inb.left_bottom(), outb.right_top());
        for b in [inb, outb] {
            ua::anthracite(&p, b);
            p.line_segment([b.left_top() + vec2(0.0, 0.5), b.right_top() + vec2(0.0, 0.5)], Stroke::new(1.0, ua::INK_S2));
            p.line_segment([b.left_bottom() - vec2(0.0, 0.5), b.right_bottom() - vec2(0.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
        }
        ua::round_off(&p, r, 5.0, ua::DEEPER);
        self.baie_in(ui, k, inb, small, actions);
        if bay.height() > 20.0 {
            self.baie_bay(ui, k, bay, small, actions);
        }
        self.baie_out(ui, k, outb, small, actions);
    }

    /// Unité d'entrée : canal, trim, phase, signal de test, niveau.
    fn baie_in(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let id = self.rack.chains[k].id;
        let p = ui.painter().clone();
        let cy = r.center().y;
        let (pad, lw, sw) = if small { (14.0, 64.0, 108.0) } else { (18.0, 74.0, 150.0) };
        let mut x = r.left() + pad;
        p.text(pos2(x, cy), Align2::LEFT_CENTER, "ENTRÉE", caps(13.0), ua::INK_D);
        x += lw;
        let sel = Rect::from_min_size(pos2(x, cy - 15.0), vec2(sw, 30.0));
        self.baie_in_select(ui, k, &cfg, sel, actions);
        x = sel.right() + 12.0;

        let ks = if small { 32.0 } else { 38.0 };
        // Le bouton a 6 px d'air de plus de chaque côté, pour son anneau, quand la largeur le permet.
        let air = if r.width() >= 510.0 { 6.0 } else { 0.0 };
        let kr = Rect::from_min_size(pos2(x + air, cy - ks / 2.0), vec2(ks, ks));
        let mut gain = cfg.in_gain_db;
        let (ch, kresp) = ua::db_knob(ui, kr.expand(6.0), egui::Id::unique(("baie_trim", id)), &mut gain, Course::Trim, ua::CYAN, true);
        kresp.hint("Trim : niveau numérique après la carte · glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        x = kr.right() + air + if small { 6.0 } else { 8.0 };
        let tw = if small { 74.0 } else { 80.0 };
        p.text(pos2(x, cy - 12.0), Align2::LEFT_CENTER, "TRIM", caps(13.0), ua::INK_D);
        let (typed, lresp) = ua::db_lcd(ui, Rect::from_min_size(pos2(x, cy - 2.5), vec2(tw, 22.0)), egui::Id::unique(("baie_trim_db", id)), &mut gain, Course::Trim, (ua::LCD, if small { 13.0 } else { 14.0 }, false));
        lresp.hint("Trim en chiffres · clic : écrire la valeur");
        if ch || typed {
            self.rack.set_gain(Gain::Trim(id), gain);
        }
        x += tw + if small { 8.0 } else { 14.0 };

        let phr = Rect::from_min_size(pos2(x, cy - 15.0), vec2(if small { 32.0 } else { 36.0 }, 30.0));
        if ua::button(ui, phr, egui::Id::unique(("baie_phase", id)), Label::Text("Ø"), cfg.invert.then_some(ua::CYAN), LIT_INK, true, 15.0)
            .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
            .clicked()
        {
            self.rack.switch(Switch::Phase(id), !cfg.invert);
        }
        x = phr.right() + if small { 12.0 } else { 14.0 };
        // Loin de Ø : il remplace les entrées de tous les racks.
        let tone = self.rack.engine.controls.test_tone.load(Ordering::Relaxed);
        let ttw = if small { 54.0 } else { 62.0 };
        let tr = Rect::from_min_size(pos2(r.right() - pad - ttw, cy - 15.0), vec2(ttw, 30.0));
        if ua::button(ui, tr, egui::Id::unique("baie_tone"), Label::Text("TEST"), tone.then_some(LIT), LIT_INK, true, 13.0)
            .hint("Signal de test 440 Hz à la place des entrées, dans tous les racks à la fois : pour vérifier les racks sans micro")
            .clicked()
        {
            // À l'arrêt, personne n'entend rien : pas de question.
            if !tone && self.rack.engine.running.is_some() {
                self.confirm_tone = true;
            } else {
                self.rack.engine.controls.test_tone.store(!tone, Ordering::Relaxed);
            }
        }

        // Niveau et crête en chiffres ; trop étroit : les chiffres seuls.
        let pw = if small { 50.0 } else { 56.0 };
        let pk = Rect::from_min_size(pos2(tr.left() - if small { 12.0 } else { 16.0 } - pw, cy - 13.0), vec2(pw, 26.0));
        self.baie_levels(ui, "baie_inmeter", id, 0, Rect::from_min_max(pos2(x, cy - 9.0), pos2(pk.left() - 8.0, cy + 9.0)), pk, "Niveau d'entrée du rack, après le trim, gauche et droite, et son peak");
    }

    /// Choix de l'entrée du rack.
    fn baie_in_select(&mut self, ui: &mut egui::Ui, k: usize, cfg: &RackConfig, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let resp = ui.interact(r, egui::Id::unique(("baie_in", cfg.id)), Sense::click());
        let heard = if cfg.has_input() { format!("entrée {}", crate::rack::pair_label(cfg.in_l, cfg.in_r)) } else { "aucune entrée".to_string() };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), format!("Entrée du rack : {heard}")));
        ua::well(&p, r, false);
        if resp.hovered() {
            p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), StrokeKind::Inside);
        }
        let f = FontId::new(14.0, strong());
        let text = if cfg.has_input() { format!("Entrée {}", crate::rack::pair_label(cfg.in_l, cfg.in_r)) } else { "Aucune".to_string() };
        p.text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(&p, &text, &f, r.width() - 32.0), f, if cfg.has_input() { ua::LCD } else { ua::SCALE_INK });
        ua::caret(&p, r.right_center() - vec2(14.0, 0.0), ua::SCALE_INK);
        let resp = resp.hint(super::console::input_hint(cfg));
        let choices = self.input_choices();
        egui::Popup::menu(&resp).show(|ui| super::console::input_menu(ui, k, cfg, &choices, actions));
    }

    /// Vumètre à deux barres et sa crête en chiffres. `first` : 0 pour l'entrée, 2 pour la sortie.
    #[allow(clippy::too_many_arguments)]
    fn baie_levels(&mut self, ui: &mut egui::Ui, id: &'static str, rack: u64, first: usize, bars: Rect, digits: Rect, hint: &str) {
        let p = ui.painter().clone();
        let st = self.rack_meters.get(&rack).filter(|_| self.rack.engine.is_running());
        let lv = st.map_or([widgets::NO_LEVEL; 2], |s| [s[first].bar(), s[first + 1].bar()]);
        let peak = st.map_or(-120.0, |s| s[first].digits.max(s[first + 1].digits));
        let clip = first == 2 && st.is_some_and(|s| s[2].clip || s[3].clip);
        if bars.width() >= 40.0 {
            led_bars(&p, bars, 2.0, &lv, false);
            ui.interact(bars, egui::Id::unique((id, rack)), Sense::hover()).hint(hint);
        }
        ua::well(&p, digits, false);
        if clip {
            p.rect_filled(digits, 3.0, ua::RED);
        }
        let quiet = peak <= widgets::METER_FLOOR;
        p.text(digits.center(), Align2::CENTER_CENTER, ua::peak_text(peak), caps(if quiet { 19.0 } else { 15.0 }), if clip { ua::INK } else { ua::LCD });
        ui.interact(digits, egui::Id::unique((id, "peak", rack)), Sense::hover()).hint(hint);
    }

    /// Les plugins du rack : une unité par place, puis la ligne « + PLUGIN ».
    fn baie_bay(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::vgrad(&p, r, &[(0.0, ua::WELL_BG), ((12.0 / r.height()).min(0.9), ua::DEEP), (1.0, ua::DEEP)]);
        let ctx = ui.ctx().clone();
        let places = self.rack.chains[k].places();
        let n = places.len();
        let lib = egui::DragAndDrop::payload::<ClassEntry>(&ctx);
        let moving = egui::DragAndDrop::payload::<UnitDrag>(&ctx);
        let drop = ui.interact(r, egui::Id::unique("baie_drop"), Sense::hover());
        let over = (lib.is_some() || moving.is_some()) && drop.contains_pointer();
        let pad = if small { 7.0 } else { 9.0 };
        let view = Rect::from_min_max(pos2(r.left(), r.top() + pad), pos2(r.right(), r.bottom() - pad));
        let opening = lib.is_some() && over;
        let (uh, gap, add_h) = unit_fit(view.height(), n + opening as usize, self.rack.session.racks[k].units, small);
        let pitch = uh + gap;
        let sel = self.sel_place();
        let mut target = None;

        if n == 0 && !opening {
            self.baie_empty(ui, view.shrink2(vec2(4.0, 0.0)));
        } else {
            let content = (n + opening as usize) as f32 * pitch + if opening { 0.0 } else { add_h };
            let out = ui.scope_builder(UiBuilder::new().max_rect(view), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                // Le contour de l'unité choisie dépasse un peu.
                ui.set_clip_rect(view.expand2(vec2(0.0, 3.0)).intersect(ui.clip_rect()));
                egui::ScrollArea::vertical().id_salt(("baie_units", self.rack.chains[k].id)).auto_shrink([false, false]).min_scrolled_height(view.height()).max_height(view.height()).show(ui, |ui| {
                    let (all, _) = ui.allocate_exact_size(vec2(r.width(), content), Sense::hover());
                    let row = |j: usize, h: f32| Rect::from_min_size(pos2(all.left() + 4.0, all.top() + j as f32 * pitch), vec2(all.width() - 8.0, h));
                    // La place sous la souris : celle où le plugin va se poser.
                    if let Some(pos) = ctx.pointer_interact_pos().filter(|_| over) {
                        let last = if opening { n } else { n - 1 };
                        target = Some((((pos.y - all.top()) / pitch).floor().max(0.0) as usize).min(last));
                        // Près d'un bord, la liste défile.
                        let edge = if pos.y < view.top() + 24.0 { 9.0 } else if pos.y > view.bottom() - 24.0 { -9.0 } else { 0.0 };
                        if edge != 0.0 && content > view.height() {
                            ui.scroll_with_delta(vec2(0.0, edge));
                            ctx.request_repaint();
                        }
                    }
                    let slot = target.filter(|_| opening);
                    for (j, place) in places.iter().enumerate() {
                        let at = j + slot.is_some_and(|s| j >= s) as usize;
                        let ur = row(at, uh);
                        self.baie_unit(ui, k, *place, (j, at, n), ur, sel == Some(j) && !opening, small, actions);
                        if sel == Some(j) && self.scroll_to_unit {
                            ui.scroll_to_rect(ur.expand2(vec2(0.0, gap)), None);
                            self.scroll_to_unit = false;
                        }
                    }
                    if let (Some(s), Some(e)) = (slot, &lib) {
                        Self::baie_slot(ui.painter(), row(s, uh), s, &e.name);
                    } else {
                        self.baie_add(ui, row(n, add_h));
                    }
                    // Déplacer : un trait là où l'unité ira.
                    if let (Some(to), Some(m)) = (target, &moving) {
                        let from = places.iter().position(|p| self.rack.chains[k].uid_at(*p) == m.0);
                        if let Some(from) = from.filter(|f| *f != to) {
                            let rr = row(to, uh);
                            let y = if to < from { rr.top() - gap / 2.0 } else { rr.bottom() + gap / 2.0 };
                            ui.painter().line_segment([pos2(rr.left(), y), pos2(rr.right(), y)], Stroke::new(3.0, ua::CYAN));
                        }
                    }
                })
            });
            let track = Rect::from_min_max(pos2(r.right() + 2.0, view.top()), pos2(r.right() + 5.0, view.bottom()));
            ua::scroll_mark(&p, track, out.inner.state.clamped_offset().y, view.height(), content);
        }

        // Aide posée en dernier : elle passe avant celle de l'unité survolée.
        if let Some(e) = &lib {
            widgets::set_hint(&ctx, format!("{} · lâche-le où tu veux dans le rack", e.name));
        } else if let Some(m) = &moving {
            widgets::set_hint(&ctx, format!("{} · lâche-le à sa nouvelle place", m.1));
            drag_ghost(&ctx, &m.1);
        }
        // Lâché ici. Le type est déjà connu : le demander à egui jetterait un contenu de l'autre type.
        if over && ctx.input(|i| i.pointer.any_released()) {
            if let Some(e) = lib {
                egui::DragAndDrop::clear_payload(&ctx);
                actions.push(Action::Add((*e).clone(), target.unwrap_or(usize::MAX)));
            } else if let (Some(m), Some(to)) = (moving, target) {
                egui::DragAndDrop::clear_payload(&ctx);
                actions.push(Action::MoveTo(k, m.0, to));
            }
        }
    }

    /// Rack vide : quoi faire.
    fn baie_empty(&mut self, ui: &mut egui::Ui, r: Rect) {
        let resp = ui.interact(r, egui::Id::unique("baie_empty"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Chercher un plugin"));
        let hot = resp.hovered();
        if resp.hint("Clic : chercher un plugin à ajouter à ce rack").clicked() {
            self.baie_find(ui);
        }
        let p = ui.painter();
        dashed(p, r, if hot { ua::INK_D2 } else { ua::EDGE_SILVER });
        let c = r.center();
        if r.height() > 60.0 {
            p.text(c - vec2(0.0, 14.0), Align2::CENTER_CENTER, "Ce rack est vide", FontId::new(20.0, strong()), ua::LIT);
        }
        let tip = "Clique ici pour en chercher un, ou glisse-le depuis la liste des plugins.";
        let f = regular(15.0);
        p.text(c + vec2(0.0, if r.height() > 60.0 { 15.0 } else { 0.0 }), Align2::CENTER_CENTER, fit(p, tip, &f, r.width() - 24.0), f, ua::PALE_HI);
    }

    /// Aller chercher un plugin : la bibliothèque s'ouvre si elle était cachée, le curseur est dans la recherche.
    fn baie_find(&mut self, ui: &egui::Ui) {
        if !self.rack.session.rack_show[1] {
            self.baie_toggle(1);
        }
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("baie_find_go"), true));
    }

    /// Ligne « + PLUGIN », au bout de la chaîne : un clic mène à la recherche.
    fn baie_add(&mut self, ui: &mut egui::Ui, r: Rect) {
        let resp = ui.interact(r, egui::Id::unique("baie_add"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "+ PLUGIN"));
        dashed(ui.painter(), r, if resp.hovered() { ua::INK_D2 } else { ua::EDGE_SILVER });
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "+ PLUGIN", caps(14.0), ua::PALE_HI);
        if resp.hint("Clic : chercher un plugin · puis double-clique dessus dans la liste, ou glisse-le où tu veux dans le rack").clicked() {
            self.baie_find(ui);
        }
    }

    /// La place où le plugin va se monter.
    fn baie_slot(p: &Painter, r: Rect, at: usize, name: &str) {
        p.rect_filled(r, 3.0, Color32::from_white_alpha(26));
        p.rect_stroke(r, 3.0, Stroke::new(2.0, ua::LIT), StrokeKind::Inside);
        let cy = r.center().y;
        p.text(pos2(r.left() + 28.0, cy), Align2::LEFT_CENTER, format!("{:02}", at + 1), caps(14.0), ua::LIT);
        let nr = p.text(pos2(r.left() + 60.0, cy), Align2::LEFT_CENTER, fit(p, name, &FontId::new(20.0, strong()), r.width() - 190.0), FontId::new(20.0, strong()), ua::LIT);
        p.text(pos2(nr.right() + 12.0, cy + 1.0), Align2::LEFT_CENTER, "s'ajoute ici", regular(15.0), ua::INK_D);
    }

    /// Une unité : vis, numéro, marche, famille, nom et marque, commande MIDI, niveau ou état, interface.
    /// `(j, at, n)` : son rang, celui affiché (décalé pendant qu'un plugin arrive), et le nombre de places.
    #[allow(clippy::too_many_arguments)]
    fn baie_unit(&mut self, ui: &mut egui::Ui, k: usize, place: Place, (j, at, n): (usize, usize, usize), r: Rect, selected: bool, small: bool, actions: &mut Vec<Action>) {
        let ch = &self.rack.chains[k];
        let uid = ch.uid_at(place);
        let entry = match place {
            Place::Plugin(i) => ch.plugins[i].entry.clone(),
            Place::Missing(m) => ch.missing(m).entry.clone(),
        };
        let aside = ch.is_aside(uid);
        let (bypass, faulted, nans, has_editor, editor_open, mix) = match place {
            Place::Plugin(i) => {
                let pl = &ch.plugins[i];
                (pl.flags.bypass.load(Ordering::Relaxed), pl.flags.faulted.load(Ordering::Relaxed), pl.flags.nan_events.load(Ordering::Relaxed) > 0, pl.has_editor(), pl.editor.is_some(), pl.mix())
            }
            Place::Missing(m) => (ch.missing(m).bypass, false, false, false, false, 1.0),
        };
        let loaded = match place {
            Place::Plugin(i) => Some(i),
            Place::Missing(_) => None,
        };
        let rack_on = self.rack.session.racks[k].on;
        // Allumé, et qui travaille vraiment : l'audio tourne et le rack n'est pas en bypass.
        let active = loaded.is_some() && !bypass && !faulted;
        let live = self.rack.engine.is_running() && rack_on;
        let (code, fam) = family(&entry.sub_categories, &entry.name);

        let resp = ui.interact(r, egui::Id::unique(("baie_unit", uid)), Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 2.0, Color32::from_black_alpha(140));
        ua::silver(&p, r);
        if (!active || !rack_on) && !faulted {
            p.rect_filled(r, 0.0, Color32::from_black_alpha(33));
        }
        for y in [r.top() + 13.0, r.bottom() - 13.0] {
            screw(&p, pos2(r.left() + 12.0, y));
            screw(&p, pos2(r.right() - 12.0, y));
        }
        let (pad, gap, num_w, pw_w, code_w, ib_w) = if small { (25.0, 9.0, 18.0, 34.0, 40.0, 98.0) } else { (28.0, 12.0, 20.0, 38.0, 42.0, 106.0) };
        let cy = r.center().y;
        let mut x = r.left() + pad;
        p.text(pos2(x, cy), Align2::LEFT_CENTER, format!("{:02}", at + 1), caps(14.0), INK_SILVER);
        x += num_w + gap;

        // Marche.
        let pw = Rect::from_min_size(pos2(x, cy - 15.0), vec2(pw_w, 30.0));
        if let Some(i) = loaded {
            let (lit, ink) = if faulted {
                (Some(ua::RED), ua::INK)
            } else if active && live {
                (Some(ua::GREEN), ua::GO_INK)
            } else if active {
                (Some(ua::GREEN_DIM), Color32::WHITE)
            } else {
                (None, LIT_INK)
            };
            let hint = if faulted {
                "En erreur : mis en bypass tout seul, pour protéger la sortie · clic : réessayer"
            } else if nans {
                "Il envoie des valeurs invalides · clic : réessayer"
            } else if bypass {
                "Bypass : le son passe sans ce plugin · clic : le rallumer"
            } else if !rack_on {
                "ON, mais tout le rack est en bypass · clic : mettre ce plugin en bypass"
            } else {
                "ON : il traite le son · clic : bypass"
            };
            let b = ua::button(ui, pw, egui::Id::unique(("baie_pw", uid)), Label::Power, lit, ink, false, 13.0).hint(hint);
            if !self.learn_spot(&b, Target::Bypass(uid), actions) && b.clicked() {
                actions.push(if faulted || nans { Action::ResetFault(k, i) } else { Action::Bypass(k, i, !bypass) });
            }
        } else {
            dashed(&p, pw.shrink(1.0), ua::EDGE_SILVER);
        }
        x = pw.right() + gap;
        x = code_tag(&p, pos2(x, cy), code, code_w).right() + gap;

        // À droite, de droite à gauche : interface, niveau ou état, commande MIDI.
        let mut xr = r.right() - pad;
        let ib = Rect::from_min_size(pos2(xr - ib_w, cy - 15.0), vec2(ib_w, 30.0));
        match loaded {
            None if aside => {
                if ua::button(ui, ib, egui::Id::unique(("baie_again", uid)), Label::Text("RÉESSAYER"), None, LIT_INK, false, 13.0).hint("Le charger maintenant, à sa place et avec ses réglages").clicked() {
                    actions.push(Action::Reload(uid));
                }
            }
            None => {
                if ua::button_ink_on(ui, ib, egui::Id::unique(("baie_gone", uid)), "RETIRER…", ua::REMOVE_SILVER, false, 13.0).hint("Retirer ce plugin du rack (une confirmation est demandée)").clicked() {
                    self.confirm_remove = Some((self.rack.chains[k].id, uid));
                }
            }
            Some(i) if faulted => {
                if ua::button(ui, ib, egui::Id::unique(("baie_retry", uid)), Label::Text("RÉESSAYER"), None, LIT_INK, false, 13.0).hint("Relancer ce plugin, avec ses réglages").clicked() {
                    actions.push(Action::ResetFault(k, i));
                }
            }
            Some(i) if has_editor => {
                if ua::button(ui, ib, egui::Id::unique(("baie_ed", uid)), Label::Text(if editor_open { "FERMER" } else { "OUVRIR" }), None, LIT_INK, false, 13.0)
                    .hint(if editor_open { "Fermer l'interface du plugin" } else { "Ouvrir l'interface du plugin" })
                    .clicked()
                {
                    actions.push(if editor_open { Action::CloseEditor(k, i) } else { Action::Editor(k, i) });
                }
            }
            Some(_) => {
                p.text(ib.center(), Align2::CENTER_CENTER, "Sans interface", regular(13.0), INK_SILVER);
            }
        }
        xr = ib.left() - gap;
        let meter_w: f32 = if small { 60.0 } else if r.width() < 700.0 { 66.0 } else { 110.0 };
        let state = if loaded.is_none() {
            Some(if aside { ASIDE } else { MISSING })
        } else if faulted {
            Some(FAULTED)
        } else if bypass {
            Some(Tag::Bypass.look())
        } else {
            None
        };
        if let Some(l) = state {
            let tw = look_w(&p, l, 13.0, 7.0);
            let slot = meter_w.max(tw);
            draw_look(&p, Rect::from_center_size(pos2(xr - slot / 2.0, cy), vec2(tw, 20.0)), l, 13.0);
            xr -= slot + gap;
        } else {
            let lvl = if active && live { self.plug_meters.get(&uid).map_or(widgets::NO_LEVEL.0, |m| m.level) } else { widgets::NO_LEVEL.0 };
            led_bars(&p, Rect::from_min_max(pos2(xr - meter_w, cy - 6.0), pos2(xr, cy + 6.0)), 2.0, &[(lvl, widgets::NO_LEVEL.1)], true);
            xr -= meter_w + gap;
        }
        let line_right = xr - 8.0 + gap;
        if nans && !faulted {
            let tw = look_w(&p, INVALID, 13.0, 7.0);
            if xr - tw - x > 90.0 {
                draw_look(&p, Rect::from_min_max(pos2(xr - tw, cy - 10.0), pos2(xr, cy + 10.0)), INVALID, 13.0);
                xr -= tw + gap;
            }
        }
        if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid)) {
            let txt = t.tag();
            let tw = width(&p, &txt, &caps(13.0)) + 20.0;
            if xr - tw - x > 90.0 {
                let mr = Rect::from_min_max(pos2(xr - tw, cy - 12.0), pos2(xr, cy + 12.0));
                ua::well(&p, mr, true);
                p.text(mr.center(), Align2::CENTER_CENTER, txt, caps(13.0), ua::AMBER);
                xr = mr.left() - gap;
            }
        }

        // Nom et marque.
        let nf = FontId::new(if small { 18.0 } else { 20.0 }, strong());
        let ink = if active && rack_on { ua::INK } else { INK_SILVER };
        let used = p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &entry.name, &nf, (xr - x).max(40.0)), nf, ink).right();
        let vf = regular(14.0);
        if !entry.vendor.is_empty() && used + 9.0 + width(&p, &entry.vendor, &vf).min(60.0) <= xr {
            p.text(pos2(used + 9.0, cy + 1.0), Align2::LEFT_CENTER, fit(&p, &entry.vendor, &vf, xr - used - 9.0), vf, INK_SILVER);
        }
        // Dosage : trait cyan sous le nom.
        if active && mix < 0.995 {
            let y = r.bottom() - if r.height() < 50.0 { 4.0 } else { 6.0 };
            let lr = Rect::from_min_max(pos2(x, y - 3.0), pos2(line_right.max(x + 40.0), y));
            p.rect_filled(lr, 1.5, Color32::from_black_alpha(56));
            p.rect_filled(Rect::from_min_size(lr.min, vec2(lr.width() * mix, 3.0)), 1.5, hex(0x0090C8));
        }
        if selected {
            p.rect_stroke(r, 2.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
        } else if resp.hovered() {
            p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_white_alpha(170)), StrokeKind::Inside);
        }

        if resp.drag_started() {
            resp.dnd_set_drag_payload(UnitDrag(uid, entry.name.clone()));
        }
        let name = &entry.name;
        let hint = if loaded.is_some() {
            let dosage = if mix < 0.995 { format!(" · mix à {} %", (mix * 100.0).round() as i32) } else { String::new() };
            format!("{name} · {fam}{dosage} · clic : choisir · double-clic : ouvrir · glisser : déplacer · clic droit : actions")
        } else {
            format!("{name} · {}", missing_note(aside))
        };
        let resp = resp.hint(hint);
        // Le clic droit choisit aussi : le menu et le panneau de droite parlent du même plugin.
        if resp.clicked() || resp.secondary_clicked() {
            self.unit_sel = Some(uid);
        }
        if resp.double_clicked() && has_editor {
            actions.extend(loaded.map(|i| Action::Editor(k, i)));
        }
        resp.context_menu(|ui| match loaded {
            Some(i) => self.unit_menu(ui, k, i, j, n, actions),
            None => self.unit_move_menu(ui, k, uid, j, n, actions),
        });
    }

    /// Unité de sortie : sorties et leurs départs ; dessous, volume et niveau.
    fn baie_out(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let id = self.rack.chains[k].id;
        let p = ui.painter().clone();
        let (pad, lw, sw) = if small { (14.0, 64.0, 108.0) } else { (18.0, 74.0, 150.0) };
        let (left, right) = (r.left() + pad, r.right() - pad);
        let cy = r.top() + if small { 29.0 } else { 30.0 };
        p.text(pos2(left, cy), Align2::LEFT_CENTER, "SORTIE", caps(13.0), ua::INK_D);
        let sel = Rect::from_min_size(pos2(left + lw, cy - 15.0), vec2(sw, 30.0));
        self.ua_out_select(ui, k, &cfg, sel, false, actions);

        // Un départ par sortie, tant qu'il en tient.
        let (kgap, dw, dgap) = if small { (10.0, 78.0, 14.0) } else { (12.0, 84.0, 24.0) };
        let step = 26.0 + kgap + dw + dgap;
        let mut x = sel.right() + if small { 14.0 } else { 20.0 };
        let mut shown = cfg.outs.len();
        while shown > 0 && x + shown as f32 * step - dgap + if shown < cfg.outs.len() { 34.0 } else { 0.0 } > right + 1.0 {
            shown -= 1;
        }
        for (j, o) in cfg.outs.iter().enumerate().take(shown) {
            let label = self.out_name(o);
            let db = cfg.out_db(o);
            let kr = Rect::from_min_size(pos2(x, cy - 13.0), vec2(26.0, 26.0));
            let mut v = db;
            let (ch, kresp) = ua::db_knob(ui, kr.expand(6.0), egui::Id::unique(("baie_send", id, j)), &mut v, Course::Fader, ua::MAGENTA, true);
            kresp.hint(format!("Niveau du send vers {label} : glisse vers le haut ou le bas · double-clic : 0 dB"));
            let tx = kr.right() + kgap;
            let nr = Rect::from_min_max(pos2(tx, cy - 19.5), pos2(tx + dw + dgap - 7.0, cy - 4.5));
            let f = caps(13.0);
            p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &label.to_uppercase(), &f, nr.width()), f, ua::INK_D);
            let nresp = ui.interact(nr, egui::Id::unique(("baie_sendname", id, j)), Sense::click()).hint(format!("{label} · clic droit : retirer cette sortie"));
            let o2 = *o;
            nresp.context_menu(|ui| {
                if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    ui.close();
                }
            });
            let (typed, lresp) = ua::db_lcd(ui, Rect::from_min_size(pos2(tx, cy - 2.5), vec2(dw, 22.0)), egui::Id::unique(("baie_send_db", id, j)), &mut v, Course::Fader, (ua::LCD, if small { 13.0 } else { 14.0 }, false));
            lresp.hint(format!("Niveau du send vers {label}, en chiffres · clic : écrire la valeur"));
            if ch || typed {
                self.rack.set_gain(Gain::Send(id, *o), v);
            }
            x += step;
        }
        if shown < cfg.outs.len() {
            let tr = p.text(pos2(x, cy), Align2::LEFT_CENTER, format!("+ {}", cfg.outs.len() - shown), caps(14.0), ua::INK_D);
            let names: Vec<String> = cfg.outs[shown..].iter().map(|o| self.out_name(o)).collect();
            ui.interact(tr.expand(4.0), egui::Id::unique(("baie_more_sends", id)), Sense::hover()).hint(format!("Aussi vers : {} (leurs niveaux sont sur la Console)", names.join(", ")));
        }

        // Volume : afficheur, fader couché, niveau, crête.
        let y = r.bottom() - ua::HFADER_H - if small { 4.0 } else { 7.0 };
        let (vw, pw) = if small { (78.0, 50.0) } else { (86.0, 56.0) };
        p.text(pos2(left, y + 12.0), Align2::LEFT_CENTER, "VOLUME", caps(13.0), ua::INK_D);
        let vr = Rect::from_min_size(pos2(left + lw, y), vec2(vw, 24.0));
        let mut vol = cfg.out_gain_db;
        let (typed, vresp) = ua::db_lcd(ui, vr, egui::Id::unique(("baie_vol", id)), &mut vol, Course::Fader, (ua::LCD, 14.0, false));
        vresp.hint("Volume du rack, en chiffres · clic : écrire la valeur");
        let room = right - pw - 8.0 - 14.0 - (vr.right() + 14.0);
        let fw = (room * if small { 0.56 } else { 0.54 }).round();
        let fr = Rect::from_min_size(pos2(vr.right() + 14.0, y), vec2(fw, ua::HFADER_H));
        let (ch, fresp) = ua::hfader(ui, fr, egui::Id::unique(("baie_fader", id)), &mut vol);
        fresp.hint("Volume du rack : glisse, ou molette · double-clic : 0 dB");
        let bars = Rect::from_min_size(pos2(fr.right() + 14.0, y), vec2(room - fw, 23.0));
        self.baie_levels(ui, "baie_outmeter", id, 2, bars, Rect::from_min_size(pos2(right - pw, y), vec2(pw, 26.0)), "Sortie du rack, après le volume, gauche et droite, et son peak");
        ua::level_scale(&p, bars.left() + 2.0, y + 36.0, bars.width() - 4.0, 13.0);
        if ch || typed {
            self.rack.set_gain(Gain::Rack(id), vol);
        }
    }

    // -----------------------------------------------------------------------
    // À droite : l'unité choisie
    // -----------------------------------------------------------------------
    fn baie_side(&mut self, ui: &mut egui::Ui, r: Rect, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let pad = if small { 12.0 } else { 14.0 };
        let inner = Rect::from_min_max(pos2(r.left() + pad, r.top() + pad - 2.0), r.max - vec2(pad, pad));
        let (x0, w) = (inner.left(), inner.width());
        let mut y = inner.top();
        let line = |y: f32, h: f32| Rect::from_min_size(pos2(x0, y), vec2(w, h));
        let k = self.rack.cur();
        let n = self.rack.chains[k].places().len();
        let Some(j) = self.sel_place() else {
            heading(&p, line(y, 22.0), "PLUGIN CHOISI", "");
            let g = p.layout("Le rack est vide. Ajoute un plugin de la liste\u{a0}: double-clic, ou glisse-le sur le rack.".to_string(), regular(15.0), ua::SCALE_INK, w);
            p.galley(pos2(x0, y + 32.0), g, ua::SCALE_INK);
            return;
        };
        let ch = &self.rack.chains[k];
        let place = ch.places()[j];
        let uid = ch.uid_at(place);
        let (loaded, entry) = match place {
            Place::Plugin(i) => (Some(&ch.plugins[i]), ch.plugins[i].entry.clone()),
            Place::Missing(m) => (None, ch.missing(m).entry.clone()),
        };
        let aside = ch.is_aside(uid);
        let on = loaded.is_some_and(|pl| !pl.flags.bypass.load(Ordering::Relaxed) && !pl.flags.faulted.load(Ordering::Relaxed)) && self.rack.session.racks[k].on;
        let (mix, latency, cpu) = loaded.map_or((1.0, 0, 0.0), |pl| (pl.mix(), pl.latency, f32::from_bits(pl.flags.cpu.load(Ordering::Relaxed))));
        let loaded = loaded.is_some();
        let gap = if small { 10.0 } else { 14.0 };
        let bh = if small { 28.0 } else { 32.0 };

        // Nom, marque, famille.
        heading(&p, line(y, 22.0), "PLUGIN CHOISI", &format!("{:02}", j + 1));
        y += 22.0;
        let (ns, nh, ss) = if small { (26.0, 32.0, 14.0) } else { (32.0, 40.0, 15.0) };
        let nf = FontId::new(ns, strong());
        p.text(line(y, nh).left_center(), Align2::LEFT_CENTER, fit(&p, &entry.name, &nf, w), nf, ua::LIT);
        y += nh;
        let sub = format!("{} · VST3 · {}", if entry.vendor.is_empty() { "Éditeur inconnu" } else { &entry.vendor }, family(&entry.sub_categories, &entry.name).1);
        p.text(line(y, 20.0).left_center(), Align2::LEFT_CENTER, fit(&p, &sub, &regular(ss), w), regular(ss), ua::SCALE_INK);
        y += 20.0 + gap;

        // Au pied : monter, descendre, retirer.
        let rm = Rect::from_min_size(pos2(x0, inner.bottom() - bh), vec2(w, bh));
        let mv = rm.translate(vec2(0.0, -bh - if small { 8.0 } else { 10.0 }));
        let half = (w - 6.0) / 2.0;
        let up = Rect::from_min_size(mv.min, vec2(half, bh));
        let down = Rect::from_min_size(pos2(up.right() + 6.0, mv.top()), vec2(half, bh));
        if dark_button(ui, up, egui::Id::unique(("baie_up", uid)), "MONTER", j > 0, 13.0).hint(if j > 0 { "Monter ce plugin d'un cran" } else { "Il est déjà en haut du rack" }).clicked() && j > 0 {
            actions.push(Action::MoveTo(k, uid, j - 1));
        }
        if dark_button(ui, down, egui::Id::unique(("baie_down", uid)), "DESCENDRE", j + 1 < n, 13.0).hint(if j + 1 < n { "Descendre ce plugin d'un cran" } else { "Il est déjà en bas du rack" }).clicked() && j + 1 < n {
            actions.push(Action::MoveTo(k, uid, j + 1));
        }
        if ua::button_ink(ui, rm, egui::Id::unique(("baie_rm", uid)), "RETIRER DU RACK…", ua::REMOVE_INK, 13.0).hint("Retirer ce plugin du rack (une confirmation est demandée)").clicked() {
            self.confirm_remove = Some((self.rack.chains[k].id, uid));
        }
        if !loaded {
            // Rien à régler : ce qui se passe, et quoi faire.
            let l = if aside { ASIDE } else { MISSING };
            draw_look(&p, Rect::from_min_size(pos2(x0, y), vec2(look_w(&p, l, 13.0, 9.0), 22.0)), l, 13.0);
            let g = p.layout(missing_note(aside).to_string(), regular(15.0), ua::SCALE_INK, w);
            p.galley(pos2(x0, y + 34.0), g, ua::SCALE_INK);
            return;
        }

        // Mélange.
        let mp = line(y, if small { 72.0 } else { 88.0 });
        ua::anthracite(&p, mp);
        ua::round_off(&p, mp, 4.0, ua::RAISED);
        let ks = if small { 52.0 } else { 66.0 };
        let kr = Rect::from_min_size(pos2(mp.left() + if small { 14.0 } else { 16.0 }, mp.center().y - ks / 2.0), vec2(ks, ks));
        let mut t = mix;
        let (ch, kresp) = ua::knob(ui, kr.expand(6.0), egui::Id::unique(("baie_mix", uid)), &mut t, 0.0, ua::CYAN, true, (0.01, 1.0));
        ua::say_value(ui, kresp.id, format!("{} %", (t * 100.0).round() as i32));
        if ch {
            self.rack.set_gain(Gain::Mix(uid), (t * 100.0).round() / 100.0);
        }
        kresp.hint("Mix : à fond = 100 % wet · glisse vers le haut ou le bas, ou molette · double-clic : à fond");
        let tx = kr.right() + if small { 16.0 } else { 20.0 };
        let (vs, dy) = if small { (28.0, 16.0) } else { (34.0, 19.0) };
        p.text(pos2(tx, mp.center().y - dy), Align2::LEFT_CENTER, "MIX", caps(13.0), ua::TITLE);
        p.text(pos2(tx, mp.center().y + 9.0), Align2::LEFT_CENTER, format!("{} %", (mix * 100.0).round() as i32), caps(vs), CYAN_INK);
        for (t, dy) in [("0 % : dry", -8.5), ("100 % : wet", 8.5)] {
            p.text(pos2(mp.right() - 10.0, mp.center().y + dy), Align2::RIGHT_CENTER, t, regular(13.0), ua::SCALE_INK);
        }
        y = mp.bottom() + 8.0;

        // Les scènes, et ce qui tient.
        let safe = self.rack.is_recall_safe(uid);
        let snaps: Vec<(String, Option<(bool, Scope)>)> = self.rack.session.snapshots.iter().map(|s| (s.name.clone(), s.entries.iter().find(|e| e.uid == uid).map(|e| (e.bypass, e.scope)))).collect();
        let all = |sc: Scope| !snaps.is_empty() && snaps.iter().all(|(_, e)| e.map(|x| x.1) == Some(sc));
        let current = if safe { 2 } else if all(Scope::Full) { 0 } else if all(Scope::BypassOnly) { 1 } else { 9 };
        let note = if snaps.is_empty() {
            Some("Pas encore de scène\u{a0}: règle ton rack, puis « Capturer une scène » dans la page Scènes.")
        } else if current == 9 {
            Some("Varie selon la scène (réglé scène par scène dans « Modifier »).")
        } else {
            None
        }
        .map(|t| p.layout(t.to_string(), regular(13.0), ua::SCALE_INK, w));
        let note_h = note.as_ref().map_or(0.0, |g| g.size().y + 6.0);
        let (seg_h, row) = if small { (40.0, 28.0) } else { (44.0, 32.0) };
        let stats_h = if small { 34.0 } else { 40.0 };
        let midi_h = gap - 2.0 + 22.0 + 4.0 + bh + 10.0;
        let room = mv.top() - midi_h - (y + 2.0 + 22.0 + 4.0 + seg_h + 6.0);
        let (show_stats, show_note, list_h) = side_fit(room, stats_h + gap - 2.0, note_h, snaps.len(), row);

        // Latence et charge.
        if show_stats {
            let sr = self.rack.engine.running.as_ref().map(|n| n.sample_rate as f32);
            let lat = sr.map_or("—".into(), |sr| format!("{:.1} ms", latency as f32 * 1000.0 / sr).replace('.', ","));
            let load = sr.map_or("—".into(), |_| format!("{:.1} %", if on { cpu * 100.0 } else { 0.0 }).replace('.', ","));
            let half = (w - 8.0) / 2.0;
            for (q, (label, val, hint)) in [("Latence", lat, "Retard ajouté par ce plugin"), ("CPU", load, "Charge : part du temps de calcul prise par ce plugin à chaque bloc de son")].into_iter().enumerate() {
                let br = Rect::from_min_size(pos2(x0 + q as f32 * (half + 8.0), y), vec2(half, stats_h));
                ua::well(&p, br, false);
                p.text(br.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, caps(13.0), ua::SCALE_INK);
                p.text(br.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, val, caps(15.0), ua::LCD);
                ui.interact(br, egui::Id::unique(("baie_stat", q)), Sense::hover()).hint(hint);
            }
            y += stats_h + gap - 2.0;
        }
        y += 2.0;

        // Ce que les scènes changent.
        heading(&p, line(y, 22.0), "CE QUE LES SCÈNES CHANGENT", "");
        y += 26.0;
        let unit = (w - 10.0) / 3.1;
        let mut sx = x0;
        for (q, (a, b, weight)) in [("RÉGLAGES", "+ BYPASS", 1.1), ("BYPASS", "SEUL", 1.0), ("SAFE", "PARTOUT", 1.0)].into_iter().enumerate() {
            let br = Rect::from_min_size(pos2(sx, y), vec2(unit * weight, seg_h));
            sx = br.right() + 5.0;
            let sel = current == q;
            let hint = match q {
                0 => "Toutes les scènes rappellent ses réglages et son état (ON ou bypass)",
                1 => "Toutes les scènes l'allument ou le mettent en bypass, sans toucher à ses réglages",
                _ => "Aucune scène ne touche ce plugin, même les prochaines (pratique pour un limiteur de sortie)",
            };
            let name = if b.is_empty() { a.to_string() } else { format!("{a} {b}") };
            let resp = ua::button(ui, br, egui::Id::unique(("baie_scope", q, uid)), Label::Text(""), sel.then_some(LIT), LIT_INK, true, 13.0);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, &name));
            let ink = if sel { LIT_INK } else { ua::TITLE };
            if b.is_empty() {
                p.text(br.center(), Align2::CENTER_CENTER, a, caps(13.0), ink);
            } else {
                p.text(br.center() - vec2(0.0, 7.5), Align2::CENTER_CENTER, a, caps(13.0), ink);
                p.text(br.center() + vec2(0.0, 7.5), Align2::CENTER_CENTER, b, caps(13.0), ink);
            }
            if resp.hint(hint).clicked() && !sel {
                match q {
                    2 => actions.push(Action::SetSafe(uid, true)),
                    _ => actions.push(Action::SetScopeAll(uid, if q == 0 { Scope::Full } else { Scope::BypassOnly })),
                }
            }
        }
        y += seg_h + 6.0;
        if let Some(g) = note.filter(|_| show_note) {
            p.galley(pos2(x0, y), g, ua::SCALE_INK);
            y += note_h;
        }
        if list_h > 0.0 {
            self.baie_scenes(ui, line(y, list_h), uid, safe, &snaps, row, actions);
            y += list_h;
        }
        y += gap - 2.0;

        // Commande MIDI.
        heading(&p, line(y, 22.0), "COMMANDE MIDI · BYPASS", "");
        y += 26.0;
        let learning = self.learning == Some(Target::Bypass(uid));
        let trig = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid));
        let wr = Rect::from_min_size(pos2(x0, y), vec2(w - 106.0, bh));
        ua::well(&p, wr, false);
        let t = if learning { "Appuie sur la touche MIDI…".to_string() } else { trig.map_or("Aucune".into(), |t| t.label()) };
        let tf = FontId::new(14.0, strong());
        p.text(wr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(&p, &t, &tf, wr.width() - 16.0), tf, if learning || trig.is_some() { ua::AMBER } else { ua::SCALE_INK });
        let ar = Rect::from_min_size(pos2(wr.right() + 6.0, y), vec2(100.0, bh));
        if ua::button(ui, ar, egui::Id::unique(("baie_learn", uid)), Label::Text("LEARN"), learning.then_some(ua::AMBER), LIT_INK, true, 13.0)
            .hint("Associe une note ou un CC au bypass de ce plugin : clique, puis touche ta pédale ou ton contrôleur")
            .clicked()
        {
            actions.push(Action::Learn(Target::Bypass(uid)));
        }
    }

    /// Ce que devient l'unité choisie dans chaque scène ; la scène en cours reste à l'écran.
    #[allow(clippy::too_many_arguments)]
    fn baie_scenes(&mut self, ui: &mut egui::Ui, r: Rect, uid: u64, safe: bool, snaps: &[(String, Option<(bool, Scope)>)], row: f32, actions: &mut Vec<Action>) {
        let active_scene = self.rack.session.active_snapshot;
        let running = self.rack.engine.is_running();
        let seen_id = egui::Id::unique("baie_scene_seen");
        let now = (uid, active_scene, r.height() as i32);
        let moved = ui.data(|d| d.get_temp::<(u64, Option<usize>, i32)>(seen_id)) != Some(now);
        ui.data_mut(|d| d.insert_temp(seen_id, now));
        let content = snaps.len() as f32 * row;
        let scrolls = content > r.height() + 0.5;
        let state = |e: &Option<(bool, Scope)>| match (safe, e) {
            (true, _) => ("Safe", false),
            (_, None) => ("Absent", false),
            (_, Some((_, Scope::Ignore))) => ("Pas touché", false),
            (_, Some((true, _))) => ("Bypass", false),
            (_, Some((false, _))) => ("On", true),
        };
        let sf = FontId::new(14.0, strong());
        let st_w = snaps.iter().map(|(_, e)| width(ui.painter(), state(e).0, &sf)).fold(52.0, f32::max);
        let out = ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            ui.spacing_mut().scroll.fade.strength = 0.0;
            // Hauteur imposée : par défaut, egui ne descend pas sous 64 px et déborderait sur la suite.
            egui::ScrollArea::vertical().id_salt("baie_scenes").auto_shrink([false, false]).min_scrolled_height(r.height()).max_height(r.height()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (s, (sname, e)) in snaps.iter().enumerate() {
                    let (rr, resp) = ui.allocate_exact_size(vec2(r.width() - if scrolls { 8.0 } else { 0.0 }, row), Sense::click());
                    let p = ui.painter();
                    let cur = active_scene == Some(s);
                    if cur && moved {
                        resp.scroll_to_me(None);
                    }
                    if cur {
                        p.rect_filled(rr, 4.0, ua::EDGE);
                    } else if resp.hovered() {
                        p.rect_filled(rr, 4.0, ua::RULE);
                    }
                    let cy = rr.center().y;
                    let num = p.text(pos2(rr.left() + 8.0, cy), Align2::LEFT_CENTER, (s + 1).to_string(), caps(14.0), if cur { ua::YELLOW } else { ua::SCALE_INK });
                    let (txt, lit) = state(e);
                    let sx = rr.right() - 10.0 - st_w;
                    p.text(pos2(sx, cy), Align2::LEFT_CENTER, txt, sf.clone(), if lit { ua::TITLE } else { ua::SCALE_INK });
                    let lc = pos2(sx - 14.0, cy);
                    if !lit {
                        ua::led_off(p, lc, 3.5);
                    } else if running {
                        ua::led(p, lc, 4.0, ua::GREEN, true);
                    } else {
                        p.circle_filled(lc, 4.0, ua::GREEN_DIM);
                    }
                    let nx = (rr.left() + 32.0).max(num.right() + 8.0);
                    let nf = FontId::new(15.0, strong());
                    p.text(pos2(nx, cy), Align2::LEFT_CENTER, fit(p, sname, &nf, lc.x - 12.0 - nx), nf, ua::LIT);
                    if resp.hint(format!("Scène {} « {sname} » : {} · clic : modifier la scène", s + 1, txt.to_lowercase())).clicked() {
                        actions.push(Action::EditScene(s));
                    }
                }
            })
        });
        let track = Rect::from_min_max(pos2(r.right() - 4.0, r.top() + 2.0), r.max - vec2(0.0, 2.0));
        ua::scroll_mark(ui.painter(), track, out.inner.state.clamped_offset().y, r.height(), content);
    }
}

/// Pourquoi un plugin n'est pas chargé, et ce qui est gardé.
fn missing_note(aside: bool) -> &'static str {
    if aside {
        "Rack Live ne l'a pas chargé cette fois : il a planté, ou refusé de s'ouvrir. Sa place et ses réglages sont gardés : clique sur RÉESSAYER, ou attends le prochain lancement."
    } else {
        "Pas installé sur cet ordinateur. Sa place et ses réglages sont gardés : installe-le, puis clique sur ACTUALISER dans la liste des plugins."
    }
}

/// Essais : dessine sans fenêtre, avec les vraies polices, et rend chaque texte et sa place.
#[cfg(test)]
pub(super) fn textes(mut draw: impl FnMut(&Painter)) -> Vec<(String, Rect)> {
    let ctx = egui::Context::default();
    crate::ui::theme::install(&ctx);
    let mut out = Vec::new();
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| draw(ui.painter()));
        full.textures_delta.clear();
        out = full.shapes;
    }
    let text = |s: egui::epaint::ClippedShape| match s.shape {
        egui::Shape::Text(t) if !t.galley.text().is_empty() => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
        _ => None,
    };
    out.into_iter().filter_map(text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; 3] = [true; 3];

    #[test]
    fn the_rack_always_keeps_enough_width() {
        assert_eq!(cols(1600.0, ALL), Cols { left: 270.0, right: 350.0 });
        assert_eq!(cols(1280.0, ALL), Cols { left: 240.0, right: 300.0 });
        assert_eq!(cols(1200.0, ALL), Cols { left: 240.0, right: 300.0 }, "plus petite fenêtre : les trois colonnes tiennent");
        assert_eq!(cols(1090.0, ALL).right, 0.0, "écran plus étroit que prévu : la droite s'efface");
        assert_eq!(cols(1090.0, [false, false, true]), Cols { left: 0.0, right: 300.0 }, "et revient si la gauche est cachée");
        assert_eq!(cols(1280.0, [false, true, false]), Cols { left: 240.0, right: 0.0 });
    }

    /// Fenêtres de 1600 × 1000, 1280 × 720, 1200 × 640, et 1200 × 640 avec le bandeau de panne.
    #[test]
    fn the_rack_list_leaves_room_for_the_library() {
        assert_eq!(list_fit(906.0, 8, false, true), (48.0, 5.0, 8.0 * 53.0 - 5.0), "huit racks : tous visibles");
        assert_eq!(list_fit(630.0, 8, true, true), (38.0, 4.0, 8.0 * 42.0 - 4.0));
        for (inner, small) in [(906.0, false), (630.0, true), (550.0, true), (490.0, true)] {
            let (row, gap, view) = list_fit(inner, 16, small, true);
            assert!(view >= 5.0 * (row + gap) - gap, "au moins cinq racks : {view}");
            assert!(inner - LIST_TOP - view - list_gap(small) >= 32.0 + 40.0 + 36.0 + if small { 4.0 } else { 3.0 } * 32.0, "au moins trois familles, quatre dans une petite fenêtre");
            assert!(((view + gap) % (row + gap)).abs() < 0.01, "des lignes entières");
        }
        assert_eq!(list_fit(630.0, 8, true, false).0, 64.0, "sans la bibliothèque, les lignes s'aèrent");
    }

    #[test]
    fn units_tighten_before_they_scroll() {
        assert_eq!(unit_fit(628.0, 5, 12, false), (56.0, 5.0, 50.0));
        assert_eq!(unit_fit(318.0, 5, 12, true), (46.0, 4.0, 44.0));
        assert_eq!(unit_fit(258.0, 5, 12, true), (40.0, 4.0, 38.0), "bandeau de panne : plus serré, sans défiler");
        assert_eq!(unit_fit(264.0, 5, 12, true).0, 42.0);
        assert_eq!(unit_fit(628.0, 13, 24, false), (40.0, 4.0, 50.0), "24 U : treize plugins d'un coup");
        assert_eq!(unit_fit(300.0, 20, 12, true), (40.0, 4.0, 34.0), "au-delà, ça défile");
    }

    #[test]
    fn the_plugin_column_never_overlaps() {
        assert_eq!(side_fit(400.0, 52.0, 0.0, 6, 32.0), (true, true, 192.0), "tout tient");
        assert_eq!(side_fit(140.0, 42.0, 0.0, 6, 28.0), (true, true, 84.0));
        assert_eq!(side_fit(116.0, 42.0, 0.0, 6, 28.0), (false, true, 112.0), "petite fenêtre : les scènes d'abord");
        assert_eq!(side_fit(60.0, 42.0, 40.0, 6, 28.0), (false, false, 56.0), "la liste passe avant la remarque");
        assert_eq!(side_fit(60.0, 42.0, 40.0, 0, 28.0), (false, true, 0.0), "sans scène, la remarque dit quoi faire");
        for room in 0..400 {
            let room = room as f32;
            let (stats, note, list) = side_fit(room, 42.0, 40.0, 6, 28.0);
            assert!(if stats { 42.0 } else { 0.0 } + if note { 40.0 } else { 0.0 } + list <= room, "{room}");
        }
    }

    #[test]
    fn plugins_are_counted_in_words() {
        assert_eq!([plugins_text(0), plugins_text(1), plugins_text(5)], ["vide", "1 plugin", "5 plugins"]);
    }

    #[test]
    fn the_library_groups_and_searches() {
        let c = |name: &str, vendor: &str, sub: &str| ClassEntry { name: name.into(), vendor: vendor.into(), sub_categories: sub.into(), ..crate::vst::essai::gain() };
        let all = [c("Pro-Q 3", "FabFilter", "Fx|EQ"), c("alpha EQ", "Zed", "Fx|EQ"), c("Pro-R", "FabFilter", "Fx|Reverb"), c("Rien", "", "Fx|EQ")];
        let read = |l: &[Family]| l.iter().map(|g| (g.key.clone(), g.plugins.iter().map(|p| p.name.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let by_type = library(&all, "", false);
        assert_eq!(by_type.len(), 2);
        assert!(by_type.iter().any(|g| g.plugins.iter().map(|p| p.name.as_str()).eq(["alpha EQ", "Pro-Q 3", "Rien"])), "par nom, sans tenir compte des majuscules : {:?}", read(&by_type));
        assert_eq!(read(&library(&all, "fab", true)), [("FabFilter".to_string(), vec!["Pro-Q 3".to_string(), "Pro-R".to_string()])]);
        assert_eq!(read(&library(&all, "", true)).iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["FabFilter", "Zed", "Éditeur inconnu"]);
        assert!(library(&all, "introuvable", false).is_empty());
    }
}
