//! Page Scènes (planches validées le 29/12) : à gauche le conducteur ; au centre la scène en cours, ce
//! qui change au GO, puis Précédente et GO ; à droite les racks en accès direct et MUTE ALL. C'est ici
//! que les scènes se préparent : « Modifier la scène » s'ouvre au centre (`modifier.rs`), GO et les racks
//! restent là. En concert, c'est la page Jouer (`stage.rs`), avec les mêmes dessins.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Painter, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2};

use super::baie::{dark_button, dashed, first_fit, regular};
use super::console::{Menu, LIT, NAV_W};
use super::racks::{fit, ua_confirm_with, Ask};
use super::stage::{self, heading, Card, DisplayLook, GoLook, DIM, GREEN_INK};
use super::ua::{self, caps, Label};
use super::{assign, Action, App};
use crate::rack::Words;
use crate::control::{self, Target};
use crate::session::Scope;
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{self, Hint};

/// Texte rouge lisible sur le sombre.
pub(super) const REMOVE_INK: Color32 = ua::REMOVE_INK;
/// Bouton à trois points d'une scène.
const DOTS: f32 = 28.0;

/// Ce que GO fait à un plugin.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Change {
    Settings,
    Bypass,
    On,
}

impl Change {
    pub(super) fn look(self) -> (&'static str, Color32) {
        match self {
            Change::Settings => ("RÉGLAGES", GREEN_INK),
            Change::Bypass => ("BYPASS", ua::PALE_HI),
            Change::On => ("ON", GREEN_INK),
        }
    }
}

/// Une ligne de « Au GO, ça change ».
pub(super) struct GoLine {
    pub(super) color: Color32,
    pub(super) rack_id: u64,
    pub(super) rack: String,
    pub(super) plugin: String,
    pub(super) change: Change,
}

/// Une scène que l'on fait glisser dans le conducteur : sa place, et où on l'a prise.
#[derive(Clone, Copy)]
struct SceneDrag {
    from: usize,
    grab: Vec2,
}

/// Place d'une scène lâchée au trait `gap` (0 : avant la première). Rien si elle ne bouge pas.
fn drop_place(from: usize, gap: usize) -> Option<usize> {
    let to = if gap > from { gap - 1 } else { gap };
    (to != from).then_some(to)
}

// ---------------------------------------------------------------------------
// Ce qui tient dans la fenêtre
// ---------------------------------------------------------------------------

/// Mesures de la page.
#[derive(Clone, Copy, Debug)]
struct Fit {
    small: bool,
    left: f32,
    right: f32,
    pad: f32,
    gap: f32,
    /// Rangées de « Au GO, ça change » (0 : caché), et hauteur du panneau.
    rows: usize,
    changes: f32,
    go: f32,
    /// Hauteur de la scène en cours.
    now: f32,
}

impl Fit {
    /// `w`, `h` : la page ; `window` : la hauteur de la fenêtre, qui choisit la taille des textes (un
    /// bandeau de panne ne doit pas la changer) ; `show` : « Au GO » et les racks.
    fn of(w: f32, h: f32, window: f32, show: [bool; 2]) -> Self {
        let small = w < 1400.0 || window < 860.0;
        let wide = w >= 1560.0;
        let left = if small { 240.0 } else if wide { 320.0 } else { 280.0 };
        let right = if !show[1] { 0.0 } else if small { 240.0 } else if wide { 300.0 } else { 270.0 };
        let (pad, gap) = if small { (10.0, 8.0) } else { (14.0, 12.0) };
        let room = h - 2.0 * pad;
        let rows = if !show[0] { 0 } else if room > if small { 560.0 } else { 780.0 } { 3 } else { 2 };
        let changes = match (rows, small) {
            (0, _) => 0.0,
            (n, true) => 59.0 + 35.0 * n as f32,
            (n, false) => 78.0 + 56.0 * n as f32,
        };
        let rest = room - gap - if rows > 0 { changes + gap } else { 0.0 };
        // La planche, puis ce qui reste se partage entre la scène en cours et GO.
        let go = if small { (190.0 + (rest - 450.0) * 0.48).clamp(140.0, 300.0) } else { (240.0 + (rest - 632.0) * 0.55).clamp(170.0, 380.0) };
        let go = go.round();
        Fit { small, left, right, pad, gap, rows, changes, go, now: rest - go }
    }
    fn or(&self, big: f32, small: f32) -> f32 {
        if self.small { small } else { big }
    }
}

// ---------------------------------------------------------------------------
// Une scène du conducteur
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum When {
    Past,
    Current,
    Next,
    Later,
}

struct Cue<'a> {
    at: usize,
    name: &'a str,
    note: &'a str,
    midi: Option<String>,
    when: When,
    /// En cours, mais les racks ont bougé depuis.
    moved: bool,
    small: bool,
}

