//! Direction « Régie » : barre des pages à gauche (F1 à F5), barre du haut avec le rack
//! choisi, la scène et le GO, et page Rack rangée comme
//! une vraie baie : la liste des racks et la bibliothèque à gauche, le rack en unités
//! (12 ou 24 U) au centre, l'unité choisie à droite.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Painter, Pos2, Rect, RichText, Sense, Stroke, UiBuilder};

use super::ensemble::pct;
use super::racks::{fit, ms};
use super::{Action, App, View};
use crate::control::{self, Target, Trigger};
use crate::engine;
use crate::rack::pair_label;
use crate::session::Scope;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint, MeterState};
use crate::vst::module::ClassEntry;

/// Plugin du rack que l'on fait glisser pour le déplacer (position dans la chaîne).
struct UnitDrag(usize);

// ---------------------------------------------------------------------------
// Familles de plugins
// ---------------------------------------------------------------------------

/// Famille d'un plugin d'après ses catégories VST3 (et son nom en dernier recours) :
/// code court pour l'étiquette, puis libellé.
pub(super) fn family(sub: &str, name: &str) -> (&'static str, &'static str) {
    let s = sub.to_lowercase();
    let n = name.to_lowercase();
    let has = |k: &str| s.contains(k);
    if has("instrument") || has("synth") || has("sampler") || has("drum") {
        ("INS", "Instruments")
    } else if has("pitch") {
        ("VOX", "Voix et hauteur")
    } else if has("reverb") {
        ("REV", "Réverbes")
    } else if has("delay") {
        ("DLY", "Délais")
    } else if has("eq") {
        ("EQ", "Égaliseurs")
    } else if has("dynamics") {
        ("DYN", "Dynamique")
    } else if has("distortion") {
        ("SAT", "Saturation")
    } else if has("modulation") {
        ("MOD", "Modulation")
    } else if has("filter") {
        ("FLT", "Filtres")
    } else if has("restoration") {
        ("RES", "Restauration")
    } else if has("spatial") || has("surround") {
        ("SPA", "Espace")
    } else if has("analyzer") {
        ("ANA", "Analyse")
    } else if n.contains("verb") || n.contains("raum") {
        ("REV", "Réverbes")
    } else if n.contains("delay") || n.contains("echo") {
        ("DLY", "Délais")
    } else if n.contains("comp") || n.contains("limit") || n.contains("gate") || n.contains("de-ess") || n.contains("deess") {
        ("DYN", "Dynamique")
    } else if n.contains("eq") || n.contains("-q") {
        ("EQ", "Égaliseurs")
    } else if has("tools") || has("mastering") || has("generator") || has("network") {
        ("UTL", "Utilitaires")
    } else {
        ("FX", "Autres effets")
    }
}

const FAMILY_ORDER: [&str; 15] = ["EQ", "DYN", "REV", "DLY", "MOD", "VOX", "SAT", "FLT", "SPA", "RES", "ANA", "UTL", "INS", "FX", ""];

fn family_rank(code: &str) -> usize {
    FAMILY_ORDER.iter().position(|c| *c == code).unwrap_or(FAMILY_ORDER.len())
}

/// Commande MIDI en abrégé pour une colonne étroite : « N38 c10 », « CC20 c1 ».
pub(super) fn short_trigger(t: Trigger) -> String {
    match t {
        Trigger::Note { ch, note } => format!("N{note} c{}", ch + 1),
        Trigger::Cc { ch, cc } => format!("CC{cc} c{}", ch + 1),
    }
}

// ---------------------------------------------------------------------------
// Petits dessins
// ---------------------------------------------------------------------------

/// Titre de section en petites capitales.
pub(super) fn cap(p: &Painter, pos: Pos2, align: Align2, text: &str) -> Rect {
    p.text(pos, align, text.to_uppercase(), FontId::new(12.0, strong()), INK_FAINT)
}

pub(super) fn level_color(db: f32) -> Color32 {
    if db > -3.0 {
        LED_RED
    } else if db > -12.0 {
        LED_AMBER
    } else {
        LED_GREEN
    }
}

/// Jauge horizontale : remplissage à la couleur du niveau, trait de crête maintenue.
pub(super) fn hbar(p: &Painter, r: Rect, m: &MeterState) {
    let rad = r.height() / 2.0;
    p.rect_filled(r, rad, WELL);
    let pos = widgets::meter_pos(m.level);
    if pos > 0.005 {
        let mut f = r;
        f.set_width((r.width() * pos).max(r.height()));
        p.rect_filled(f, rad, level_color(m.level));
    }
    if m.hold > widgets::METER_FLOOR {
        let x = r.left() + r.width() * widgets::meter_pos(m.hold);
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(2.0, level_color(m.hold)));
    }
}

/// Jauge simple pour un niveau linéaire (activité d'un plugin, niveau d'un rack).
fn hbar_linear(p: &Painter, r: Rect, level: f32) {
    let db = widgets::to_db(level);
    let rad = r.height() / 2.0;
    p.rect_filled(r, rad, WELL);
    let pos = widgets::meter_pos(db);
    if pos > 0.005 {
        let mut f = r;
        f.set_width((r.width() * pos).max(r.height()));
        p.rect_filled(f, rad, level_color(db));
    }
}

/// Bouton dessiné dans un rectangle donné (lignes du rack, cartes).
pub(super) fn small_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, lit: Option<Color32>) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    match lit {
        Some(c) => {
            p.rect_filled(r, 7.0, if resp.hovered() { c.gamma_multiply(0.88) } else { c });
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(13.0, strong()), CHASSIS_DEEP);
        }
        None => {
            p.rect_filled(r, 7.0, if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
            p.text(r.center(), Align2::CENTER_CENTER, fit(p, text, &FontId::new(13.0, strong()), r.width() - 8.0), FontId::new(13.0, strong()), INK);
        }
    }
    resp
}

/// Gros interrupteur carré de l'en-tête du rack (ON, M, S).
/// Bouton de la charte : un aplat, sans contour ; gris s'il n'a pas de couleur.
pub(super) fn action_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, fill: Option<Color32>, ink: Color32, size: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let bg = match fill {
        Some(c) if resp.hovered() => c.gamma_multiply(0.88),
        Some(c) => c,
        None if resp.hovered() => HIGHLIGHT,
        None => PANEL_TOP,
    };
    p.rect_filled(r, 10.0, bg);
    let f = FontId::new(size, strong());
    p.text(r.center(), Align2::CENTER_CENTER, fit(p, text, &f, r.width() - 12.0), f, ink);
    resp
}

pub(super) fn db_value(ui: &mut egui::Ui, r: Rect, id: egui::Id, label: &str, v: &mut f32, min: f32, max: f32) -> bool {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        let d = resp.drag_delta();
        nv += (d.x - d.y) * 0.1;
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
    nv = ((nv.clamp(min, max)) * 10.0).round() / 10.0;
    let changed = nv != *v;
    *v = nv;
    let p = ui.painter();
    p.rect_filled(r, 8.0, if resp.hovered() || resp.dragged() { HIGHLIGHT } else { PANEL_TOP });
    let num = if v.abs() < 0.05 { "0,0".to_string() } else { format!("{:+.1}", *v).replace('.', ",").replace('-', "−") };
    let unit = p.text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, "dB", FontId::new(12.0, strong()), INK_FAINT);
    p.text(pos2(unit.left() - 4.0, r.center().y), Align2::RIGHT_CENTER, num, FontId::new(15.0, strong()), if *v == 0.0 { INK_DIM } else { INK });
    p.text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);
    if resp.dragged() || resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    resp.hint(format!("{label} : glisse ou tourne la molette pour régler, double-clic pour revenir à 0 dB"));
    changed
}

impl App {
    // -----------------------------------------------------------------------
    // Barre du haut
    // -----------------------------------------------------------------------
    pub(super) fn regie_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // F1 à F5 : les pages.
        let keys = ui.ctx().input_mut(|i| {
            [egui::Key::F1, egui::Key::F2, egui::Key::F3, egui::Key::F4, egui::Key::F5].map(|k| i.consume_key(egui::Modifiers::NONE, k))
        });
        if keys[0] {
            self.view = View::Overview;
        }
        if keys[1] {
            self.view = View::Rack;
        }
        if keys[2] {
            self.view = View::Show;
        }
        if keys[3] {
            self.view = View::Routing;
        }
        if keys[4] {
            self.view = View::Midi;
        }