impl Cue<'_> {
    fn dots(&self, r: Rect) -> Rect {
        Rect::from_center_size(pos2(r.right() - if self.small { 3.0 } else { 8.0 } - DOTS / 2.0, r.center().y), vec2(DOTS, DOTS))
    }
    /// Où commence le nom.
    fn text_x(&self, r: Rect) -> f32 {
        r.left() + if self.small { 34.0 } else { 52.0 }
    }

    /// `veil` : éclaircit (souris dessus) ou assombrit (enfoncée) ; `named` : dessiner le nom.
    fn draw(&self, p: &Painter, r: Rect, veil: Color32, named: bool) {
        let (fill, edge, ink, num, sub_ink) = match self.when {
            When::Current => (ua::YELLOW, ua::YELLOW, ua::INK, ua::INK, ua::INK),
            When::Next => (ua::GREEN_BG, ua::GREEN, LIT, GREEN_INK, GREEN_INK),
            When::Past => (ua::INK_S, ua::RULE, ua::SOFT, ua::SOFT, ua::SOFT),
            When::Later => (ua::TILE, ua::KEY, LIT, DIM, DIM),
        };
        p.rect_filled(r, 6.0, fill);
        p.rect_filled(r, 6.0, veil);
        p.rect_stroke(r, 6.0, Stroke::new(if matches!(self.when, When::Current | When::Next) { 2.0 } else { 1.0 }, edge), StrokeKind::Inside);
        let small = self.small;
        let nx = r.left() + if small { 17.0 } else { 26.0 };
        p.text(pos2(nx, r.center().y), Align2::CENTER_CENTER, (self.at + 1).to_string(), caps(if small { 18.0 } else { 24.0 }), num);

        let x = self.text_x(r);
        let w = self.dots(r).left() - if small { 6.0 } else { 10.0 } - x;
        let (sub, sf) = match self.when {
            When::Current => (if self.moved { "En cours · modifiée" } else { "En cours" }, caps(14.0)),
            When::Next => ("Suivante", caps(14.0)),
            _ => (self.note, regular(14.0)),
        };
        let nf = caps(if small { 17.0 } else { 21.0 });
        let two = !sub.is_empty() || self.midi.is_some();
        let cy = r.center().y;
        if named {
            let y = if !two { cy } else if small { cy - 9.0 } else { cy - 10.5 };
            p.text(pos2(x, y), Align2::LEFT_CENTER, fit(p, self.name, &nf, w), nf, ink);
        }
        if !two {
            return;
        }
        let y = if small { cy + 11.0 } else { cy + 14.0 };
        let gap = if small { 5.0 } else { 8.0 };
        // « En cours » et « Suivante » se lisent toujours en entier ; une note laisse la place à la commande.
        let state = matches!(self.when, When::Current | When::Next);
        let tf = caps(13.0);
        let tag = self.midi.as_ref().map(|t| {
            let taken = if state { p.layout_no_wrap(sub.to_string(), sf.clone(), ink).size().x + gap } else { 0.0 };
            fit(p, t, &tf, (w - taken - 12.0).max(20.0))
        });
        let tag_w = tag.as_ref().map_or(0.0, |t| p.layout_no_wrap(t.clone(), tf.clone(), ink).size().x + 12.0);
        let mut tx = x;
        if !sub.is_empty() {
            let room = if state || tag.is_none() { w } else { w - tag_w - gap };
            tx = p.text(pos2(x, y), Align2::LEFT_CENTER, fit(p, sub, &sf, room), sf, sub_ink).right() + gap;
        }
        if let Some(t) = tag {
            let tr = Rect::from_min_size(pos2(tx, y - 9.5), vec2(tag_w, 19.0));
            let ink = if self.when == When::Current {
                p.rect_stroke(tr, 3.0, Stroke::new(1.5, ua::INK), StrokeKind::Inside);
                ua::INK
            } else {
                p.rect_filled(tr, 3.0, ua::WELL_BG);
                ua::AMBER
            };
            p.text(tr.center(), Align2::CENTER_CENTER, t, tf, ink);
        }
    }

    /// Les trois points, blancs quand le menu est ouvert.
    fn draw_dots(&self, p: &Painter, r: Rect, hot: bool, open: bool) {
        if open {
            p.rect_filled(r, 4.0, LIT);
        } else if hot {
            p.rect_filled(r, 4.0, if self.when == When::Current { Color32::from_black_alpha(40) } else { Color32::from_white_alpha(38) });
        }
        let ink = if open || self.when == When::Current { ua::INK } else { ua::PALE_HI };
        for dx in [-5.5, 0.0, 5.5] {
            p.circle_filled(r.center() + vec2(dx, 0.0), 1.9, ink);
        }
    }
}

fn menu_frame() -> Frame {
    let shadow = egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(170) };
    Frame::NONE.fill(ua::RAISED).stroke(Stroke::new(1.0, ua::INK_S2)).corner_radius(6).inner_margin(Margin::same(6)).shadow(shadow)
}

/// Une ligne du menu d'une scène.
fn menu_item(ui: &mut egui::Ui, text: &str, on: bool, ink: Color32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
    let p = ui.painter();
    if on && (resp.hovered() || resp.has_focus()) {
        p.rect_filled(r, 4.0, ua::EDGE_LOW);
    }
    p.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, text, regular(16.0), if on { ink } else { ua::SEC_FADE });
    let hit = on && resp.clicked();
    if hit {
        ui.close();
    }
    hit
}

fn menu_line(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
    ui.painter().line_segment([pos2(r.left() + 8.0, r.center().y), pos2(r.right() - 8.0, r.center().y)], Stroke::new(1.0, ua::EDGE_LOW));
}

impl App {
    /// Montre ou cache « Au GO, ça change » ou les racks (menu « Afficher »).
    pub(super) fn scenes_toggle(&mut self, i: usize) {
        self.rack.session.scenes_show[i] ^= true;
        self.rack.mark_dirty();
    }

    pub(super) fn scenes_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let z = Fit::of(area.width(), area.height(), ui.ctx().content_rect().height(), self.rack.session.scenes_show);
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        let left = Rect::from_min_size(pos2(nav.right(), area.top()), vec2(z.left, area.height()));
        let right = Rect::from_min_max(pos2(area.right() - z.right, area.top()), area.max);
        let center = Rect::from_min_max(pos2(left.right(), area.top()), pos2(right.left(), area.bottom()));