        egui::Panel::top("regie_bar")
            .exact_size(58.0)
            .frame(Frame::NONE.fill(TOPBAR).inner_margin(Margin::symmetric(16, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect().expand2(vec2(16.0, 0.0));
                ui.painter().line_segment([full.left_bottom(), full.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                let w = ui.available_width();
                let narrow = w < 1420.0;
                let tiny = w < 1110.0;
                let bar_h = ui.max_rect().height();
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    self.rack_chip(ui, tiny);
                    let _ = bar_h;

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        // Couper tout.
                        let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
                        let label = if muted { "Sortie coupée" } else if tiny { "Couper" } else { "Couper tout" };
                        let font = FontId::new(14.0, strong());
                        let bw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), INK).size().x + 28.0;
                        let (br, bresp) = ui.allocate_exact_size(vec2(bw, 42.0), Sense::click());
                        let p = ui.painter();
                        if muted {
                            p.rect_filled(br, 8.0, LED_RED);
                            p.text(br.center(), Align2::CENTER_CENTER, label, font, Color32::WHITE);
                        } else {
                            p.rect_filled(br, 8.0, if bresp.hovered() { LED_RED.gamma_multiply(0.15) } else { Color32::TRANSPARENT });
                            p.rect_stroke(br, 8.0, Stroke::new(1.5, LED_RED), egui::StrokeKind::Inside);
                            p.text(br.center(), Align2::CENTER_CENTER, label, font, RED_INK);
                        }
                        if bresp.hint(if muted { "Sortie coupée : clic pour rétablir le son" } else { "Coupe immédiatement tout le son de sortie" }).clicked() {
                            self.rack.engine.controls.mute.store(!muted, Ordering::Relaxed);
                        }

                        // Scène en cours et GO.
                        let n = self.rack.session.snapshots.len();
                        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
                        let next = control::next_scene(active, n);
                        let go_font = FontId::new(15.0, strong());
                        let (gr, gresp) = ui.allocate_exact_size(vec2(58.0, 42.0), if next.is_some() { Sense::click() } else { Sense::hover() });
                        let p = ui.painter();
                        if next.is_some() {
                            p.rect_filled(gr, 8.0, if gresp.hovered() { LED_GREEN.gamma_multiply(0.88) } else { LED_GREEN });
                            p.text(gr.center(), Align2::CENTER_CENTER, "GO", go_font, ON_GREEN);
                        } else {
                            p.rect_stroke(gr, 8.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
                            p.text(gr.center(), Align2::CENTER_CENTER, "GO", go_font, INK_FAINT);
                        }
                        let go_hint = match next {
                            Some(k) => format!("Rappelle la scène {} « {} » (Espace ou Page suivante)", k + 1, self.rack.session.snapshots[k].name),
                            None if n == 0 => "Pas encore de scène : capture-en une en bas de l'écran".to_string(),
                            None => "Dernière scène atteinte".to_string(),
                        };
                        if gresp.hint(go_hint).clicked() {
                            actions.push(Action::Run(Target::Next));
                        }
                        if !tiny {
                            let (box_r, sresp) = ui.allocate_exact_size(vec2(if narrow { 150.0 } else { 196.0 }, 42.0), Sense::click());
                            let p = ui.painter();
                            // Jaune = les scènes, partout dans l'appli.
                            p.rect_filled(box_r, 8.0, if sresp.hovered() { Color32::from_rgb(0x2C, 0x28, 0x0D) } else { Color32::from_rgb(0x22, 0x1F, 0x0A) });
                            p.rect_stroke(box_r, 8.0, Stroke::new(1.0, Color32::from_rgb(0x5A, 0x52, 0x10)), egui::StrokeKind::Inside);
                            let sr = box_r.shrink2(vec2(12.0, 0.0));
                            let top = match active {
                                Some(a) => format!("SCÈNE {} / {n}", a + 1),
                                None if n == 0 => "SCÈNES".to_string(),
                                None => format!("{n} SCÈNE{}", if n > 1 { "S" } else { "" }),
                            };
                            p.text(pos2(sr.left(), sr.center().y - 9.0), Align2::LEFT_CENTER, top, FontId::new(12.0, strong()), Color32::from_rgb(0xFF, 0xE5, 0x00));
                            let cur = active.map(|a| self.rack.session.snapshots[a].name.clone()).unwrap_or_else(|| if n == 0 { "aucune".into() } else { "aucune rappelée".into() });
                            let nf = FontId::new(14.0, strong());
                            let shown = fit(p, &cur, &nf, sr.width());
                            let used = p.text(pos2(sr.left(), sr.center().y + 9.0), Align2::LEFT_CENTER, shown, nf, INK).width();
                            if let Some(k) = next {
                                let rest = sr.width() - used - 6.0;
                                if rest > 30.0 {
                                    let small = FontId::new(13.0, egui::FontFamily::Proportional);
                                    let t = fit(p, &format!("› {}", self.rack.session.snapshots[k].name), &small, rest);
                                    p.text(pos2(sr.left() + used + 6.0, sr.center().y + 9.0), Align2::LEFT_CENTER, t, small, INK_DIM);
                                }
                            }
                            if sresp.hint("Scène en cours et suivante · clic : page Scènes (F3)").clicked() {
                                self.view = View::Show;
                            }
                        }
                        let (sep, _) = ui.allocate_exact_size(vec2(1.0, 42.0), Sense::hover());
                        ui.painter().line_segment([sep.center_top(), sep.center_bottom()], Stroke::new(1.0, PANEL_EDGE));

                        // État de l'audio.
                        self.audio_box(ui, actions, narrow);
                    });
                });
            });
    }

    /// Le rack choisi, visible sur toutes les pages : clic pour en choisir un autre.
    fn rack_chip(&mut self, ui: &mut egui::Ui, tiny: bool) {
        let n = self.rack.chains.len();
        if n == 0 {
            return;
        }
        let k = self.rack.cur();
        let cfg = &self.rack.session.racks[k];
        let (name, color) = (cfg.name.clone(), rack_color(cfg.color));
        let nf = FontId::new(17.0, strong());
        let cap_w = if tiny { 0.0 } else { 92.0 };
        let nw = ui.painter().layout_no_wrap(name.clone(), nf.clone(), INK).size().x.min(260.0);
        let (r, resp) = ui.allocate_exact_size(vec2(cap_w + nw + 58.0, 42.0), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 10.0, if resp.hovered() { PANEL_TOP } else { PANEL_BOTTOM });
        p.rect_stroke(r, 10.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        let mut x = r.left() + 14.0;
        if !tiny {
            p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "RACK CHOISI", FontId::new(12.0, strong()), INK_FAINT);
            x += cap_w;
        }
        p.circle_filled(pos2(x + 4.0, r.center().y), 5.0, color);
        p.text(pos2(x + 16.0, r.center().y), Align2::LEFT_CENTER, fit(p, &name, &nf, nw), nf, INK);
        super::ensemble::caret(p, pos2(r.right() - 16.0, r.center().y), INK_DIM);
        let resp = resp.hint("Le rack choisi : c'est lui que montrent les pages Rack et Patch · clic : en choisir un autre (Ctrl+Tab)");
        let names: Vec<(String, Color32)> = self.rack.session.racks.iter().map(|c| (c.name.clone(), rack_color(c.color))).collect();
        egui::Popup::menu(&resp).show(|ui| {
            for (j, (nm, col)) in names.into_iter().enumerate() {
                if ui.selectable_label(j == k, egui::RichText::new(format!("●  {nm}")).color(if j == k { INK } else { col })).clicked() {
                    self.rack.set_current(j);
                }
            }
        });
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab)) {
            self.rack.set_current((k + 1) % n);
        }
    }

    /// Barre des pages, à gauche sur toute la hauteur : la marque, les pages, puis Réglages et Jouer.
    pub(super) fn nav_rail(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("nav_rail")
            .exact_size(84.0)
            .resizable(false)
            .frame(Frame::NONE.fill(TOPBAR))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect();
                ui.painter().line_segment([full.right_top(), full.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                let cx = full.center().x;
                // Marque : trois disques de la trichromie, décalés.
                let c = pos2(cx, full.top() + 34.0);
                for (d, col) in [(vec2(-4.0, -2.5), Color32::from_rgb(0x00, 0xAE, 0xEF)), (vec2(4.0, -2.5), Color32::from_rgb(0xEC, 0x00, 0x8C)), (vec2(0.0, 4.0), Color32::from_rgb(0xFF, 0xE5, 0x00))] {
                    ui.painter().circle_filled(c + d, 9.0, col.gamma_multiply(0.85));
                }
                ui.painter().text(pos2(cx, full.top() + 62.0), Align2::CENTER_CENTER, "Rack Live", FontId::new(12.0, strong()), INK_DIM);
                let pages: [(View, &str, &str, &str); 5] = [
                    (View::Overview, "Console", "F1", "Tous les racks en tranches : entrée, chaîne, départs, volume"),
                    (View::Rack, "Rack", "F2", "Le rack choisi en détail, et la bibliothèque de plugins"),
                    (View::Show, "Scènes", "F3", "Conducteur des scènes, GO, ce qui change"),
                    (View::Routing, "Patch", "F4", "Qui entre où, qui sort où, sortie Windows, alignement"),
                    (View::Midi, "MIDI", "F5", "Assignations : pédalier, GO, scènes, racks, plugins"),
                ];
                let mut y = full.top() + 92.0;
                for (v, label, key, hint) in pages {
                    let r = Rect::from_center_size(pos2(cx, y + 30.0), vec2(72.0, 58.0));
                    let resp = ui.interact(r, egui::Id::unique(("rail", label)), Sense::click());
                    let active = self.view == v;
                    let p = ui.painter();
                    if active {
                        p.rect_filled(r, 10.0, SELECT_BG);
                        p.rect_filled(Rect::from_min_size(pos2(full.left(), r.top() + 10.0), vec2(3.0, r.height() - 20.0)), 1.5, ACCENT);
                    } else if resp.hovered() {
                        p.rect_filled(r, 10.0, PANEL_BOTTOM);
                    }
                    p.text(pos2(cx, r.center().y - 8.0), Align2::CENTER_CENTER, label, FontId::new(14.0, strong()), if active || resp.hovered() { INK } else { INK_DIM });
                    p.text(pos2(cx, r.center().y + 12.0), Align2::CENTER_CENTER, key, FontId::monospace(12.0), if active { ACCENT_INK } else { INK_FAINT });
                    if resp.hint(format!("{hint} ({key})")).clicked() {
                        self.view = v;
                    }
                    y += 66.0;
                }
                let bottom: [(&str, &str); 2] = [("Réglages", "Carte son, pilote, tampon, plugins"), ("Jouer", "Plein écran pour le concert, verrouillable (F11)")];
                let mut y = full.bottom() - 2.0 * 66.0 - 8.0;
                for (label, hint) in bottom {
                    let r = Rect::from_center_size(pos2(cx, y + 30.0), vec2(72.0, 58.0));
                    let resp = ui.interact(r, egui::Id::unique(("rail", label)), Sense::click());
                    let p = ui.painter();
                    let play = label == "Jouer";
                    if resp.hovered() {
                        p.rect_filled(r, 10.0, PANEL_BOTTOM);
                    }
                    p.text(pos2(cx, r.center().y - 8.0), Align2::CENTER_CENTER, label, FontId::new(14.0, strong()), if play { LED_GREEN } else if resp.hovered() { INK } else { INK_DIM });
                    p.text(pos2(cx, r.center().y + 12.0), Align2::CENTER_CENTER, if play { "F11" } else { "" }, FontId::monospace(12.0), INK_FAINT);
                    if resp.hint(hint).clicked() {
                        if play {
                            let ctx = ui.ctx().clone();
                            self.set_stage(&ctx, true);
                        } else {
                            self.draft = self.rack.session.audio.clone();
                            self.show_settings = true;
                        }
                    }
                    y += 66.0;
                }
            });
    }

    /// Pilote, fréquence, tampon, charge : clic pour les réglages, menu pour le reste.
    fn audio_box(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, narrow: bool) {
        // Menu « ⋯ » : réglages, diagnostic, démarrer ou arrêter.
        let (mr, mresp) = ui.allocate_exact_size(vec2(30.0, 42.0), Sense::click());
        let p = ui.painter();
        if mresp.hovered() {
            p.rect_filled(mr, 6.0, HIGHLIGHT);
        }
        for dy in [-6.0, 0.0, 6.0] {
            p.circle_filled(mr.center() + vec2(0.0, dy), 2.0, INK_DIM);
        }
        let running = self.rack.engine.running.clone();
        let mresp = mresp.hint("Réglages audio, diagnostic, démarrer ou arrêter l'audio");
        egui::Popup::menu(&mresp).show(|ui| {
            if ui.button("Réglages audio…").clicked() {
                self.draft = self.rack.session.audio.clone();
                self.show_settings = true;
            }
            if ui.button("Diagnostic…").clicked() {
                self.show_diag = true;
            }
            ui.separator();
            if running.is_some() {
                if ui.button("Arrêter l'audio").clicked() {
                    actions.push(Action::StopAudio);
                }
            } else if ui.button("Démarrer l'audio").clicked() {
                self.rack.session.audio.autostart = true;
                actions.push(Action::StartAudio);
            }
        });

        let bw = if narrow { 206.0 } else { 290.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(bw, 42.0), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 8.0, if resp.hovered() { PANEL_BOTTOM } else { Color32::TRANSPARENT });
        p.rect_stroke(r, 8.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        let led_c = pos2(r.left() + 16.0, r.center().y);
        p.circle_filled(led_c, 5.0, if running.is_some() { LED_GREEN } else { LED_RED });
        let x = r.left() + 30.0;
        let cpu_w = if narrow { 0.0 } else { 92.0 };
        let text_w = r.width() - 40.0 - cpu_w;
        match &running {
            Some(n) => {
                let buf = match n.buffer {
                    cpal::BufferSize::Fixed(b) => Some(b),
                    cpal::BufferSize::Default => None,
                };
                let lat = buf.map(|b| format!("{:.1} ms", b as f32 * 1000.0 / n.sample_rate as f32).replace('.', ","));
                let line1 = format!("{} · {}", self.rack.session.audio.host, n.out_device);
                let khz = format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ",");
                let line2 = match (buf, &lat, narrow) {
                    (Some(b), Some(l), false) => format!("{khz} · {b} éch. · {l}"),
                    (_, Some(l), true) => format!("{khz} · {l}"),
                    _ => format!("{khz} · tampon auto"),
                };
                let f1 = FontId::new(13.0, strong());
                p.text(pos2(x, r.center().y - 8.0), Align2::LEFT_CENTER, fit(p, &line1, &f1, text_w), f1, INK);
                p.text(pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER, line2, FontId::monospace(12.0), INK_DIM);
                let m = &self.rack.engine.meters;
                let drops = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
                let cpu = engine::cpu_load(m).clamp(0.0, 1.0);
                if !narrow {
                    let cx = r.right() - cpu_w - 6.0;
                    let t = if drops > 0 { format!("CPU {} % · {drops} coup.", (cpu * 100.0).round() as i32) } else { format!("CPU {} %", (cpu * 100.0).round() as i32) };
                    p.text(pos2(cx, r.center().y - 7.0), Align2::LEFT_CENTER, t, FontId::monospace(12.0), if drops > 0 { LED_AMBER } else { INK_DIM });
                    let br = Rect::from_min_size(pos2(cx, r.center().y + 6.0), vec2(cpu_w - 6.0, 5.0));
                    p.rect_filled(br, 2.5, WELL);
                    let mut fr = br;
                    fr.set_width(br.width() * cpu.max(0.02));
                    p.rect_filled(fr, 2.5, if cpu > 0.8 { LED_RED } else if cpu > 0.5 { LED_AMBER } else { LED_GREEN });
                }
                let hint = format!(
                    "Audio en marche{} · clic : réglages audio{}",
                    lat.map(|l| format!(", {l} de tampon")).unwrap_or_default(),
                    if drops > 0 { format!(" · {drops} coupure(s) : monte la taille du tampon si elles augmentent") } else { String::new() }
                );
                if resp.hint(hint).clicked() {
                    self.draft = self.rack.session.audio.clone();
                    self.show_settings = true;
                }
            }
            None => {
                p.text(pos2(x, r.center().y - 8.0), Align2::LEFT_CENTER, "Audio arrêté", FontId::new(13.0, strong()), INK);
                p.text(pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER, "clic : démarrer", FontId::new(12.0, egui::FontFamily::Proportional), INK_DIM);
                if resp.hint("Démarrer l'audio avec les réglages enregistrés").clicked() {
                    self.rack.session.audio.autostart = true;
                    actions.push(Action::StartAudio);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Page Racks
    // -----------------------------------------------------------------------
    pub(super) fn racks_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let w = ui.available_width();
        let side_w = if w < 1400.0 { 250.0 } else { 290.0 };
        let insp_w = if w < 1180.0 { 0.0 } else if w < 1400.0 { 280.0 } else { 340.0 };
        egui::Panel::left("racks_side")
            .exact_size(side_w)
            .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin::same(14)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let full = ui.max_rect().expand(14.0);
                ui.painter().line_segment([full.right_top(), full.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                self.rack_list(ui, actions);
                ui.add_space(14.0);
                self.library(ui, actions);
            });
        if insp_w > 0.0 {
            egui::Panel::right("unit_inspector")
                .exact_size(insp_w)
                .frame(Frame::NONE.fill(CHASSIS).inner_margin(Margin::same(16)))
                .show_separator_line(false)
                .show(ui, |ui| {
                    let full = ui.max_rect().expand(16.0);
                    ui.painter().line_segment([full.left_top(), full.left_bottom()], Stroke::new(1.0, PANEL_EDGE));
                    self.inspector(ui, actions);
                });
        }
        egui::CentralPanel::default().frame(Frame::NONE.fill(CHASSIS_DEEP)).show(ui, |ui| self.rack_face(ui, actions));
    }

    // ----- Liste des racks ---------------------------------------------------
    fn rack_list(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let n = self.rack.chains.len();
        let used: usize = self.rack.chains.iter().map(|c| c.plugins.len()).sum();
        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let p = ui.painter();
        cap(p, hr.left_center(), Align2::LEFT_CENTER, "Racks");
        p.text(hr.right_center(), Align2::RIGHT_CENTER, format!("{n} rack{} · {used} plugin{}", if n > 1 { "s" } else { "" }, if used > 1 { "s" } else { "" }), FontId::monospace(12.0), INK_DIM);
        ui.add_space(6.0);
        let max_h = (ui.available_height() * 0.45).max(140.0);
        egui::ScrollArea::vertical().id_salt("rack_cards").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for k in 0..n {
                self.rack_card(ui, k, actions);
            }
        });
        ui.add_space(6.0);
        let (br, bresp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let p = ui.painter();
        if bresp.hovered() {
            p.rect_filled(br, 8.0, PANEL_BOTTOM);
        }
        p.add(egui::Shape::dashed_line(&[br.left_top(), br.right_top(), br.right_bottom(), br.left_bottom(), br.left_top()], Stroke::new(1.0, TICK), 5.0, 4.0));
        p.text(br.center(), Align2::CENTER_CENTER, "+ Nouveau rack", FontId::new(14.0, strong()), INK);
        if bresp.hint("Ajouter un rack vide, branché sur la première entrée libre").clicked() {
            actions.push(Action::AddRack);
        }
    }

    fn rack_card(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let color = rack_color(cfg.color);
        let id = self.rack.chains[k].id;
        let selected = k == self.rack.cur();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
        if selected && self.scroll_to_tab {
            resp.scroll_to_me(None);
            self.scroll_to_tab = false;
        }
        let p = ui.painter().clone();
        // Charte : un fond, pas de cadre ; la sélection en bleu ; la couleur du rack en liseré.
        p.rect_filled(r, 10.0, if selected { SELECT_PANEL } else if resp.hovered() { PANEL_TOP } else { PANEL_BOTTOM });
        if selected {
            p.rect_stroke(r, 10.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
        }
        p.rect_filled(Rect::from_min_max(pos2(r.left(), r.top() + 10.0), pos2(r.left() + 4.0, r.bottom() - 10.0)), egui::CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, if cfg.on { color } else { color.gamma_multiply(0.45) });

        // À droite : M (comme sur la Console), et une étiquette seulement si l'état sort de l'ordinaire.
        let mr = Rect::from_min_size(pos2(r.right() - 10.0 - 36.0, r.center().y - 16.0), vec2(36.0, 32.0));
        let tag = if !cfg.on { Some(("Éteint", EDGE_STRONG, INK)) } else if cfg.solo { Some(("Solo", LED_AMBER, CHASSIS_DEEP)) } else { None };
        let tag_font = FontId::new(12.0, strong());
        let mut right = mr.left() - 8.0;
        let mut tag_r = None;
        if let Some((t, _, _)) = tag {
            let tw = p.layout_no_wrap(t.to_string(), tag_font.clone(), INK).size().x + 14.0;
            tag_r = Some(Rect::from_min_size(pos2(right - tw, r.center().y - 11.0), vec2(tw, 22.0)));
            right -= tw + 8.0;
        }
        let left = r.left() + 18.0;

        if let Some((rk, text)) = &mut self.renaming_rack {
            if *rk == k {
                let er = Rect::from_min_max(pos2(left, r.top() + 8.0), pos2(right, r.top() + 32.0));
                let mut done = false;
                ui.scope_builder(UiBuilder::new().max_rect(er), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(er.width()).font(FontId::new(15.0, strong())));
                    if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                        done = true;
                    } else {
                        te.request_focus();
                    }
                });
                if done {
                    let t = text.clone();
                    self.rack.rename_rack(k, &t);
                    self.renaming_rack = None;
                }
            }
        }
        let renaming = matches!(&self.renaming_rack, Some((rk, _)) if *rk == k);
        let name_font = FontId::new(16.0, strong());
        if !renaming {
            p.text(pos2(left, r.top() + 22.0), Align2::LEFT_CENTER, fit(&p, &cfg.name, &name_font, right - left), name_font, if cfg.on { INK } else { INK_DIM });
        }
        if let (Some((t, bg, ink)), Some(tr)) = (tag, tag_r) {
            p.rect_filled(tr, 6.0, bg);
            p.text(tr.center(), Align2::CENTER_CENTER, t, tag_font, ink);
        }
        let outs = if cfg.outs.is_empty() {
            "aucune sortie".to_string()
        } else {
            cfg.outs.iter().map(|o| if o.micro_place().is_some() { "Windows".to_string() } else { format!("Carte {}", self.rack.out_label(o)) }).collect::<Vec<_>>().join(", ")
        };
        let route = format!("Entrée {} › {outs}", pair_label(cfg.in_l, cfg.in_r));
        let small = FontId::new(13.0, egui::FontFamily::Proportional);
        p.text(pos2(left, r.top() + 44.0), Align2::LEFT_CENTER, fit(&p, &route, &small, right - left), small, if cfg.outs.is_empty() { LED_AMBER } else { INK_FAINT });

        let mresp = super::ensemble::state_button(ui, mr, egui::Id::unique(("card_mute", id)), "M", cfg.mute, LED_RED, Color32::WHITE);
        if mresp.hint(if cfg.mute { "Rack coupé : clic pour rétablir" } else { "Couper ce rack" }).clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        let resp = resp.hint(format!("{} · clic : afficher · double-clic : renommer · clic droit : couleur, copie, MIDI, retrait", cfg.name));
        if resp.clicked() {
            actions.push(Action::SelectRack(k));
            self.view = View::Rack;
        }
        if resp.double_clicked() {
            self.renaming_rack = Some((k, cfg.name.clone()));
        }
        resp.context_menu(|ui| self.rack_menu(ui, k, actions));
    }

    // ----- Bibliothèque ------------------------------------------------------
    fn library(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let narrow = ui.available_width() < 280.0;
        if narrow {
            let (cr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            cap(ui.painter(), cr.left_center(), Align2::LEFT_CENTER, "Bibliothèque");
            ui.add_space(4.0);
        }
        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        if !narrow {
            cap(ui.painter(), hr.left_center(), Align2::LEFT_CENTER, "Bibliothèque");
        }
        // Choix du classement : par type ou par marque (un seul contrôle, le choix en clair).
        let seg_w = if narrow { hr.width() / 2.0 } else { 84.0 };
        let track = Rect::from_min_max(pos2(hr.right() - seg_w * 2.0, hr.top()), hr.max);
        ui.painter().rect_filled(track, 8.0, PANEL_TOP);
        for (j, (label, by_vendor)) in [("Par type", false), ("Par marque", true)].into_iter().enumerate() {
            let sr = Rect::from_min_size(pos2(track.left() + seg_w * j as f32, track.top()), vec2(seg_w, 30.0)).shrink(3.0);
            let resp = ui.interact(sr, egui::Id::unique(("lib_seg", j)), Sense::click());
            let on = self.lib_by_vendor == by_vendor;
            let p = ui.painter();
            if on {
                p.rect_filled(sr, 6.0, EDGE_STRONG);
            } else if resp.hovered() {
                p.rect_filled(sr, 6.0, HIGHLIGHT);
            }
            p.text(sr.center(), Align2::CENTER_CENTER, label, FontId::new(13.0, strong()), if on { INK } else { INK_FAINT });
            if resp.clicked() {
                self.lib_by_vendor = by_vendor;
            }
        }
        ui.add_space(8.0);
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Chercher : reverb, Pro-Q, Waves…").font(FontId::new(14.0, egui::FontFamily::Proportional)).desired_width(f32::INFINITY).margin(Margin::symmetric(12, 9)));
        if let Some((d, t, name)) = &self.scan_progress {
            ui.add_space(4.0);
            widgets::progress(ui, if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }, &format!("Analyse des plugins : {d} sur {t} ({name})"));
            if ui.small_button("Arrêter l'analyse").clicked() {
                if let Some(c) = &self.scan_ctl {
                    c.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        ui.add_space(6.0);
        let f = self.filter.to_lowercase();
        let mut list: Vec<(String, String, ClassEntry)> = self
            .classes
            .iter()
            .filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f) || c.vendor.to_lowercase().contains(&f) || c.sub_categories.to_lowercase().contains(&f))
            .map(|c| {
                let (code, label) = family(&c.sub_categories, &c.name);
                if self.lib_by_vendor {
                    let v = if c.vendor.is_empty() { "Éditeur inconnu".to_string() } else { c.vendor.clone() };
                    (v.clone(), v, c.clone())
                } else {
                    (code.to_string(), label.to_string(), c.clone())
                }
            })
            .collect();
        if self.lib_by_vendor {
            list.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then(a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase())));
        } else {
            list.sort_by(|a, b| family_rank(&a.0).cmp(&family_rank(&b.0)).then(a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase())));
        }
        let target = self.rack.session.racks[self.rack.cur()].name.clone();
        egui::ScrollArea::vertical().id_salt("library").auto_shrink([false, false]).max_height(ui.available_height() - 48.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.classes.is_empty() && self.scan_rx.is_none() {
                ui.label(RichText::new("Aucun plugin VST3 trouvé. Dossiers parcourus :").color(INK));
                for dir in crate::vst::scan::search_paths(&self.rack.session.extra_vst3_paths) {
                    let exists = dir.is_dir();
                    ui.label(RichText::new(format!("{} {}", if exists { "•" } else { "×" }, dir.display())).size(13.0).color(if exists { INK_DIM } else { INK_FAINT }));
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Si tes plugins sont ailleurs, ajoute leur dossier dans Réglages audio. Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.").size(13.0).color(INK_DIM));
            } else if list.is_empty() && !f.is_empty() {
                ui.label(RichText::new("Aucun résultat.").color(INK_DIM));
            }
            let mut group: Option<String> = None;
            let mut open = false;
            for (key, label, c) in &list {
                if group.as_deref() != Some(key.as_str()) {
                    group = Some(key.clone());
                    let store = format!("{}:{key}", if self.lib_by_vendor { "v" } else { "t" });
                    open = !f.is_empty() || self.open_vendors.contains(&store);
                    let count = list.iter().filter(|x| &x.0 == key).count();
                    ui.add_space(2.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 8.0, if open { PANEL_TOP } else if resp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
                    // Flèche : ouverte vers le bas, fermée vers la droite.
                    let c = pos2(r.left() + 14.0, r.center().y);
                    let tri = if open { vec![c + vec2(-4.5, -2.5), c + vec2(4.5, -2.5), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.5, -4.5), c + vec2(3.0, 0.0), c + vec2(-2.5, 4.5)] };
                    p.add(egui::Shape::convex_polygon(tri, INK_FAINT, Stroke::NONE));
                    let x = r.left() + 28.0;
                    let _ = key;
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, FontId::new(14.0, strong()), if open || resp.hovered() { INK } else { INK_DIM });
                    p.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);
                    if resp.clicked() && f.is_empty() && !self.open_vendors.remove(&store) {
                        self.open_vendors.insert(store);
                    }
                }
                if open {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 7.0, HIGHLIGHT);
                    }
                    let nf = FontId::new(14.0, egui::FontFamily::Proportional);
                    let indent = 28.0;
                    let nm = fit(p, &c.name, &nf, r.width() - indent - 8.0);
                    let used = p.text(pos2(r.left() + indent, r.center().y), Align2::LEFT_CENTER, nm, nf, if resp.hovered() { INK } else { INK_DIM }).width();
                    let extra = if self.lib_by_vendor { family(&c.sub_categories, &c.name).1.to_string() } else { c.vendor.clone() };
                    let room = r.width() - indent - used - 14.0;
                    if room > 40.0 && !extra.is_empty() {
                        let sf = FontId::new(13.0, egui::FontFamily::Proportional);
                        p.text(pos2(r.left() + indent + used + 8.0, r.center().y), Align2::LEFT_CENTER, fit(p, &extra, &sf, room), sf, INK_FAINT);
                    }
                    if resp.drag_started() {
                        resp.dnd_set_drag_payload(c.clone());
                    }
                    if resp.dragged() {
                        if let Some(pos) = ui.ctx().pointer_interact_pos() {
                            let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("lib_drag")));
                            let g = lp.layout_no_wrap(c.name.clone(), FontId::new(13.0, strong()), INK);
                            let br = Rect::from_min_size(pos + vec2(14.0, 6.0), g.size() + vec2(16.0, 10.0));
                            lp.rect_filled(br, 6.0, SELECT_BG);
                            lp.rect_stroke(br, 6.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
                            lp.galley(br.min + vec2(8.0, 5.0), g, INK);
                        }
                    }
                    let hint = format!("{} · double-clic : monter dans « {target} » · ou glisse-le sur le rack", if c.sub_categories.is_empty() { c.vendor.clone() } else { c.sub_categories.replace('|', " · ") });
                    let resp = resp.hint(hint);
                    if resp.double_clicked() {
                        actions.push(Action::Add(c.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Monter dans le rack").clicked() {
                            actions.push(Action::Add(c.clone()));
                            ui.close();
                        }
                    });
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(self.scan_rx.is_none(), egui::Button::new("Nouveaux")).hint("Cherche les plugins installés depuis la dernière analyse").clicked() {
                actions.push(Action::Rescan(false));
            }
            if ui.add_enabled(self.scan_rx.is_none(), egui::Button::new("Tout réanalyser")).hint("Réanalyse tous les fichiers, même ceux déjà connus").clicked() {
                actions.push(Action::Rescan(true));
            }
        });
    }

    // ----- Façade du rack ----------------------------------------------------
    fn rack_face(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect().shrink2(vec2(18.0, 14.0));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            self.diag_banner(ui);
            self.face_header(ui, actions);
            ui.add_space(6.0);
            self.io_blocks(ui, actions);
            ui.add_space(10.0);
            // La chaîne prend toute la place qui reste.
            let rows_r = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ui.available_height().max(120.0)));
            ui.allocate_rect(rows_r, Sense::hover());
            self.units(ui, rows_r, actions);
        });
    }

    /// En-tête : nom en grand, ce que contient le rack, puis Allumé, M et S (charte de lisibilité).
    fn face_header(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let color = rack_color(cfg.color);
        let sr = self.sample_rate();
        let ch = &self.rack.chains[k];
        let n_plug = ch.plugins.len();
        let latency = ch.latency;
        let cpu = engine::rack_cpu(&ch.controls);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::hover());
        let p = ui.painter().clone();

        // À droite : Allumé, M, S.
        let by = r.top() + 8.0;
        let sr_ = Rect::from_min_size(pos2(r.right() - 52.0, by), vec2(52.0, 44.0));
        let mr = sr_.translate(vec2(-60.0, 0.0));
        let on_w = 120.0;
        let onr = Rect::from_min_size(pos2(mr.left() - 8.0 - on_w, by), vec2(on_w, 44.0));
        let oresp = ui.interact(onr, egui::Id::unique(("hdr_on", cfg.id)), Sense::click());
        p.rect_filled(onr, 10.0, if cfg.on { if oresp.hovered() { LED_GREEN.gamma_multiply(0.88) } else { LED_GREEN } } else if oresp.hovered() { HIGHLIGHT } else { PANEL_TOP });
        let ink = if cfg.on { ON_GREEN } else { INK_DIM };
        super::ensemble::power_icon(&p, pos2(onr.left() + 26.0, onr.center().y + 0.5), 7.0, ink);
        p.text(pos2(onr.left() + 42.0, onr.center().y), Align2::LEFT_CENTER, if cfg.on { "Allumé" } else { "Éteint" }, FontId::new(15.0, strong()), ink);
        if oresp.hint("Allumé : la chaîne traite le son · éteint : le signal passe sans traitement").clicked() {
            actions.push(Action::RackOn(k, !cfg.on));
        }
        if super::ensemble::state_button(ui, mr, egui::Id::unique(("hdr_m", cfg.id)), "M", cfg.mute, LED_RED, Color32::WHITE).hint("Coupe la sortie de ce rack").clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        if super::ensemble::state_button(ui, sr_, egui::Id::unique(("hdr_s", cfg.id)), "S", cfg.solo, LED_AMBER, CHASSIS_DEEP).hint("Solo : seuls les racks en solo sonnent").clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }

        // À gauche : point de couleur, nom en 32 px, puis le contenu.
        let left = r.left() + 2.0;
        let text_w = onr.left() - left - 20.0;
        p.circle_filled(pos2(left + 7.0, r.top() + 24.0), 7.0, if cfg.on { color } else { color.gamma_multiply(0.45) });
        let name_r = Rect::from_min_size(pos2(left + 24.0, r.top() + 4.0), vec2(text_w - 24.0, 40.0));
        let renaming = matches!(&self.renaming_rack, Some((rk, _)) if *rk == k);
        if renaming {
            let mut done = false;
            if let Some((_, text)) = &mut self.renaming_rack {
                ui.scope_builder(UiBuilder::new().max_rect(name_r), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(name_r.width().min(420.0)).font(FontId::new(24.0, strong())));
                    if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                        done = true;
                    } else {
                        te.request_focus();
                    }
                });
            }
            if done {
                if let Some((_, t)) = self.renaming_rack.take() {
                    self.rack.rename_rack(k, &t);
                }
            }
        } else {
            let nf = FontId::new(32.0, strong());
            let shown = fit(&p, &cfg.name, &nf, name_r.width());
            let nw = p.text(name_r.left_center(), Align2::LEFT_CENTER, shown, nf, if cfg.on { INK } else { INK_DIM }).width();
            let nresp = ui.interact(Rect::from_min_size(name_r.min, vec2(nw, name_r.height())), egui::Id::unique(("hdr_name", cfg.id)), Sense::click());
            if nresp.clone().hint(format!("{} · double-clic : renommer · clic droit : couleur, copie, MIDI", cfg.name)).double_clicked() {
                self.renaming_rack = Some((k, cfg.name.clone()));
            }
            nresp.context_menu(|ui| self.rack_menu(ui, k, actions));
        }
        let mut info = format!("{n_plug} plugin{}", if n_plug > 1 { "s" } else { "" });
        info += &format!(" · latence {}", ms(latency, sr));
        if self.rack.engine.is_running() {
            info += &format!(" · CPU {} %", format!("{:.1}", cpu * 100.0).replace('.', ","));
        }
        if !cfg.on {
            info = format!("Éteint : le son passe sans traitement · {info}");
        }
        let f = FontId::new(15.0, egui::FontFamily::Proportional);
        p.text(pos2(left, r.top() + 56.0), Align2::LEFT_CENTER, fit(&p, &info, &f, text_w), f, if cfg.on { INK_DIM } else { LED_AMBER });
    }

    /// Deux blocs côte à côte : l'entrée (canal, gain, niveau, phase) et les départs (sorties, volume).
    fn io_blocks(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        // Côte à côte s'il y a la place, sinon l'un sous l'autre.
        let stacked = ui.available_width() < 860.0;
        let gap = if stacked { 8.0 } else { 12.0 };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), if stacked { 120.0 + gap } else { 60.0 }), Sense::hover());
        let p = ui.painter().clone();
        let (a, b) = if stacked {
            let a = Rect::from_min_size(r.min, vec2(r.width(), 60.0));
            (a, Rect::from_min_max(pos2(r.left(), a.bottom() + gap), r.max))
        } else {
            let wl = ((r.width() - gap) * 0.55).floor();
            let a = Rect::from_min_size(r.min, vec2(wl, r.height()));
            (a, Rect::from_min_max(pos2(a.right() + gap, r.top()), r.max))
        };
        let cap_f = FontId::new(12.0, strong());
        let mut changed = false;

        // Entrée.
        p.rect_filled(a, 12.0, PANEL_BOTTOM);
        let mut x = a.left() + 16.0;
        let cw = p.text(pos2(x, a.center().y), Align2::LEFT_CENTER, "ENTRÉE", cap_f.clone(), INK_FAINT).width();
        x += cw + 14.0;
        let in_txt = format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r));
        let mono = if cfg.in_l == cfg.in_r { "mono" } else { "stéréo" };
        let g1 = p.layout_no_wrap(in_txt, FontId::new(14.0, strong()), INK);
        let g2 = p.layout_no_wrap(format!("  {mono}"), FontId::new(14.0, egui::FontFamily::Proportional), INK_DIM);
        let sel = Rect::from_min_size(pos2(x, a.center().y - 18.0), vec2(g1.size().x + g2.size().x + 44.0, 36.0));
        let sresp = ui.interact(sel, egui::Id::unique(("io_in", id)), Sense::click());
        p.rect_filled(sel, 8.0, if sresp.hovered() { HIGHLIGHT } else { PANEL_TOP });
        let g1w = g1.size().x;
        p.galley(pos2(sel.left() + 12.0, sel.center().y - g1.size().y / 2.0), g1, INK);
        p.galley(pos2(sel.left() + 12.0 + g1w, sel.center().y - g2.size().y / 2.0), g2, INK);
        super::ensemble::caret(&p, sel.right_center() - vec2(14.0, 0.0), INK_DIM);
        let sresp = sresp.hint("Entrée de la carte qui alimente ce rack · clic : changer");
        let choices = self.input_choices();
        egui::Popup::menu(&sresp).show(|ui| {
            for (l, rr) in choices {
                let label = format!("Entrée {} · {}", pair_label(l, rr), if l == rr { "mono" } else { "stéréo" });
                if ui.selectable_label(cfg.in_l == l && cfg.in_r == rr, label).clicked() {
                    actions.push(Action::SetRoute(k, (l, rr), cfg.outs.clone()));
                }
            }
        });
        x = sel.right() + 10.0;
        let gr = Rect::from_min_size(pos2(x, a.center().y - 18.0), vec2(118.0, 36.0));
        changed |= db_value(ui, gr, egui::Id::unique(("gain", id)), "Gain", &mut self.rack.session.racks[k].in_gain_db, -24.0, 24.0);
        x = gr.right() + 12.0;
        let phr = Rect::from_min_size(pos2(a.right() - 12.0 - 36.0, a.center().y - 18.0), vec2(36.0, 36.0));
        let tr = Rect::from_min_size(pos2(phr.left() - 8.0 - 54.0, a.center().y - 18.0), vec2(54.0, 36.0));
        let st = self.rack_meters.entry(id).or_default();
        let (in_m, out_m) = (
            MeterState::at(st[0].level.max(st[1].level), st[0].hold.max(st[1].hold)),
            MeterState::at(st[2].level.max(st[3].level), st[2].hold.max(st[3].hold)),
        );
        if tr.left() - 12.0 - x > 30.0 {
            hbar(&p, Rect::from_min_max(pos2(x, a.center().y - 3.0), pos2(tr.left() - 12.0, a.center().y + 3.0)), &in_m);
        }
        let tone = self.rack.engine.controls.test_tone.load(Ordering::Relaxed);
        if super::ensemble::state_button(ui, tr, egui::Id::unique("tone"), "Test", tone, LAMP, CHASSIS_DEEP)
            .hint("Signal de test 440 Hz à la place de l'entrée, pour vérifier la chaîne sans micro")
            .clicked()
        {
            self.rack.engine.controls.test_tone.store(!tone, Ordering::Relaxed);
        }
        if super::ensemble::state_button(ui, phr, egui::Id::unique(("io_ph", id)), "ø", cfg.invert, PROC, Color32::from_rgb(0x03, 0x14, 0x1C))
            .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
            .clicked()
        {
            self.rack.set_rack_invert(k, !cfg.invert);
        }

        // Départs.
        p.rect_filled(b, 12.0, PANEL_BOTTOM);
        let mut x = b.left() + 16.0;
        let cw = p.text(pos2(x, b.center().y), Align2::LEFT_CENTER, "DÉPARTS", cap_f, SEND_INK).width();
        x += cw + 14.0;
        let vr = Rect::from_min_size(pos2(b.right() - 12.0 - 128.0, b.center().y - 18.0), vec2(128.0, 36.0));
        changed |= db_value(ui, vr, egui::Id::unique(("vol", id)), "Volume", &mut self.rack.session.racks[k].out_gain_db, -60.0, 12.0);
        let mx1 = vr.left() - 12.0;
        let summary = if cfg.outs.is_empty() {
            "Aucune sortie".to_string()
        } else {
            cfg.outs
                .iter()
                .map(|o| {
                    let n = if o.micro_place().is_some() { self.rack.out_label(o).replace("Sortie Windows", "Windows") } else { format!("Carte {}", self.rack.out_label(o)) };
                    let d = cfg.out_db(o);
                    if d.abs() < 0.05 { n } else { format!("{n} {}", format!("{:+.1}", d).replace('.', ",").replace('-', "−")) }
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let sf = FontId::new(14.0, strong());
        let room = (mx1 - x) * if mx1 - x > 260.0 { 0.62 } else { 1.0 };
        let sresp = ui.interact(Rect::from_min_size(pos2(x, b.top()), vec2(room, b.height())), egui::Id::unique(("io_outs", id)), Sense::click());
        let used = p.text(pos2(x, b.center().y), Align2::LEFT_CENTER, fit(&p, &summary, &sf, room), sf, if cfg.outs.is_empty() { LED_AMBER } else if sresp.hovered() { INK } else { INK_DIM }).width();
        if sresp.hint("Où part ce rack · clic : régler les départs sur la Console").clicked() {
            self.view = View::Overview;
        }
        let m0 = x + used + 14.0;
        if mx1 - m0 > 30.0 {
            hbar(&p, Rect::from_min_max(pos2(m0, b.center().y - 3.0), pos2(mx1, b.center().y + 3.0)), &out_m);
        }
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    /// La chaîne du rack : une grande ligne par plugin, puis « + Ajouter un plugin ».
    fn units(&mut self, ui: &mut egui::Ui, area: Rect, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let n = self.rack.plugins().len();
        let w = area.width();
        let show_mix = w > 620.0;
        let show_lat = w > 760.0;
        let show_midi = w > 860.0;
        let p = ui.painter().clone();

        // Titre de groupe.
        let head = Rect::from_min_size(area.min, vec2(w, 20.0));
        p.rect_filled(Rect::from_min_size(head.left_center() - vec2(0.0, 4.0), vec2(8.0, 8.0)), 2.0, PROC);
        p.text(head.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, "CHAÎNE · DE HAUT EN BAS", FontId::new(12.0, strong()), PROC_INK);
        p.text(head.right_center(), Align2::RIGHT_CENTER, "glisse une ligne pour changer l'ordre", FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);

        let body = Rect::from_min_max(pos2(area.left(), head.bottom() + 12.0), area.max);
        let rh = 54.0;
        let drag_lib = egui::DragAndDrop::has_payload_of_type::<ClassEntry>(ui.ctx());
        let drag_unit = egui::DragAndDrop::has_payload_of_type::<UnitDrag>(ui.ctx());
        let sel_uid = self.unit_sel.filter(|u| self.rack.plugins().iter().any(|p| p.uid == *u)).or_else(|| self.rack.plugins().first().map(|p| p.uid));

        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            egui::ScrollArea::vertical().id_salt(("units", cfg.id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for i in 0..n {
                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), rh), Sense::hover());
                    let p = ui.painter().clone();
                    let plug = &self.rack.plugins()[i];
                    let uid = plug.uid;
                    let bypass = plug.flags.bypass.load(Ordering::Relaxed);
                    let faulted = plug.flags.faulted.load(Ordering::Relaxed);
                    let nans = plug.flags.nan_events.load(Ordering::Relaxed);
                    let name = plug.entry.name.clone();
                    let vendor = plug.entry.vendor.clone();
                    let (_, fam) = family(&plug.entry.sub_categories, &plug.entry.name);
                    let has_editor = plug.has_editor();
                    let editor_open = plug.editor.is_some();
                    let mix = plug.mix();
                    let sr = self.rack.engine.running.as_ref().map(|nn| nn.sample_rate as f32);
                    let lat = sr.map(|s| plug.latency as f32 * 1000.0 / s).unwrap_or(0.0);
                    let selected = sel_uid == Some(uid);
                    let rack_on = cfg.on;
                    let active = !bypass && !faulted;
                    let a = |c: Color32| if rack_on { c } else { c.gamma_multiply(0.5) };

                    let resp = ui.interact(rr, egui::Id::unique(("unit", uid)), Sense::click_and_drag());
                    let bg = if selected { SELECT_PANEL } else if faulted { LED_RED.gamma_multiply(0.16) } else if active { a(PROC_BG) } else { PANEL_BOTTOM };
                    p.rect_filled(rr, 10.0, bg);
                    if selected {
                        p.rect_stroke(rr, 10.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                    } else if resp.hovered() {
                        p.rect_stroke(rr, 10.0, Stroke::new(1.0, INK_DIM), egui::StrokeKind::Inside);
                    }
                    if drag_unit && resp.contains_pointer() {
                        p.line_segment([rr.left_top(), rr.right_top()], Stroke::new(2.0, ACCENT));
                    }
                    let cy = rr.center().y;
                    p.text(pos2(rr.left() + 16.0, cy), Align2::LEFT_CENTER, format!("{}", i + 1), FontId::new(14.0, egui::FontFamily::Proportional), INK_FAINT);
                    // Interrupteur : allumé = cyan, contourné = gris, en erreur = rouge.
                    let sw = Rect::from_min_size(pos2(rr.left() + 44.0, cy - 13.0), vec2(46.0, 26.0));
                    let swresp = ui.interact(sw.expand(4.0), egui::Id::unique(("sw", uid)), Sense::click());
                    p.rect_filled(sw, 13.0, if faulted || nans > 0 { LED_RED } else if active { a(PROC) } else { EDGE_STRONG });
                    let kx = if active { sw.right() - 13.0 } else { sw.left() + 13.0 };
                    p.circle_filled(pos2(kx, cy), 10.0, Color32::WHITE);
                    if swresp
                        .hint(if faulted || nans > 0 { "En erreur : contourné pour protéger la sortie · clic : réessayer" } else if active { "Actif : clic pour le contourner" } else { "Contourné : clic pour le rallumer" })
                        .clicked()
                    {
                        if faulted || nans > 0 {
                            actions.push(Action::ResetFault(i));
                        } else {
                            actions.push(Action::Bypass(k, i, !bypass));
                        }
                    }

                    // Colonnes de droite, de droite à gauche.
                    let mut xr = rr.right() - 16.0;
                    if has_editor {
                        let bt = if editor_open { "Ouverte" } else { "Interface" };
                        let bf = FontId::new(14.0, strong());
                        let bw = p.layout_no_wrap(bt.to_string(), bf.clone(), INK).size().x + 20.0;
                        let br = Rect::from_min_size(pos2(xr - bw, cy - 17.0), vec2(bw, 34.0));
                        let bresp = ui.interact(br, egui::Id::unique(("ed", uid)), Sense::click());
                        if bresp.hovered() {
                            p.rect_filled(br, 8.0, HIGHLIGHT);
                        }
                        p.text(br.center(), Align2::CENTER_CENTER, bt, bf, if editor_open { ACCENT_INK } else if bresp.hovered() { INK } else { INK_DIM });
                        if bresp.hint(if editor_open { "Fermer l'interface du plugin" } else { "Ouvrir l'interface du plugin" }).clicked() {
                            actions.push(Action::Editor(k, i));
                        }
                        xr = br.left() - 12.0;
                    }
                    if show_lat && lat >= 0.05 {
                        let t = format!("{:.1} ms", lat).replace('.', ",");
                        let lw = p.text(pos2(xr, cy), Align2::RIGHT_CENTER, t, FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT).width();
                        xr -= lw + 16.0;
                    }
                    if show_midi {
                        if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid)) {
                            let lw = p.text(pos2(xr, cy), Align2::RIGHT_CENTER, short_trigger(t), FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT).width();
                            xr -= lw + 16.0;
                        }
                    }
                    if show_mix && !faulted {
                        let vr = Rect::from_min_size(pos2(xr - 48.0, cy - 10.0), vec2(48.0, 20.0));
                        p.text(vr.right_center(), Align2::RIGHT_CENTER, pct(mix), FontId::new(14.0, strong()), if active && mix < 0.999 { a(PROC_INK) } else { INK_DIM });
                        let bar = Rect::from_min_size(pos2(vr.left() - 10.0 - 100.0, cy - 3.0), vec2(100.0, 6.0));
                        p.rect_filled(bar, 3.0, EDGE_STRONG);
                        let mut f = bar;
                        f.set_width(bar.width() * mix);
                        p.rect_filled(f, 3.0, if active { a(PROC) } else { INK_FAINT });
                        let mresp = ui.interact(Rect::from_min_max(pos2(bar.left() - 4.0, rr.top()), pos2(vr.right(), rr.bottom())), egui::Id::unique(("mix", uid)), Sense::click_and_drag());
                        if mresp.dragged() || mresp.clicked() {
                            if let Some(pp) = mresp.interact_pointer_pos() {
                                let nm = ((pp.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                                self.rack.set_plugin_mix(uid, (nm * 100.0).round() / 100.0);
                            }
                        }
                        if mresp.double_clicked() {
                            self.rack.set_plugin_mix(uid, 1.0);
                        }
                        if mresp.hovered() || mresp.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        mresp.hint(format!("Dosage de {name} : {} traité · glisse ou clique sur la barre · double-clic : 100 %", pct(mix)));
                        xr = bar.left() - 16.0;
                    }

                    // Nom, marque et famille, état.
                    let name_x = sw.right() + 18.0;
                    let room = xr - name_x;
                    let nf = FontId::new(17.0, strong());
                    let shown = fit(&p, &name, &nf, room.max(40.0));
                    let used = p.text(pos2(name_x, cy), Align2::LEFT_CENTER, shown, nf, if faulted { LED_RED } else if active { a(INK) } else { INK_DIM }).width();
                    let state = if faulted { "en erreur".to_string() } else if nans > 0 { "valeurs invalides".to_string() } else if bypass { "contourné".to_string() } else { String::new() };
                    let mut x2 = name_x + used + 10.0;
                    if !state.is_empty() {
                        let sf = FontId::new(13.0, strong());
                        let sw_ = p.text(pos2(x2, cy + 1.0), Align2::LEFT_CENTER, &state, sf, if faulted || nans > 0 { LED_RED } else { INK_DIM }).width();
                        x2 += sw_ + 10.0;
                    }
                    if xr - x2 > 40.0 {
                        let sf = FontId::new(13.0, egui::FontFamily::Proportional);
                        p.text(pos2(x2, cy + 1.0), Align2::LEFT_CENTER, fit(&p, &format!("{vendor} · {fam}"), &sf, xr - x2), sf, INK_FAINT);
                    }

                    if resp.drag_started() {
                        resp.dnd_set_drag_payload(UnitDrag(i));
                    }
                    if let Some(from) = resp.dnd_release_payload::<UnitDrag>() {
                        if from.0 != i {
                            actions.push(Action::Move(from.0, i));
                        }
                    }
                    let resp = resp.hint(format!("{name} · {fam} · clic : choisir · double-clic : interface · glisser : déplacer · clic droit : actions"));
                    if resp.clicked() {
                        self.unit_sel = Some(uid);
                    }
                    if resp.double_clicked() && has_editor {
                        actions.push(Action::Editor(k, i));
                    }
                    resp.context_menu(|ui| self.unit_menu(ui, k, i, n, actions));
                }
                // Une seule ligne pour ajouter : cible du glisser-déposer depuis la bibliothèque.
                let (ar, aresp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                let p = ui.painter();
                let hot = drag_lib || aresp.hovered();
                if hot {
                    p.rect_filled(ar, 10.0, PANEL_BOTTOM);
                }
                p.add(egui::Shape::dashed_line(&[ar.left_top(), ar.right_top(), ar.right_bottom(), ar.left_bottom(), ar.left_top()], Stroke::new(1.0, if drag_lib { ACCENT } else if hot { INK_DIM } else { EDGE_STRONG }), 5.0, 4.0));
                let t1 = if drag_lib { "Dépose ici pour monter le plugin" } else { "+ Ajouter un plugin" };
                let g1 = p.layout_no_wrap(t1.to_string(), FontId::new(15.0, strong()), if drag_lib { ACCENT_INK } else { INK_DIM });
                let g2 = p.layout_no_wrap(if drag_lib { String::new() } else { "   double-clique dans la bibliothèque, ou glisse-le ici".to_string() }, FontId::new(14.0, egui::FontFamily::Proportional), INK_FAINT);
                let tw = g1.size().x + g2.size().x;
                let x0 = ar.center().x - tw / 2.0;
                let g1w = g1.size().x;
                p.galley(pos2(x0, ar.center().y - g1.size().y / 2.0), g1, INK);
                p.galley(pos2(x0 + g1w, ar.center().y - g2.size().y / 2.0), g2, INK);
                aresp.hint("La bibliothèque est à gauche : double-clique sur un plugin, ou glisse-le sur cette ligne");
            });
        });

        // Dépôt d'un plugin de la bibliothèque n'importe où sur la chaîne : monté en bas.
        let drop = ui.interact(body, egui::Id::unique("rack_drop"), Sense::hover());
        if let Some(entry) = drop.dnd_release_payload::<ClassEntry>() {
            actions.push(Action::Add((*entry).clone()));
        }
    }

    /// Menu d'une unité (clic droit).
    fn unit_menu(&mut self, ui: &mut egui::Ui, k: usize, i: usize, n: usize, actions: &mut Vec<Action>) {
        let plug = &self.rack.plugins()[i];
        let uid = plug.uid;
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let has_editor = plug.has_editor();
        let safe = self.rack.is_recall_safe(uid);
        if ui.button(if bypass { "Rallumer" } else { "Contourner (bypass)" }).clicked() {
            actions.push(Action::Bypass(k, i, !bypass));
            ui.close();
        }
        if has_editor && ui.button("Ouvrir l'interface").clicked() {
            actions.push(Action::Editor(k, i));
            ui.close();
        }
        ui.separator();
        if ui.button(if safe { "Ne plus protéger des scènes" } else { "Protéger des scènes" }).hint("Protégé : aucune scène ne modifie ce plugin (pratique pour un limiteur de sortie)").clicked() {
            actions.push(Action::SetSafe(uid, !safe));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI (bypass)").clicked() {
            actions.push(Action::Learn(Target::Bypass(uid)));
            ui.close();
        }
        ui.separator();
        if ui.add_enabled(i > 0, egui::Button::new("Monter")).clicked() {
            actions.push(Action::Move(i, i - 1));
            ui.close();
        }
        if ui.add_enabled(i + 1 < n, egui::Button::new("Descendre")).clicked() {
            actions.push(Action::Move(i, i + 1));
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new("Retirer du rack").color(LED_RED)).clicked() {
            self.unit_sel = Some(uid);
            self.confirm_remove = Some(i);
            ui.close();
        }
    }

    // ----- Unité choisie -----------------------------------------------------
    fn inspector(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let n = self.rack.plugins().len();
        // Par défaut : le premier plugin du rack.
        let idx = self.unit_sel.and_then(|u| self.rack.plugins().iter().position(|p| p.uid == u)).or(if n > 0 { Some(0) } else { None });
        let p = ui.painter().clone();
        let w = ui.available_width();
        let caps = |p: &Painter, r: Rect, t: &str, ink: Color32| {
            p.text(r.left_center(), Align2::LEFT_CENTER, t, FontId::new(12.0, strong()), ink);
        };
        let (hr, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        caps(&p, hr, "PLUGIN CHOISI", INK_FAINT);
        let Some(i) = idx else {
            ui.add_space(10.0);
            ui.label(RichText::new("Le rack est vide. Monte un plugin depuis la bibliothèque : double-clic, ou glisse-le sur la chaîne.").size(14.0).color(INK_DIM));
            return;
        };
        let plug = &self.rack.plugins()[i];
        let uid = plug.uid;
        let name = plug.entry.name.clone();
        let vendor = plug.entry.vendor.clone();
        let (_, fam) = family(&plug.entry.sub_categories, &plug.entry.name);
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let faulted = plug.flags.faulted.load(Ordering::Relaxed);
        let has_editor = plug.has_editor();
        let editor_open = plug.editor.is_some();
        let mix = plug.mix();
        let lat = self.rack.engine.running.as_ref().map(|nn| plug.latency as f32 * 1000.0 / nn.sample_rate as f32);
        let (pi, po) = self.diag.plug.get(&uid).copied().unwrap_or((0.0, 0.0));
        let safe = self.rack.is_recall_safe(uid);
        let rack_on = self.rack.session.racks[k].on;

        // Nom en grand, marque et famille, état.
        ui.add_space(8.0);
        let (nr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
        let nf = FontId::new(28.0, strong());
        p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &name, &nf, w), nf, INK);
        let (vr, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        let vf = FontId::new(14.0, egui::FontFamily::Proportional);
        p.text(vr.left_center(), Align2::LEFT_CENTER, fit(&p, &format!("{} · {fam}", if vendor.is_empty() { "Éditeur inconnu" } else { &vendor }), &vf, w), vf, INK_DIM);
        ui.add_space(6.0);
        let (sr, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        let (st, st_bg, st_ink) = if faulted {
            ("En erreur", LED_RED, Color32::WHITE)
        } else if !rack_on {
            ("Rack éteint", EDGE_STRONG, INK)
        } else if bypass {
            ("Contourné", EDGE_STRONG, INK)
        } else {
            ("Allumé", PROC_BG, PROC_INK)
        };
        let sf = FontId::new(13.0, strong());
        let sw = p.layout_no_wrap(st.to_string(), sf.clone(), INK).size().x + 18.0;
        let chip = Rect::from_min_size(sr.min, vec2(sw, 26.0));
        p.rect_filled(chip, 7.0, st_bg);
        p.text(chip.center(), Align2::CENTER_CENTER, st, sf, st_ink);
        let lt = lat.map(|l| format!("latence {}", format!("{:.1} ms", l).replace('.', ","))).unwrap_or_else(|| "latence : audio arrêté".into());
        p.text(pos2(chip.right() + 12.0, sr.center().y), Align2::LEFT_CENTER, lt, FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);

        // Action principale : l'interface du plugin.
        ui.add_space(14.0);
        if has_editor {
            let (br, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
            let (t, fill, ink) = if editor_open { ("Fermer l'interface", None, INK) } else { ("Ouvrir l'interface", Some(ACCENT), Color32::WHITE) };
            if action_button(ui, br, egui::Id::unique(("insp_ed", uid)), t, fill, ink, 16.0).hint("L'interface du plugin, dans sa propre fenêtre · aussi : double-clic sur la ligne").clicked() {
                actions.push(Action::Editor(k, i));
            }
            ui.add_space(8.0);
        }
        let (br, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
        let half = (w - 8.0) / 2.0;
        let b1 = Rect::from_min_size(br.min, vec2(half, 40.0));
        let b2 = Rect::from_min_size(pos2(b1.right() + 8.0, br.top()), vec2(half, 40.0));
        let lbl = if faulted { "Réessayer" } else if bypass { "Rallumer" } else { "Contourner" };
        if action_button(ui, b1, egui::Id::unique(("insp_byp", uid)), lbl, None, INK, 15.0)
            .hint(if faulted { "En erreur : contourné pour protéger la sortie · clic : réessayer" } else if bypass { "Le remettre dans la chaîne" } else { "Le laisser en place sans qu'il traite le son" })
            .clicked()
        {
            if faulted {
                actions.push(Action::ResetFault(i));
            } else {
                actions.push(Action::Bypass(k, i, !bypass));
            }
        }
        if self.confirm_remove == Some(i) {
            if action_button(ui, b2, egui::Id::unique(("insp_rm2", uid)), "Oui, retirer", Some(LED_RED), Color32::WHITE, 15.0).hint("Ses réglages seront perdus").clicked() {
                actions.push(Action::Remove(i));
                self.confirm_remove = None;
                self.unit_sel = None;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Ses réglages seront perdus.").size(13.0).color(INK_DIM));
                if ui.link(RichText::new("Annuler").size(13.0).color(INK)).clicked() {
                    self.confirm_remove = None;
                }
            });
        } else if action_button(ui, b2, egui::Id::unique(("insp_rm", uid)), "Retirer", None, RED_INK, 15.0).hint("Retirer ce plugin du rack (on te demande de confirmer)").clicked() {
            self.confirm_remove = Some(i);
        }

        // Le milieu défile si la fenêtre est basse ; le bas reste en place.
        let body_h = (ui.available_height() - 84.0).max(80.0);
        egui::ScrollArea::vertical().id_salt(("insp_body", uid)).max_height(body_h).auto_shrink([false, true]).show(ui, |ui| {
            let p = ui.painter().clone();
            let w = ui.available_width();
            // Dosage.
            ui.add_space(18.0);
            let (dr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            p.rect_filled(Rect::from_min_size(dr.left_center() - vec2(0.0, 4.0), vec2(8.0, 8.0)), 2.0, PROC);
            p.text(dr.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, "DOSAGE", FontId::new(12.0, strong()), PROC_INK);
            p.text(dr.right_center(), Align2::RIGHT_CENTER, pct(mix), FontId::new(16.0, strong()), if mix < 0.999 { PROC_INK } else { INK });
            ui.add_space(6.0);
            let (mr, mresp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click_and_drag());
            let track = Rect::from_center_size(mr.center(), vec2(w - 4.0, 8.0));
            p.rect_filled(track, 4.0, EDGE_STRONG);
            let mut f = track;
            f.set_width(track.width() * mix);
            p.rect_filled(f, 4.0, if faulted || bypass { INK_FAINT } else { PROC });
            p.circle_filled(pos2(track.left() + track.width() * mix, track.center().y), if mresp.hovered() || mresp.dragged() { 10.0 } else { 9.0 }, Color32::WHITE);
            if mresp.dragged() || mresp.clicked() {
                if let Some(pp) = mresp.interact_pointer_pos() {
                    let nm = ((pp.x - track.left()) / track.width()).clamp(0.0, 1.0);
                    self.rack.set_plugin_mix(uid, (nm * 100.0).round() / 100.0);
                }
            }
            if mresp.double_clicked() {
                self.rack.set_plugin_mix(uid, 1.0);
            }
            mresp.hint("Part du son traitée par ce plugin, le reste passe sans traitement · double-clic : 100 %");
            let (lr, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
            let tf = FontId::new(12.0, egui::FontFamily::Proportional);
            p.text(lr.left_center(), Align2::LEFT_CENTER, "son direct", tf.clone(), INK_FAINT);
            p.text(lr.right_center(), Align2::RIGHT_CENTER, "tout traité", tf, INK_FAINT);

            // Dans les scènes.
            ui.add_space(18.0);
            let (cr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            p.rect_filled(Rect::from_min_size(cr.left_center() - vec2(0.0, 4.0), vec2(8.0, 8.0)), 2.0, SCENE);
            p.text(cr.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, "DANS LES SCÈNES", FontId::new(12.0, strong()), SCENE);
            ui.add_space(8.0);
            let snaps: Vec<(String, Option<(bool, Scope)>)> = self.rack.session.snapshots.iter().map(|s| (s.name.clone(), s.entries.iter().find(|e| e.uid == uid).map(|e| (e.bypass, e.scope)))).collect();
            let all = |sc: Scope| !snaps.is_empty() && snaps.iter().all(|(_, e)| e.map(|x| x.1) == Some(sc));
            let current = if safe { 2 } else if all(Scope::Full) { 0 } else if all(Scope::BypassOnly) { 1 } else { 9 };
            let (gr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            p.rect_filled(gr, 9.0, PANEL_TOP);
            let weights = [0.42, 0.30, 0.28];
            let mut sx = gr.left();
            for (j, label) in ["Réglages + état", "État seul", "Protégé"].into_iter().enumerate() {
                let segw = gr.width() * weights[j];
                let br = Rect::from_min_size(pos2(sx, gr.top()), vec2(segw, 36.0)).shrink(3.0);
                sx += segw;
                let resp = ui.interact(br, egui::Id::unique(("scope", j, uid)), Sense::click());
                let on = current == j;
                if on {
                    p.rect_filled(br, 7.0, SCENE);
                } else if resp.hovered() {
                    p.rect_filled(br, 7.0, HIGHLIGHT);
                }
                let lf = FontId::new(if w < 320.0 { 12.0 } else { 13.0 }, strong());
                p.text(br.center(), Align2::CENTER_CENTER, fit(&p, label, &lf, br.width() - 4.0), lf, if on { Color32::from_rgb(0x1A, 0x18, 0x02) } else { INK_DIM });
                let hint = match j {
                    0 => "Chaque scène rappelle ses réglages et son état (allumé ou contourné)",
                    1 => "Les scènes allument ou contournent ce plugin, sans toucher à ses réglages",
                    _ => "Aucune scène ne touche ce plugin, même les prochaines (pratique pour un limiteur de sortie)",
                };
                if resp.hint(hint).clicked() && !on {
                    match j {
                        2 => actions.push(Action::SetSafe(uid, true)),
                        _ => {
                            if safe {
                                actions.push(Action::SetSafe(uid, false));
                            }
                            let sc = if j == 0 { Scope::Full } else { Scope::BypassOnly };
                            for s in 0..snaps.len() {
                                actions.push(Action::SetScope(s, uid, sc));
                            }
                        }
                    }
                }
            }
            ui.add_space(6.0);
            if current == 9 && !snaps.is_empty() {
                ui.label(RichText::new("Varie selon la scène : réglé scène par scène dans « Modifier ».").size(13.0).color(INK_DIM));
            }
            if snaps.is_empty() {
                ui.label(RichText::new("Pas encore de scène : règle ton rack, puis capture une scène (page Scènes, F3).").size(13.0).color(INK_DIM));
            }
            let active_scene = self.rack.session.active_snapshot;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (s, (sname, e)) in snaps.iter().enumerate() {
                    let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    let pp = ui.painter();
                    let cur = active_scene == Some(s);
                    if cur {
                        pp.rect_filled(rr, 7.0, SCENE_BG);
                        pp.rect_stroke(rr, 7.0, Stroke::new(1.0, SCENE_EDGE), egui::StrokeKind::Inside);
                    } else if resp.hovered() {
                        pp.rect_filled(rr, 7.0, PANEL_BOTTOM);
                    }
                    pp.text(pos2(rr.left() + 10.0, rr.center().y), Align2::LEFT_CENTER, (s + 1).to_string(), FontId::new(13.0, egui::FontFamily::Proportional), if cur { SCENE } else { INK_FAINT });
                    let (txt, lit) = match (safe, e) {
                        (true, _) => ("protégé", false),
                        (_, None) => ("absent", false),
                        (_, Some((_, Scope::Ignore))) => ("pas touché", false),
                        (_, Some((true, _))) => ("contourné", false),
                        (_, Some((false, _))) => ("allumé", true),
                    };
                    let st_w = 92.0;
                    let nf = FontId::new(14.0, if cur { strong() } else { egui::FontFamily::Proportional });
                    pp.text(pos2(rr.left() + 32.0, rr.center().y), Align2::LEFT_CENTER, fit(pp, sname, &nf, rr.width() - 32.0 - st_w - 14.0), nf, INK);
                    pp.circle_filled(pos2(rr.right() - st_w, rr.center().y), 4.0, if lit { LED_GREEN } else { EDGE_STRONG });
                    pp.text(pos2(rr.right() - st_w + 10.0, rr.center().y), Align2::LEFT_CENTER, txt, FontId::new(13.0, egui::FontFamily::Proportional), if lit { INK } else { INK_FAINT });
                    if resp.hint(format!("Scène {} « {sname} » : {txt} · clic : modifier la scène", s + 1)).clicked() {
                        actions.push(Action::EditScene(s));
                    }
                }
            });

            // Pédalier ou MIDI.
            ui.add_space(16.0);
            let (pr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            caps(&p, pr, "PÉDALIER / MIDI", INK_FAINT);
            ui.add_space(6.0);
            let learning = self.learning == Some(Target::Bypass(uid));
            let trig = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid));
            let (lr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            let bw = 112.0;
            let lb = Rect::from_min_size(pos2(lr.right() - bw, lr.top()), vec2(bw, 36.0));
            if action_button(ui, lb, egui::Id::unique(("insp_learn", uid)), if learning { "J'écoute…" } else { "Apprendre" }, learning.then_some(LAMP), if learning { CHASSIS_DEEP } else { INK }, 14.0)
                .hint("Associe une pédale, une note ou un CC au contournement de ce plugin")
                .clicked()
            {
                actions.push(Action::Learn(Target::Bypass(uid)));
            }
            let t = if learning { "Appuie sur la pédale ou la touche…".to_string() } else { trig.map(|t| format!("{} › contourner", t.label())).unwrap_or_else(|| "Aucune commande".into()) };
            let f = FontId::new(14.0, if trig.is_some() { strong() } else { egui::FontFamily::Proportional });
            p.text(pos2(lr.left(), lr.center().y), Align2::LEFT_CENTER, fit(&p, &t, &f, lb.left() - lr.left() - 10.0), f, if learning { LAMP } else if trig.is_some() { INK } else { INK_FAINT });
        });

        // En bas : place dans la chaîne et activité.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let (ar, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
            let pp = ui.painter();
            pp.text(ar.left_center(), Align2::LEFT_CENTER, "Activité", FontId::new(13.0, egui::FontFamily::Proportional), INK_FAINT);
            let show = self.rack.engine.is_running() && !bypass && rack_on;
            let bx = ar.left() + 70.0;
            hbar_linear(pp, Rect::from_min_size(pos2(bx, ar.center().y - 5.0), vec2(w - 70.0, 4.0)), if show { pi } else { 0.0 });
            hbar_linear(pp, Rect::from_min_size(pos2(bx, ar.center().y + 1.0), vec2(w - 70.0, 4.0)), if show { po } else { 0.0 });
            ui.add_space(8.0);
            let (mr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            let half = (w - 8.0) / 2.0;
            let up = Rect::from_min_size(mr.min, vec2(half, 36.0));
            let down = Rect::from_min_size(pos2(up.right() + 8.0, mr.top()), vec2(half, 36.0));
            if i > 0 && action_button(ui, up, egui::Id::unique(("insp_up", uid)), "Monter", None, INK, 14.0).hint("Plus tôt dans la chaîne").clicked() {
                actions.push(Action::Move(i, i - 1));
            }
            if i + 1 < n && action_button(ui, down, egui::Id::unique(("insp_down", uid)), "Descendre", None, INK, 14.0).hint("Plus tard dans la chaîne").clicked() {
                actions.push(Action::Move(i, i + 1));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::family;

    #[test]
    fn families_from_vst3_categories_then_names() {
        assert_eq!(family("Fx|EQ", "Pro-Q 3").0, "EQ");
        assert_eq!(family("Fx|Dynamics", "Pro-C 2").0, "DYN");
        assert_eq!(family("Fx|Reverb", "Pro-R 2").0, "REV");
        assert_eq!(family("Fx|Delay", "Timeless 3").0, "DLY");
        assert_eq!(family("Fx|Pitch Shift", "OVox").0, "VOX");
        assert_eq!(family("Instrument|Synth|Fx", "Twin 3").0, "INS");
        // Catégorie vide : on devine d'après le nom.
        assert_eq!(family("", "Raum").0, "REV");
        assert_eq!(family("Fx", "H-Delay").0, "DLY");
        assert_eq!(family("Fx", "Mystère").0, "FX");
    }
}