        self.ua_nav(ui, nav, actions, Menu::Scenes);
        self.sc_left(ui, left, &z, actions);
        self.sc_center(ui, center, &z, actions);
        if z.right > 0.0 {
            self.sc_right(ui, right, &z, actions);
        }
    }

    /// Annuler a pu remettre, retirer ou déplacer une scène : ce qui en désignait une par son rang se
    /// referme, et « depuis 02:14 » continue.
    pub(crate) fn scenes_put_back(&mut self) {
        let now = self.rack.current_scene();
        for s in [&mut self.stage_seen, &mut self.cues_seen, &mut self.show_seen] {
            *s = s.map(|_| now);
        }
        self.scene_since = self.scene_since.map(|(_, t0)| (now, t0));
        self.close_scene_editor();
        self.renaming = None;
        self.confirm_scene_delete = None;
        self.confirm_scene_update = None;
        if matches!(self.learning, Some(Target::Scene(_))) {
            self.learning = None;
        }
        self.midi_draft = None;
    }

    /// Une scène a changé de place, ou elle est partie : ce qui la montrait du doigt la suit.
    /// `to` : la nouvelle place de chaque scène (rien : supprimée).
    pub(super) fn scenes_renumbered(&mut self, to: impl Fn(usize) -> Option<usize>) {
        let seen = |s: Option<Option<usize>>| s.map(|a| a.and_then(&to));
        self.stage_seen = seen(self.stage_seen);
        self.cues_seen = seen(self.cues_seen);
        self.show_seen = seen(self.show_seen);
        // « depuis 02:14 » ne repart pas de zéro.
        self.scene_since = self.scene_since.map(|(a, t0)| (a.and_then(&to), t0));
        self.editing_scene = self.editing_scene.and_then(&to);
        self.renaming = self.renaming.take().and_then(|(i, t)| Some((to(i)?, t)));
        self.confirm_scene_delete = self.confirm_scene_delete.and_then(&to);
        self.confirm_scene_update = self.confirm_scene_update.and_then(&to);
        if let Some(Target::Scene(k)) = self.learning {
            self.learning = to(k).map(Target::Scene);
        }
        // Une assignation ouverte dans la page MIDI peut viser une scène : elle se rouvre d'un clic.
        if self.midi_draft.as_ref().is_some_and(assign::Draft::is_scene) {
            self.midi_draft = None;
            self.midi_learn_draft = false;
        }
    }

    // -----------------------------------------------------------------------
    // Conducteur
    // -----------------------------------------------------------------------
    fn sc_left(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, ua::DARK);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let inner = r.shrink(z.or(12.0, 10.0));
        let gap = z.or(8.0, 6.0);
        let n = self.rack.session.snapshots.len();
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), z.or(24.0, 20.0)));
        heading(&p, head, z.or(15.0, 14.0), "CONDUCTEUR", &format!("{n} scène{}", if n > 1 { "s" } else { "" }));

        let cap_r = Rect::from_min_max(pos2(inner.left(), inner.bottom() - z.or(44.0, 36.0)), inner.max);
        if dark_button(ui, cap_r, egui::Id::unique("sc_capture"), "+ CAPTURER UNE SCÈNE", true, z.or(15.0, 14.0))
            .hint("Nouvelle scène avec les réglages actuels de tous les racks : elle se rappelle d'un clic, d'une touche, du GO ou en MIDI")
            .clicked()
        {
            actions.push(Action::SnapNew);
        }

        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + gap), pos2(inner.right(), cap_r.top() - gap - 4.0));
        if n == 0 {
            let er = Rect::from_min_size(list.min, vec2(list.width(), z.or(96.0, 72.0)));
            dashed(&p, er, ua::EDGE_SILVER);
            p.text(er.center(), Align2::CENTER_CENTER, "Aucune scène", regular(16.0), DIM);
            return;
        }
        let row = z.or(68.0, 50.0);
        let pitch = row + gap;
        let content = n as f32 * pitch - gap;
        let scrolls = content > list.height() + 0.5;
        // Le contour de la scène qu'on modifie dépasse un peu.
        const EDGE: f32 = 4.0;
        let view = list.expand(EDGE);
        let row_w = list.width() - if scrolls { 12.0 } else { 0.0 };
        let active = self.rack.current_scene();
        let moved = self.cues_seen != Some(active);
        let ctx = ui.ctx().clone();
        let drag = egui::DragAndDrop::payload::<SceneDrag>(&ctx).map(|d| *d);
        let mut drop = None;
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(view), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical().id_salt("sc_list").auto_shrink([false, false]).show(ui, |ui| {
                    let (all, _) = ui.allocate_exact_size(vec2(row_w, content) + Vec2::splat(2.0 * EDGE), Sense::hover());
                    let all = all.shrink(EDGE);
                    let place = |i: usize| Rect::from_min_size(pos2(all.left(), all.top() + i as f32 * pitch), vec2(row_w, row));
                    for i in 0..n {
                        self.sc_cue(ui, i, place(i), z.small, drag.is_some_and(|d| d.from == i), actions);
                    }
                    // La scène en cours et la suivante restent en vue, sans toucher à la liste.
                    if moved {
                        let k = active.or_else(|| self.rack.next_scene()).unwrap_or(0);
                        ui.scroll_to_rect(place(k).expand2(vec2(0.0, pitch)), Some(egui::Align::Center));
                    }
                    let (Some(d), Some(pos)) = (drag, ctx.pointer_interact_pos()) else { return };
                    // Près d'un bord, la liste défile.
                    let edge = if pos.y < list.top() + 24.0 { 9.0 } else if pos.y > list.bottom() - 24.0 { -9.0 } else { 0.0 };
                    if edge != 0.0 && scrolls {
                        ui.scroll_with_delta(vec2(0.0, edge));
                        ctx.request_repaint();
                    }
                    if !r.contains(pos) {
                        return;
                    }
                    let gap_at = (((pos.y - d.grab.y + row / 2.0 - all.top()) / pitch).round().max(0.0) as usize).min(n);
                    drop = drop_place(d.from, gap_at);
                    if drop.is_some() {
                        let y = all.top() + gap_at as f32 * pitch - gap / 2.0;
                        let line = Rect::from_center_size(pos2(all.center().x, y), vec2(row_w, 6.0));
                        ui.painter().rect_filled(line.expand(3.0), 6.0, Color32::from_white_alpha(40));
                        ui.painter().rect_filled(line, 3.0, LIT);
                    }
                })
            })
            .inner;
        self.cues_seen = Some(active);
        if scrolls {
            let track = Rect::from_min_max(pos2(list.right() - 6.0, list.top()), list.max);
            p.rect_filled(track, 3.0, ua::BAR_BG);
            ua::scroll_mark(&p, track, out.state.clamped_offset().y, list.height(), content);
        }
        let Some(d) = drag.filter(|d| d.from < n) else { return };
        self.sc_ghost(&ctx, d, vec2(row_w, row), z.small);
        widgets::set_hint(&ctx, format!("{} · lâche-la à sa nouvelle place", self.rack.session.snapshots[d.from].name));
        if ctx.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(&ctx);
            if let Some(to) = drop {
                actions.push(Action::SnapMove(d.from, to));
            }
        }
    }

    fn cue(&self, at: usize, small: bool) -> Cue<'_> {
        let s = &self.rack.session.snapshots[at];
        let (active, next) = (self.rack.current_scene(), self.rack.next_scene());
        let when = if active == Some(at) {
            When::Current
        } else if next == Some(at) {
            When::Next
        } else if active.or(self.rack.session.resume_snapshot).is_some_and(|a| at < a) {
            When::Past
        } else {
            When::Later
        };
        let note = s.note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        let midi = control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(at)).map(|t| t.tag());
        Cue { at, name: &s.name, note, midi, when, moved: when == When::Current && self.scene_moved.0, small }
    }

    /// La scène tenue par la souris.
    fn sc_ghost(&self, ctx: &egui::Context, d: SceneDrag, size: Vec2, small: bool) {
        let Some(pos) = ctx.pointer_interact_pos() else { return };
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("sc_ghost")));
        let r = Rect::from_min_size(pos - d.grab, size);
        let shadow = egui::epaint::Shadow { offset: [0, 12], blur: 26, spread: 0, color: Color32::from_black_alpha(190) };
        p.add(shadow.as_shape(r, 6.0));
        let c = self.cue(d.from, small);
        c.draw(&p, r, Color32::TRANSPARENT, true);
        c.draw_dots(&p, c.dots(r), false, false);
        p.rect_stroke(r, 6.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
    }

    /// Une scène du conducteur : jaune en cours, cerclée de vert si c'est la suivante, éteinte une fois passée.
    fn sc_cue(&mut self, ui: &mut egui::Ui, i: usize, r: Rect, small: bool, held: bool, actions: &mut Vec<Action>) {
        let resp = ui.interact(r, egui::Id::unique(("sc_cue", i)), Sense::click_and_drag());
        if held {
            dashed(ui.painter(), r, ua::EDGE_SILVER);
            return;
        }
        let naming = matches!(&self.renaming, Some((k, _)) if *k == i);
        let c = self.cue(i, small);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), c.when == When::Current, c.name));
        let dr = c.dots(r);
        let dots = ui.interact(dr, egui::Id::unique(("sc_dots", i)), Sense::click());
        dots.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("Menu de la scène {}", i + 1)));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&dots));
        let veil = if resp.is_pointer_button_down_on() && !naming {
            Color32::from_black_alpha(60)
        } else if resp.hovered() && !naming {
            Color32::from_white_alpha(if c.when == When::Current { 50 } else { 14 })
        } else {
            Color32::TRANSPARENT
        };
        let p = ui.painter().clone();
        c.draw(&p, r, veil, !naming);
        c.draw_dots(&p, dr, dots.hovered(), open);
        if self.editing_scene == Some(i) {
            p.rect_stroke(r.expand(2.0), 8.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
        }
        let recall = if self.editing_scene.is_some() {
            if self.editing_scene == Some(i) { "celle que tu modifies" } else { "clic : modifier celle-ci (GO et RAPPELER la jouent)" }
        } else if c.moved { "tes racks ont changé depuis · clic : la rappeler telle qu'enregistrée" } else { "clic : la rappeler" };
        let mut hint = format!("Scène {} « {} » · {recall} · glisser : la déplacer · clic droit ou ··· : renommer, modifier, MIDI", i + 1, c.name);
        if let Some(t) = &c.midi {
            hint += &format!(" · {t}");
        }
        let (x, lone) = (c.text_x(r), c.note.is_empty() && c.midi.is_none() && matches!(c.when, When::Past | When::Later));
        // Pas de double-clic ici : son premier clic rappellerait la scène avant de la renommer.
        let resp = resp.hint(hint);
        let dots = dots.hint("Renommer, modifier, commande MIDI, déplacer, supprimer");
        if naming {
            let h = if small { 24.0 } else { 28.0 };
            let y = if lone { r.center().y } else { r.center().y - if small { 9.0 } else { 10.5 } };
            self.sc_rename(ui, i, Rect::from_min_max(pos2(x - 2.0, y - h / 2.0), pos2(dr.left() - 6.0, y + h / 2.0)), small);
        } else if self.learn_spot(&resp, Target::Scene(i), actions) {
        } else if resp.drag_started() {
            let grab = ui.input(|x| x.pointer.press_origin()).map_or(vec2(20.0, r.height() / 2.0), |o| o - r.min);
            resp.dnd_set_drag_payload(SceneDrag { from: i, grab });
        } else if resp.clicked() {
            // Pendant « Modifier la scène », rien ne doit s'entendre par surprise.
            actions.push(if self.editing_scene.is_some() { Action::EditScene(i) } else { Action::SnapRecall(i) });
        }
        egui::Popup::menu(&dots).frame(menu_frame()).width(350.0).show(|ui| self.sc_menu(ui, i, actions));
        egui::Popup::context_menu(&resp).frame(menu_frame()).width(350.0).show(|ui| self.sc_menu(ui, i, actions));
    }

    /// Le nom, modifié sur place : Entrée valide, Échap annule.
    fn sc_rename(&mut self, ui: &mut egui::Ui, i: usize, r: Rect, small: bool) {
        let Some((_, text)) = &mut self.renaming else { return };
        let p = ui.painter().clone();
        p.rect_filled(r, 3.0, ua::WELL_BG);
        let te = super::modifier::text_field(ui, r.shrink2(vec2(8.0, 0.0)), egui::Id::unique(("sc_rename", i)), text, caps(if small { 16.0 } else { 20.0 }), LIT, "");
        p.rect_stroke(r, 3.0, Stroke::new(2.0, LIT), StrokeKind::Inside);
        let (enter, escape) = ui.input(|x| (x.key_pressed(egui::Key::Enter), x.key_pressed(egui::Key::Escape)));
        if escape {
            self.renaming = None;
        } else if te.lost_focus() || enter {
            let t = text.trim().to_string();
            self.renaming = None;
            if !t.is_empty() {
                self.rack.write(Words::Scene(i), &t);
            }
        } else if !te.has_focus() {
            te.request_focus();
        }
    }

    /// Menu d'une scène : bouton ··· ou clic droit.
    fn sc_menu(&mut self, ui: &mut egui::Ui, i: usize, actions: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let n = self.rack.session.snapshots.len();
        let ink = ua::TITLE;
        if menu_item(ui, "Rappeler", true, ink) {
            actions.push(Action::SnapRecall(i));
        }
        if menu_item(ui, "Remplacer par les réglages actuels…", true, ink) {
            self.confirm_scene_update = Some(i);
        }
        if menu_item(ui, "Renommer", true, ink) {
            self.renaming = Some((i, self.rack.session.snapshots[i].name.clone()));
        }
        if menu_item(ui, "Modifier : ce qu'elle change, note…", true, ink) {
            actions.push(Action::EditScene(i));
        }
        if menu_item(ui, "MIDI Learn", true, ink) {
            actions.push(Action::Learn(Target::Scene(i)));
        }
        menu_line(ui);
        if menu_item(ui, "Monter", i > 0, ink) {
            actions.push(Action::SnapMove(i, i - 1));
        }
        if menu_item(ui, "Descendre", i + 1 < n, ink) {
            actions.push(Action::SnapMove(i, i + 1));
        }
        menu_line(ui);
        if menu_item(ui, "Supprimer…", true, REMOVE_INK) {
            self.confirm_scene_delete = Some(i);
        }
    }

    /// Avant d'effacer des réglages enregistrés : remplacer ou supprimer une scène.
    pub(super) fn confirm_scenes(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let name = |app: &App, i: usize| app.rack.session.snapshots.get(i).map(|s| s.name.clone());
        if let Some(i) = self.confirm_scene_update {
            let Some(name) = name(self, i) else {
                self.confirm_scene_update = None;
                return;
            };
            let ask = Ask { titre: &format!("Remplacer la scène {} « {name} » ?", i + 1), texte: &format!("Elle prend les réglages actuels de tes racks. Son nom, sa note et ce qu'elle modifie restent. {}+Z la remet comme avant.", super::CTRL), oui: "REMPLACER", lit: LIT };
            match ua_confirm_with(ctx, "scene_update", &ask) {
                Some(true) => {
                    actions.push(Action::SnapUpdate(i));
                    self.confirm_scene_update = None;
                }
                Some(false) => self.confirm_scene_update = None,
                None => {}
            }
        } else if let Some(i) = self.confirm_scene_delete {
            let Some(name) = name(self, i) else {
                self.confirm_scene_delete = None;
                return;
            };
            let ask = Ask { titre: &format!("Supprimer la scène {} « {name} » ?", i + 1), texte: &format!("Elle quitte le conducteur ; tes racks ne changent pas. {}+Z la remet.", super::CTRL), oui: "SUPPRIMER", lit: ua::RED };
            match ua_confirm_with(ctx, "scene", &ask) {
                Some(true) => {
                    actions.push(Action::SnapDelete(i));
                    self.confirm_scene_delete = None;
                }
                Some(false) => self.confirm_scene_delete = None,
                None => {}
            }
        }
    }

    // -----------------------------------------------------------------------
    // Centre
    // -----------------------------------------------------------------------
    fn sc_center(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let inner = r.shrink(z.pad);
        let n = self.rack.session.snapshots.len();
        let editing = self.editing_scene.filter(|k| *k < n);
        self.editing_scene = editing;
        let go_h = if n == 0 { z.or(200.0, 150.0) } else if editing.is_some() { z.or(112.0, 78.0) } else { z.go };
        let go = Rect::from_min_max(pos2(inner.left(), inner.bottom() - go_h), inner.max);
        let top = Rect::from_min_max(inner.min, pos2(inner.right(), go.top() - z.gap));
        if n == 0 {
            self.sc_first(ui, top, z, actions);
        } else if let Some(k) = editing {
            self.scene_editor(ui, top, k, z.small, actions);
        } else {
            self.sc_now(ui, Rect::from_min_size(top.min, vec2(top.width(), z.now)), z, actions);
            if z.rows > 0 {
                self.sc_changes(ui, Rect::from_min_max(pos2(top.left(), top.bottom() - z.changes), top.max), z);
            }
        }
        let slim = editing.is_some();
        let s = z.small;
        let pick = |big: f32, small: f32, slim_big: f32, slim_small: f32| match (slim, s) {
            (false, false) => big,
            (false, true) => small,
            (true, false) => slim_big,
            (true, true) => slim_small,
        };
        // Un GO plus haut que sur la planche grossit avec lui.
        let grow = if slim { 1.0 } else { (go.height() / z.or(240.0, 190.0)).clamp(0.74, 1.4) };
        let look = GoLook {
            prev_w: pick(180.0, 130.0, 180.0, 150.0),
            gap: z.gap,
            prev_pad: pick(20.0, 14.0, 10.0, 8.0),
            chevron: if slim { vec2(12.0, 21.0) } else if s { vec2(14.0, 25.0) } else { vec2(21.0, 36.0) },
            stroke: pick(5.5, 4.0, 3.5, 3.5),
            label: pick(17.0, 14.0, 17.0, 14.0),
            label_gap: pick(11.0, 10.0, 11.0, 10.0),
            label_low: 9.0,
            prev_one: if slim { [18.0, 16.0] } else if s { [20.0, 18.0] } else { [28.0, 24.0] },
            prev_two: if slim { [14.0, 13.0] } else if s { [17.0, 15.0] } else { [22.0, 19.0] },
            off: pick(44.0, 34.0, 36.0, 28.0),
            go: pick(150.0, 110.0, 92.0, 66.0) * grow,
            go_gap: z.or(26.0, 16.0),
            pad: pick(26.0, 18.0, 26.0, 18.0) * vec2(1.0, 0.0) + vec2(0.0, z.or(18.0, 11.0)),
            next: pick(24.0, 18.0, 16.0, 16.0),
            keys: z.or(16.0, 14.0),
            name: pick(74.0, 54.0, 46.0, 32.0) * grow,
            slim,
            plain_off: true,
        };
        self.go_block(ui, go, &look, actions);
    }

    /// Conducteur vide : quoi faire.
    fn sc_first(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let w = r.shrink(z.or(12.0, 8.0));
        stage::now_well(&p, w);
        let x = w.left() + z.or(60.0, 32.0);
        let room = w.right() - 24.0 - x;
        let s = z.or(56.0, 42.0);
        let title = stage::grand(&p, "Capture ta première scène", room, &[s, s * 0.86, s * 0.72], &[], caps, ua::YELLOW_PALE);
        let (line, lh) = (z.or(24.0, 18.0), z.or(34.0, 26.0));
        let lines = ["Règle tes racks comme tu les veux au début, puis capture.", "La scène retient les réglages et le bypass de tous les plugins."];
        let size = [line, line * 0.88, line * 0.76].into_iter().find(|s| lines.iter().all(|t| p.layout_no_wrap(t.to_string(), regular(*s), LIT).size().x <= room)).unwrap_or(13.0);
        let (g1, g2, bh) = (z.or(22.0, 14.0), z.or(32.0, 20.0), z.or(60.0, 46.0));
        let mut y = w.center().y - (title.size().y + g1 + 2.0 * lh + g2 + bh) / 2.0;
        let th = title.size().y;
        stage::put(&p, x - 2.0, y + th / 2.0, title);
        y += th + g1;
        for t in lines {
            p.text(pos2(x, y + lh / 2.0), Align2::LEFT_CENTER, t, regular(size), ua::INK_D);
            y += lh;
        }
        let br = Rect::from_min_size(pos2(x, y + g2), vec2(z.or(360.0, 280.0).min(room), bh));
        if ua::button(ui, br, egui::Id::unique("sc_capture_first"), Label::Text("+ CAPTURER UNE SCÈNE"), Some(LIT), ua::INK, true, z.or(19.0, 16.0))
            .hint("Nouvelle scène avec les réglages actuels de tous les racks")
            .clicked()
        {
            actions.push(Action::SnapNew);
        }
    }

    /// La scène en cours, et ce qu'on peut lui faire.
    fn sc_now(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let pad = z.or(12.0, 8.0);
        let bh = z.or(40.0, 32.0);
        let w = r.shrink(pad);
        let well = Rect::from_min_max(w.min, pos2(w.right(), w.bottom() - bh - pad));
        let look = DisplayLook {
            pad: z.or(30.0, 18.0),
            top: z.or(22.0, 9.0),
            bottom: z.or(20.0, 9.0),
            head_h: z.or(40.0, 28.0),
            head: z.or(26.0, 20.0),
            clock: z.or(40.0, 28.0),
            since: z.or(24.0, 18.0),
            since_gap: 9.0,
            since_dy: z.or(3.0, 2.0),
            note_one: if z.small { [22.0, 19.0, 17.0] } else { [30.0, 26.0, 23.0] },
            note_two: if z.small { [16.0, 14.0] } else { [22.0, 19.0] },
            // Le nom de la planche ; il suit la hauteur du bloc.
            name: z.or(133.0, 97.0) * (r.height() / z.or(392.0, 260.0)).clamp(0.7, 1.6),
            air: z.or(1.34, 1.14),
            idle: z.or(56.0, 40.0),
            idle_dy: z.or(18.0, 12.0),
            idle_gap: z.or(22.0, 16.0),
            idle_sub: if z.small { [18.0, 15.0] } else { [24.0, 19.0] },
        };
        let active = self.rack.current_scene();
        if let (Some(nr), Some(k)) = (self.now_display(ui, well, &look), active) {
            if ui.interact(nr, egui::Id::unique("sc_note"), Sense::click()).hint("Note de la scène · clic : la modifier").clicked() {
                actions.push(Action::EditScene(k));
            }
        }
        let f = z.or(14.0, 13.0);
        let row = Rect::from_min_max(pos2(w.left(), w.bottom() - bh), w.max);
        let a = Rect::from_min_size(row.min, vec2(((row.width() - pad) / 2.55).round(), bh));
        let b = Rect::from_min_max(pos2(a.right() + pad, row.top()), row.max);
        let none = "Aucune scène en cours : rappelle-en une, ou passe par le bouton ··· d'une scène";
        let edit = dark_button(ui, a, egui::Id::unique("sc_edit"), "MODIFIER LA SCÈNE", active.is_some(), f).hint(if active.is_some() { "Nom, note, commande MIDI, et ce que la scène change rack par rack" } else { none });
        let words = update_words(&p, b.width(), f);
        // Allumé quand il y a quelque chose à enregistrer.
        let moved = active.is_some() && self.scene_moved.0;
        let update = if moved {
            ua::button(ui, b, egui::Id::unique("sc_update"), Label::Text(words), Some(LIT), ua::INK, true, f)
        } else {
            dark_button(ui, b, egui::Id::unique("sc_update"), words, active.is_some(), f)
        };
        let update = update
            .hint(if moved { "Tes racks ne sont plus comme dans la scène : clique pour enregistrer les réglages de maintenant (une confirmation est demandée)" } else if active.is_some() { "Enregistre les réglages de maintenant dans la scène en cours (une confirmation est demandée)" } else { none });
        if let Some(k) = active {
            if edit.clicked() {
                actions.push(Action::EditScene(k));
            }
            if update.clicked() {
                self.confirm_scene_update = Some(k);
            }
        }
    }

    /// Ce que GO va changer en passant à la scène `next`, et les plugins protégés (« Voix lead · Pro-G »).
    pub(super) fn go_lines(&self, next: usize) -> (Vec<GoLine>, Vec<String>) {
        let s = &self.rack.session;
        let Some(snap) = s.snapshots.get(next) else { return (Vec::new(), Vec::new()) };
        let (mut out, mut safe) = (Vec::new(), Vec::new());
        for e in &snap.entries {
            if e.scope == Scope::Ignore {
                continue;
            }
            let Some((k, i)) = self.rack.locate(e.uid) else { continue };
            let plug = &self.rack.chains[k].plugins[i];
            let cfg = &s.racks[k];
            if s.recall_safe.contains(&e.uid) {
                safe.push(format!("{} · {}", cfg.name, plug.entry.name));
                continue;
            }
            let now_bypass = plug.flags.bypass.load(Ordering::Relaxed);
            let change = if e.bypass != now_bypass {
                if e.bypass {
                    Change::Bypass
                } else {
                    Change::On
                }
            } else if e.scope == Scope::Full && self.rack.changes_settings(e) {
                Change::Settings
            } else {
                continue;
            };
            out.push(GoLine { color: rack_color(cfg.color), rack_id: self.rack.chains[k].id, rack: cfg.name.clone(), plugin: plug.entry.name.clone(), change });
        }
        safe.dedup();
        (out, safe)
    }

    /// « Au GO, ça change » : les plugins un par un, sur deux colonnes, dans le même ordre que dans Jouer.
    fn sc_changes(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        ui.interact(r, egui::Id::unique("sc_changes"), Sense::hover()).hint("Ce que GO va changer dans les racks en passant à la scène suivante");
        let next = self.rack.next_scene();
        let (lines, safe) = next.map(|k| self.go_lines(k)).unwrap_or_default();
        let (pad, gx, gy, rh) = (z.or(16.0, 10.0), z.or(12.0, 8.0), z.or(8.0, 5.0), z.or(48.0, 30.0));
        let (x, w) = (r.left() + pad, r.width() - 2.0 * pad);
        let head = Rect::from_min_size(pos2(x, r.top() + pad - 4.0), vec2(w, z.or(24.0, 20.0)));
        let count = if lines.is_empty() { String::new() } else { format!("{} plugin{}", lines.len(), if lines.len() > 1 { "s" } else { "" }) };
        heading(&p, head, z.or(15.0, 14.0), "AU PROCHAIN GO", &count);
        let top = head.bottom() + gy;
        let foot_f = z.or(15.0, 13.0);
        let mut foot_y = top + z.rows as f32 * (rh + gy) + 10.0;
        let cw = ((w - gx) / 2.0).floor();
        for (j, l) in lines.iter().take(z.rows * 2).enumerate() {
            let c = Rect::from_min_size(pos2(x + (j % 2) as f32 * (cw + gx), top + (j / 2) as f32 * (rh + gy)), vec2(cw, rh));
            let cy = c.center().y;
            p.rect_filled(c, 4.0, ua::TILE);
            p.rect_filled(Rect::from_min_size(pos2(c.left() + z.or(10.0, 8.0), cy - (rh - 16.0) / 2.0), vec2(7.0, rh - 16.0)), 2.0, l.color);
            let (word, ink) = l.change.look();
            let word = p.text(pos2(c.right() - z.or(12.0, 9.0), cy), Align2::RIGHT_CENTER, word, caps(foot_f), ink);
            let x = c.left() + z.or(27.0, 23.0);
            // Le nom du rack garde sa colonne ; elle se serre quand la cellule est étroite.
            let col = z.or(126.0, 100.0).min((word.left() - x) * 0.56);
            let size = z.or(17.0, 15.0);
            p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &l.rack, &caps(size), col - 8.0), caps(size), LIT);
            p.text(pos2(x + col, cy), Align2::LEFT_CENTER, fit(&p, &l.plugin, &regular(size), word.left() - 10.0 - x - col), regular(size), ua::PALE_HI);
        }
        if lines.is_empty() {
            let t = if next.is_some() { "Aucun plugin ne change." } else { "Plus rien : c'est la dernière scène." };
            p.text(pos2(x, top + rh / 2.0), Align2::LEFT_CENTER, t, regular(z.or(18.0, 16.0)), ua::INK_D);
            foot_y = top + rh + gy + 10.0;
        }
        let hidden = lines.len().saturating_sub(z.rows * 2);
        if hidden > 0 {
            let t = p.text(pos2(x, foot_y), Align2::LEFT_CENTER, format!("et {hidden} autre{}…", if hidden > 1 { "s" } else { "" }), regular(foot_f), ua::INK_D);
            p.line_segment([t.left_bottom(), t.right_bottom()], Stroke::new(1.0, DIM));
            let resp = ui.interact(t.expand2(vec2(8.0, 6.0)), egui::Id::unique("sc_more"), Sense::click()).hint("Clic : tout ce que GO va changer");
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Tout ce que GO va changer"));
            egui::Popup::menu(&resp).show(|ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for l in lines.iter() {
                        let (word, ink) = l.change.look();
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&l.rack).font(FontId::new(15.0, strong())).color(LIT));
                            ui.label(egui::RichText::new(&l.plugin).font(regular(15.0)).color(ua::PALE_HI));
                            ui.label(egui::RichText::new(word).font(caps(13.0)).color(ink));
                        });
                    }
                });
            });
        } else if !safe.is_empty() {
            let end = if safe.len() > 1 { "sont en safe : aucune scène n'y touche." } else { "est en safe : aucune scène n'y touche." };
            let ew = p.layout_no_wrap(end.to_string(), regular(foot_f), DIM).size().x;
            let bf = FontId::new(foot_f, strong());
            let t = p.text(pos2(x, foot_y), Align2::LEFT_CENTER, fit(&p, &safe.join(", "), &bf, w - ew - 5.0), bf, LIT);
            p.text(pos2(t.right() + 5.0, foot_y), Align2::LEFT_CENTER, end, regular(foot_f), DIM);
        }
    }

    // -----------------------------------------------------------------------
    // Racks en accès direct
    // -----------------------------------------------------------------------
    fn sc_right(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let pad = z.or(12.0, 10.0);
        let gap = z.or(8.0, 6.0);
        let inner = r.shrink(pad);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), z.or(24.0, 20.0)));
        heading(&p, head, z.or(15.0, 14.0), "RACKS · ACCÈS DIRECT", "");
        let cut = Rect::from_min_max(pos2(inner.left(), inner.bottom() - z.or(80.0, 52.0)), inner.max);
        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + gap), pos2(inner.right(), cut.top() - gap - 4.0));
        let n = self.rack.chains.len();
        let like = stage::Fit::plain(z.small);
        let (form, h, g) = stage::cards(list.height() - 2.0, n, &like);
        let form = if form == Card::Line { Card::Tight } else { form };
        // Les cartes remplissent la colonne, sans devenir énormes.
        let share = ((list.height() - 2.0 - (n.max(1) - 1) as f32 * g) / n.max(1) as f32).floor();
        let h = share.clamp(h, h * 1.2);
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(list), |ui| {
                egui::ScrollArea::vertical().id_salt("sc_racks").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = g;
                    for k in 0..n {
                        self.st_card(ui, k, form, h, &like, actions);
                    }
                })
            })
            .inner;
        let track = Rect::from_min_max(pos2(inner.right() + pad / 2.0 - 2.0, list.top()), pos2(inner.right() + pad / 2.0 + 1.0, list.bottom()));
        ua::scroll_mark(&p, track, out.state.clamped_offset().y, list.height(), out.content_size.y);
        self.cut_button(ui, cut, z.or(24.0, 19.0), actions);
    }
}

/// Ce que dit le bouton qui enregistre la scène en cours, selon sa largeur.
fn update_words(p: &egui::Painter, w: f32, size: f32) -> &'static str {
    first_fit(p, &["REMPLACER PAR LES RÉGLAGES ACTUELS…", "REMPLACER PAR LES RÉGLAGES…", "REMPLACER…"], &ua::caps(size), w - 14.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_button_holds_its_words() {
        for (w, size) in [(120.0, 13.0), (222.0, 13.0), (248.0, 13.0), (300.0, 13.0), (420.0, 14.0)] {
            let mut said = "";
            let t = crate::app::baie::textes(|p| {
                said = update_words(p, w, size);
                p.text(pos2(0.0, 0.0), Align2::LEFT_CENTER, said, ua::caps(size), LIT);
            });
            assert!(t[0].1.width() + 12.0 <= w, "« {said} » prend {} dans un bouton de {w}", t[0].1.width());
        }
        let mut said = "";
        crate::app::baie::textes(|p| said = update_words(p, 300.0, 13.0));
        assert_eq!(said, "REMPLACER PAR LES RÉGLAGES ACTUELS…", "les mots entiers dès qu'ils tiennent");
    }

    #[test]
    fn a_scene_lands_where_the_line_shows() {
        // Trait entre deux scènes : 0 avant la première, n après la dernière.
        assert_eq!(drop_place(4, 2), Some(2), "planche : Solo guitare posée après Couplet 1");
        assert_eq!(drop_place(0, 3), Some(2));
        assert_eq!(drop_place(0, 6), Some(5));
        assert_eq!((drop_place(2, 2), drop_place(2, 3)), (None, None), "de part et d'autre d'elle-même : rien");
    }

    #[test]
    fn the_scenes_page_fills_every_window() {
        for (w, window) in [(1200.0, 640.0), (1280.0, 720.0), (1366.0, 768.0), (1440.0, 900.0), (1512.0, 982.0), (1600.0, 1000.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0)] {
            for fault in [0.0, 60.0] {
                for show in [[true, true], [false, true], [true, false], [false, false]] {
                    let h = window - 70.0 - fault;
                    let z = Fit::of(w, h, window, show);
                    let gaps = if show[0] { 2.0 } else { 1.0 };
                    let used = 2.0 * z.pad + gaps * z.gap + z.now + z.changes + z.go;
                    assert!((used - h).abs() < 0.5, "{w}x{window} {show:?} : {z:?}");
                    assert!(z.now >= z.or(280.0, 200.0), "{w}x{window} panne {fault} {show:?} : {z:?}");
                    assert!(w - NAV_W - z.left - z.right - 2.0 * z.pad >= 580.0, "{w}x{window} : {z:?}");
                    assert_eq!(z.right > 0.0, show[1]);
                }
            }
        }
        let z = Fit::of(1600.0, 930.0, 1000.0, [true, true]);
        assert_eq!((z.left, z.right, z.now, z.changes, z.go), (320.0, 300.0, 392.0, 246.0, 240.0), "la planche validée");
        let z = Fit::of(1280.0, 650.0, 720.0, [true, true]);
        assert_eq!((z.left, z.right, z.now, z.changes, z.go), (240.0, 240.0, 260.0, 164.0, 190.0), "la planche du portable");
        assert_eq!(Fit::of(1600.0, 870.0, 1000.0, [true, true]).small, Fit::of(1600.0, 930.0, 1000.0, [true, true]).small, "une panne ne change pas la taille des textes");
    }
}
