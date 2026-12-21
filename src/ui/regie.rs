//! Direction « Régie » : barre des pages à gauche (F1 à F5), barre du haut avec le rack
//! choisi, la scène et le GO, et page Rack rangée comme
//! une vraie baie : la liste des racks et la bibliothèque à gauche, le rack en unités
//! (12 ou 24 U) au centre, l'unité choisie à droite.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Painter, Pos2, Rect, RichText, Sense, Stroke, UiBuilder};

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
    p.text(pos, align, text.to_uppercase(), FontId::new(11.0, strong()), INK_DIM)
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
            p.rect_filled(r, 5.0, if resp.hovered() { c.gamma_multiply(0.88) } else { c });
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(12.0, strong()), CHASSIS_DEEP);
        }
        None => {
            p.rect_filled(r, 5.0, if resp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
            p.rect_stroke(r, 5.0, Stroke::new(1.0, if resp.hovered() { INK_FAINT } else { EDGE_STRONG }), egui::StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(12.0, strong()), INK);
        }
    }
    resp
}

/// Gros interrupteur carré de l'en-tête du rack (ON, M, S).
pub(super) fn big_toggle(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, on: bool, color: Color32, ink_on: Color32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 7.0, color);
    } else {
        p.rect_filled(r, 7.0, if resp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
        p.rect_stroke(r, 7.0, Stroke::new(1.0, if resp.hovered() { INK_FAINT } else { EDGE_STRONG }), egui::StrokeKind::Inside);
    }
    p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(15.0, strong()), if on { ink_on } else { INK });
    resp
}

/// Valeur en dB réglable : glisser, molette, double-clic pour revenir à 0 dB.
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
    if resp.hovered() || resp.dragged() {
        p.rect_filled(r, 5.0, HIGHLIGHT);
    }
    let txt = format!("{label} {} dB", format!("{:+.1}", *v).replace('.', ",").replace('-', "−"));
    p.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, txt, FontId::monospace(12.0), if *v == 0.0 { INK } else { ACCENT_INK });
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
                            p.text(pos2(sr.left(), sr.center().y - 9.0), Align2::LEFT_CENTER, top, FontId::new(11.0, strong()), Color32::from_rgb(0xFF, 0xE5, 0x00));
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
            p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "RACK CHOISI", FontId::new(10.0, strong()), INK_FAINT);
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
                ui.painter().text(pos2(cx, full.top() + 62.0), Align2::CENTER_CENTER, "Rack Live", FontId::new(11.0, strong()), INK_DIM);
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
                    p.text(pos2(cx, r.center().y + 12.0), Align2::CENTER_CENTER, key, FontId::monospace(10.0), if active { ACCENT_INK } else { INK_FAINT });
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
                    p.text(pos2(cx, r.center().y + 12.0), Align2::CENTER_CENTER, if play { "F11" } else { "" }, FontId::monospace(10.0), INK_FAINT);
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
                p.text(pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER, line2, FontId::monospace(11.0), INK_DIM);
                let m = &self.rack.engine.meters;
                let drops = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
                let cpu = engine::cpu_load(m).clamp(0.0, 1.0);
                if !narrow {
                    let cx = r.right() - cpu_w - 6.0;
                    let t = if drops > 0 { format!("CPU {} % · {drops} coup.", (cpu * 100.0).round() as i32) } else { format!("CPU {} %", (cpu * 100.0).round() as i32) };
                    p.text(pos2(cx, r.center().y - 7.0), Align2::LEFT_CENTER, t, FontId::monospace(11.0), if drops > 0 { LED_AMBER } else { INK_DIM });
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
        p.text(hr.right_center(), Align2::RIGHT_CENTER, format!("{n} rack{} · {used} plugin{}", if n > 1 { "s" } else { "" }, if used > 1 { "s" } else { "" }), FontId::monospace(11.0), INK_DIM);
        ui.add_space(6.0);
        let max_h = (ui.available_height() * 0.5).max(140.0);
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
        let n_plug = self.rack.chains[k].plugins.len();
        let units = cfg.units.max(n_plug);
        let id = self.rack.chains[k].id;
        let selected = k == self.rack.cur();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
        if selected && self.scroll_to_tab {
            resp.scroll_to_me(None);
            self.scroll_to_tab = false;
        }
        let p = ui.painter().clone();
        let (bg, border) = if selected { (SELECT_BG, ACCENT) } else if resp.hovered() { (PANEL_TOP, EDGE_STRONG) } else { (PANEL_BOTTOM, PANEL_EDGE) };
        p.rect_filled(r, 8.0, if cfg.on { bg } else { CHASSIS });
        p.rect_stroke(r, 8.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
        let bar = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(5.0, r.height() - 2.0));
        p.rect_filled(bar, egui::CornerRadius { nw: 7, sw: 7, ne: 0, se: 0 }, if cfg.on { color } else { color.gamma_multiply(0.35) });

        // Pastille d'état et bouton M à droite.
        let (state, chip_bg, chip_ink) = if !cfg.on {
            ("ÉTEINT", PANEL_EDGE, INK_DIM)
        } else if cfg.mute {
            ("MUET", LED_RED, Color32::WHITE)
        } else if cfg.solo {
            ("SOLO", LED_AMBER, CHASSIS_DEEP)
        } else {
            ("ON", LED_GREEN, ON_GREEN)
        };
        let mr = Rect::from_min_size(pos2(r.right() - 34.0, r.top() + 8.0), vec2(26.0, 22.0));
        let left = r.left() + 16.0;
        let chip_font = FontId::new(10.0, strong());
        let chip_w = p.layout_no_wrap(state.to_string(), chip_font.clone(), INK).size().x + 10.0;
        let chip = Rect::from_min_size(pos2(mr.left() - 6.0 - chip_w, r.top() + 11.0), vec2(chip_w, 16.0));

        if let Some((rk, text)) = &mut self.renaming_rack {
            if *rk == k {
                let er = Rect::from_min_max(pos2(left, r.top() + 6.0), pos2(chip.left() - 6.0, r.top() + 30.0));
                let mut done = false;
                ui.scope_builder(UiBuilder::new().max_rect(er), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(er.width()).font(FontId::new(14.0, strong())));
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
        let name_font = FontId::new(15.0, strong());
        if !renaming {
            p.text(pos2(left, r.top() + 19.0), Align2::LEFT_CENTER, fit(&p, &cfg.name, &name_font, chip.left() - left - 6.0), name_font, if cfg.on { INK } else { INK_DIM });
        }
        p.rect_filled(chip, 3.0, chip_bg);
        p.text(chip.center(), Align2::CENTER_CENTER, state, chip_font, chip_ink);
        let route = format!(
            "{} › {}",
            pair_label(cfg.in_l, cfg.in_r),
            if cfg.outs.is_empty() { "aucune sortie".to_string() } else { cfg.outs.iter().map(|o| self.rack.out_label(o)).collect::<Vec<_>>().join(" · ") }
        );
        let small = FontId::new(12.0, egui::FontFamily::Proportional);
        p.text(pos2(left, r.top() + 36.0), Align2::LEFT_CENTER, fit(&p, &format!("Entrée {route}"), &small, r.right() - left - 10.0), small, INK_DIM);
        let lvl = self.rack_meters.get(&id).map(|m| m[2].level.max(m[3].level)).unwrap_or(-120.0);
        let u_txt = format!("{n_plug}/{units} U");
        let uw = p.layout_no_wrap(u_txt.clone(), FontId::monospace(10.0), INK).size().x;
        let lr = Rect::from_min_max(pos2(left, r.top() + 49.0), pos2(r.right() - 16.0 - uw, r.top() + 53.0));
        let mut ms_ = MeterState::default();
        ms_.level = if cfg.mute { -120.0 } else { lvl };
        ms_.hold = -120.0;
        hbar(&p, lr, &ms_);
        p.text(pos2(r.right() - 10.0, lr.center().y), Align2::RIGHT_CENTER, u_txt, FontId::monospace(10.0), INK_DIM);

        let mresp = big_toggle(ui, mr, egui::Id::unique(("card_mute", id)), "M", cfg.mute, LED_RED, Color32::WHITE);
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
        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        cap(ui.painter(), hr.left_center(), Align2::LEFT_CENTER, "Bibliothèque");
        // Choix du classement : par type ou par marque.
        let seg_w = 70.0;
        for (j, (label, by_vendor)) in [("Par marque", true), ("Par type", false)].into_iter().enumerate() {
            let sr = Rect::from_min_size(pos2(hr.right() - seg_w * (j + 1) as f32, hr.top()), vec2(seg_w, 22.0));
            let resp = ui.interact(sr, egui::Id::unique(("lib_seg", j)), Sense::click());
            let on = self.lib_by_vendor == by_vendor;
            let p = ui.painter();
            p.rect_filled(sr, 4.0, if on { PANEL_TOP } else if resp.hovered() { PANEL_BOTTOM } else { Color32::TRANSPARENT });
            p.rect_stroke(sr, 4.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
            p.text(sr.center(), Align2::CENTER_CENTER, label, FontId::new(11.5, if on { strong() } else { egui::FontFamily::Proportional }), if on { INK } else { INK_DIM });
            if resp.clicked() {
                self.lib_by_vendor = by_vendor;
            }
        }
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Chercher : reverb, Pro-Q, Waves…").desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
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
        egui::ScrollArea::vertical().id_salt("library").auto_shrink([false, false]).max_height(ui.available_height() - 40.0).show(ui, |ui| {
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
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 4.0, PANEL_BOTTOM);
                    }
                    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                    let mut x = r.left() + 2.0;
                    if !self.lib_by_vendor {
                        let tag = Rect::from_min_size(pos2(x, r.center().y - 9.0), vec2(38.0, 18.0));
                        p.rect_stroke(tag, 3.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
                        p.text(tag.center(), Align2::CENTER_CENTER, key, FontId::monospace(10.0), INK_DIM);
                        x = tag.right() + 10.0;
                    }
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, FontId::new(13.5, if open { strong() } else { egui::FontFamily::Proportional }), INK);
                    p.text(pos2(r.right() - 4.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::monospace(11.0), INK_DIM);
                    if resp.clicked() && f.is_empty() && !self.open_vendors.remove(&store) {
                        self.open_vendors.insert(store);
                    }
                }
                if open {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click_and_drag());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 4.0, PANEL_TOP);
                    }
                    let nf = FontId::new(13.0, egui::FontFamily::Proportional);
                    let indent = if self.lib_by_vendor { 12.0 } else { 48.0 };
                    let nm = fit(p, &c.name, &nf, r.width() - indent - 8.0);
                    let used = p.text(pos2(r.left() + indent, r.center().y), Align2::LEFT_CENTER, nm, nf, if resp.hovered() { INK } else { INK_DIM }).width();
                    let extra = if self.lib_by_vendor { family(&c.sub_categories, &c.name).1.to_string() } else { c.vendor.clone() };
                    let room = r.width() - indent - used - 14.0;
                    if room > 40.0 && !extra.is_empty() {
                        let sf = FontId::new(11.5, egui::FontFamily::Proportional);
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
            self.io_bar(ui, true);
            // En-têtes de colonnes, puis les unités, puis la sortie en bas.
            let rows_h = ui.available_height() - 36.0 - 8.0;
            let rows_r = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), rows_h.max(80.0)));
            ui.allocate_rect(rows_r, Sense::hover());
            self.units(ui, rows_r, actions);
            self.io_bar(ui, false);
        });
    }

    /// En-tête : nom, branchements, occupation, taille, ON / M / S.
    fn face_header(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let color = rack_color(cfg.color);
        let sr = self.sample_rate();
        let ch = &self.rack.chains[k];
        let n_plug = ch.plugins.len();
        let latency = ch.latency;
        let cpu = engine::rack_cpu(&ch.controls);
        let units = cfg.units.max(n_plug);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r, 10.0, PANEL_BOTTOM);
        p.rect_stroke(r, 10.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        p.rect_filled(Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(7.0, r.height() - 2.0)), egui::CornerRadius { nw: 9, sw: 9, ne: 0, se: 0 }, if cfg.on { color } else { color.gamma_multiply(0.35) });

        // À droite : ON M S, puis la taille.
        let bw = 54.0;
        let by = r.center().y - 22.0;
        let mut x = r.right() - 14.0;
        let mut hits = Vec::new();
        for (label, on, col, ink, what) in [
            ("S", cfg.solo, LED_AMBER, CHASSIS_DEEP, 2u8),
            ("M", cfg.mute, LED_RED, Color32::WHITE, 1),
            ("ON", cfg.on, LED_GREEN, ON_GREEN, 0),
        ] {
            x -= bw;
            let br = Rect::from_min_size(pos2(x, by), vec2(bw, 44.0));
            hits.push((br, label, on, col, ink, what));
            x -= 6.0;
        }
        for (br, label, on, col, ink, what) in hits {
            let resp = big_toggle(ui, br, egui::Id::unique(("hdr", label, cfg.id)), label, on, col, ink);
            let hint = match what {
                0 => "Allumé : la chaîne traite le son · éteint : le signal passe sans traitement",
                1 => "Coupe la sortie de ce rack",
                _ => "Solo : seuls les racks en solo sonnent",
            };
            if resp.hint(hint).clicked() {
                actions.push(match what {
                    0 => Action::RackOn(k, !cfg.on),
                    1 => Action::RackMute(k, !cfg.mute),
                    _ => Action::RackSolo(k, !cfg.solo),
                });
            }
        }
        x -= 14.0;
        let size_w = 104.0;
        let sx = x - size_w;
        cap(&p, pos2(sx + size_w / 2.0, by + 4.0), Align2::CENTER_CENTER, "Taille");
        for (j, u) in [12usize, 24].into_iter().enumerate() {
            let sr_ = Rect::from_min_size(pos2(sx + j as f32 * 52.0, by + 14.0), vec2(52.0, 30.0));
            let resp = ui.interact(sr_, egui::Id::unique(("size", u, cfg.id)), Sense::click());
            let on = cfg.units == u;
            let pp = ui.painter();
            pp.rect_filled(sr_, if j == 0 { egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 } } else { egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 } }, if on { ACCENT } else if resp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
            pp.text(sr_.center(), Align2::CENTER_CENTER, format!("{u} U"), FontId::new(13.0, strong()), if on { Color32::WHITE } else { INK_DIM });
            if resp.hint(format!("Rack de {u} unités (la place réservée à l'écran ; un rack plein grandit tout seul)")).clicked() && !on {
                self.rack.session.racks[k].units = u;
                self.rack.mark_dirty();
            }
        }
        p.rect_stroke(Rect::from_min_size(pos2(sx, by + 14.0), vec2(104.0, 30.0)), 6.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);

        // À gauche : nom (26 px), branchements, occupation.
        let left = r.left() + 24.0;
        let text_w = sx - left - 16.0;
        let name_r = Rect::from_min_size(pos2(left, r.top() + 10.0), vec2(text_w, 32.0));
        let renaming = matches!(&self.renaming_rack, Some((rk, _)) if *rk == k);
        if renaming {
            let mut done = false;
            if let Some((_, text)) = &mut self.renaming_rack {
                ui.scope_builder(UiBuilder::new().max_rect(name_r), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(name_r.width().min(360.0)).font(FontId::new(20.0, strong())));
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
            let nf = FontId::new(26.0, strong());
            let shown = fit(&p, &cfg.name, &nf, text_w - 90.0);
            let nw = p.text(name_r.left_center(), Align2::LEFT_CENTER, shown, nf, if cfg.on { INK } else { INK_DIM }).width();
            p.text(pos2(left + nw + 12.0, name_r.center().y + 3.0), Align2::LEFT_CENTER, format!("rack {} / {}", k + 1, self.rack.chains.len()), FontId::monospace(12.0), INK_DIM);
            let nresp = ui.interact(Rect::from_min_size(name_r.min, vec2(nw, name_r.height())), egui::Id::unique(("hdr_name", cfg.id)), Sense::click());
            if nresp.clone().hint(format!("{} · double-clic : renommer · clic droit : couleur, copie, MIDI", cfg.name)).double_clicked() {
                self.renaming_rack = Some((k, cfg.name.clone()));
            }
            nresp.context_menu(|ui| self.rack_menu(ui, k, actions));
        }
        let route = self.route_text(k);
        let route_r = Rect::from_min_size(pos2(left, r.top() + 44.0), vec2(text_w, 16.0));
        let rresp = ui.interact(route_r, egui::Id::unique(("hdr_route", cfg.id)), Sense::click());
        let small = FontId::new(13.0, egui::FontFamily::Proportional);
        let route_txt = if cfg.on { route.clone() } else { format!("Éteint · {route}") };
        p.text(route_r.left_center(), Align2::LEFT_CENTER, fit(&p, &route_txt, &small, text_w), small, if !cfg.on { LED_AMBER } else if rresp.hovered() { INK } else { INK_DIM.gamma_multiply(1.15) });
        if rresp.hint(format!("{route_txt} · clic : changer l'entrée et les sorties (Routage)")).clicked() {
            self.view = View::Routing;
        }
        let mut info = format!("{n_plug} / {units} U occupées");
        if latency > 0 {
            info += &format!(" · latence {}", ms(latency, sr));
        }
        if self.rack.engine.is_running() {
            info += &format!(" · CPU {} %", format!("{:.1}", cpu * 100.0).replace('.', ","));
        }
        p.text(pos2(left, r.top() + 64.0), Align2::LEFT_CENTER, fit(&p, &info, &FontId::monospace(11.0), text_w), FontId::monospace(11.0), INK_DIM);
    }

    /// Barre d'entrée (en haut du rack) ou de sortie (en bas) : niveaux et réglage.
    fn io_bar(&mut self, ui: &mut egui::Ui, input: bool) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r, 8.0, PANEL_BOTTOM);
        p.rect_stroke(r, 8.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
        cap(&p, pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, if input { "Entrée" } else { "Sortie" });
        let label = if input {
            format!("{} · {}", pair_label(cfg.in_l, cfg.in_r), if cfg.in_l == cfg.in_r { "mono" } else { "stéréo" })
        } else if cfg.outs.is_empty() {
            "aucune sortie".to_string()
        } else {
            cfg.outs.iter().map(|o| self.rack.out_label(o)).collect::<Vec<_>>().join(" · ")
        };
        let lf = FontId::new(13.0, egui::FontFamily::Proportional);
        let label_w = if r.width() > 700.0 { 190.0 } else { 130.0 };
        p.text(pos2(r.left() + 86.0, r.center().y), Align2::LEFT_CENTER, fit(&p, &label, &lf, label_w - 10.0), lf, INK);
        let val_w = 132.0;
        let test_w = if input { 50.0 } else { 0.0 };
        let mx0 = r.left() + 86.0 + label_w;
        let mx1 = r.right() - val_w - test_w - 20.0;
        let states = self.rack_meters.entry(id).or_default();
        let (a, b) = if input { (0, 1) } else { (2, 3) };
        let clip = states[a].clip || states[b].clip;
        if mx1 - mx0 > 40.0 {
            hbar(&p, Rect::from_min_max(pos2(mx0, r.center().y - 6.0), pos2(mx1 - 16.0, r.center().y - 1.0)), &states[a]);
            hbar(&p, Rect::from_min_max(pos2(mx0, r.center().y + 1.0), pos2(mx1 - 16.0, r.center().y + 6.0)), &states[b]);
            // Témoin de saturation : clic pour l'effacer.
            let c = pos2(mx1 - 6.0, r.center().y);
            widgets::led(&p, c, 4.0, LED_RED, clip);
            let hit = ui.interact(Rect::from_center_size(c, vec2(16.0, 16.0)), egui::Id::unique(("clip", input, id)), Sense::click());
            if hit.hint(if clip { "Saturation détectée : clic pour effacer" } else { "Témoin de saturation" }).clicked() {
                if let Some(s) = self.rack_meters.get_mut(&id) {
                    s[a].clip = false;
                    s[b].clip = false;
                }
            }
        }
        if input {
            let on = self.rack.engine.controls.test_tone.load(Ordering::Relaxed);
            let tr = Rect::from_min_size(pos2(r.right() - val_w - test_w - 8.0, r.center().y - 11.0), vec2(test_w, 22.0));
            let resp = small_button(ui, tr, egui::Id::unique("tone"), "test", on.then_some(LAMP));
            if resp.hint("Signal de test 440 Hz à la place de l'entrée, pour vérifier la chaîne sans micro").clicked() {
                self.rack.engine.controls.test_tone.store(!on, Ordering::Relaxed);
            }
        }
        let vr = Rect::from_min_size(pos2(r.right() - val_w - 6.0, r.top() + 5.0), vec2(val_w, r.height() - 10.0));
        let cfgm = &mut self.rack.session.racks[k];
        let changed = if input {
            db_value(ui, vr, egui::Id::unique(("gain", id)), "gain", &mut cfgm.in_gain_db, -24.0, 24.0)
        } else {
            db_value(ui, vr, egui::Id::unique(("vol", id)), "volume", &mut cfgm.out_gain_db, -60.0, 12.0)
        };
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    /// Les unités du rack : une ligne par plugin, puis les unités libres.
    fn units(&mut self, ui: &mut egui::Ui, area: Rect, actions: &mut Vec<Action>) {
        let k = self.rack.cur();
        let cfg = self.rack.session.racks[k].clone();
        let n = self.rack.plugins().len();
        let rows = cfg.units.max(n);
        let w = area.width();
        let show_scenes = w > 860.0;
        let show_midi = w > 700.0;
        let show_lat = w > 640.0;
        let show_act = w > 560.0;

        // En-têtes de colonnes.
        let head = Rect::from_min_size(area.min, vec2(w, 18.0));
        let p = ui.painter().clone();
        let rail = 14.0;
        let x_u = head.left() + rail + 10.0;
        cap(&p, pos2(x_u, head.center().y), Align2::LEFT_CENTER, "U");
        cap(&p, pos2(x_u + 42.0, head.center().y), Align2::LEFT_CENTER, "Type");
        cap(&p, pos2(x_u + 90.0, head.center().y), Align2::LEFT_CENTER, "Plugin");
        // Colonnes de droite, de droite à gauche.
        let btn_w = 168.0;
        let mut cols: Vec<(&str, f32, f32)> = Vec::new(); // (titre, x droit, largeur)
        let mut xr = head.right() - rail - 12.0 - btn_w - 12.0;
        if show_act {
            cols.push(("Activité", xr, 64.0));
            xr -= 64.0 + 14.0;
        }
        if show_lat {
            cols.push(("Latence", xr, 58.0));
            xr -= 58.0 + 14.0;
        }
        if show_midi {
            cols.push(("MIDI", xr, 74.0));
            xr -= 74.0 + 14.0;
        }
        if show_scenes {
            cols.push(("Scènes", xr, 120.0));
            xr -= 120.0 + 14.0;
        }
        let name_right = xr;
        for (t, x, cw) in &cols {
            if *t == "Latence" {
                cap(&p, pos2(*x, head.center().y), Align2::RIGHT_CENTER, t);
            } else {
                cap(&p, pos2(x - cw, head.center().y), Align2::LEFT_CENTER, t);
            }
        }

        let body = Rect::from_min_max(pos2(area.left(), head.bottom() + 6.0), area.max);
        let min_h = 22.0;
        let rh = (body.height() / rows as f32).clamp(min_h, 46.0);
        let total = rh * rows as f32;
        // Baie : deux montants de chaque côté, comme une vraie baie.
        p.rect_filled(Rect::from_min_size(body.min, vec2(w, total.min(body.height()))), 8.0, GROOVE);
        let inner_r = Rect::from_min_max(pos2(body.left() + rail, body.top()), pos2(body.right() - rail, body.bottom()));

        let drag_lib = egui::DragAndDrop::has_payload_of_type::<ClassEntry>(ui.ctx());
        let drag_unit = egui::DragAndDrop::has_payload_of_type::<UnitDrag>(ui.ctx());
        let sel_uid = self.unit_sel.filter(|u| self.rack.plugins().iter().any(|p| p.uid == *u)).or_else(|| self.rack.plugins().first().map(|p| p.uid));

        ui.scope_builder(UiBuilder::new().max_rect(inner_r), |ui| {
            egui::ScrollArea::vertical().id_salt(("units", cfg.id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for row in 0..rows {
                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), rh), Sense::hover());
                    let p = ui.painter().clone();
                    p.line_segment([rr.left_bottom(), rr.right_bottom()], Stroke::new(1.0, Color32::from_rgb(0x1E, 0x1E, 0x22)));
                    let u_txt = format!("{:02}", row + 1);
                    if row >= n {
                        // Unité libre : cible du glisser-déposer depuis la bibliothèque.
                        let resp = ui.interact(rr, egui::Id::unique(("free", row)), Sense::hover());
                        p.text(pos2(rr.left() + 10.0, rr.center().y), Align2::LEFT_CENTER, u_txt, FontId::monospace(11.0), INK_FAINT.gamma_multiply(0.8));
                        let first_free = row == n;
                        if drag_lib && first_free {
                            let hov = resp.contains_pointer() || ui.rect_contains_pointer(inner_r);
                            p.rect_stroke(rr.shrink(1.0), 5.0, Stroke::new(1.0, if hov { ACCENT } else { TICK }), egui::StrokeKind::Inside);
                            p.text(rr.center(), Align2::CENTER_CENTER, "Dépose ici pour monter le plugin", FontId::new(12.5, strong()), if hov { ACCENT_INK } else { INK_DIM });
                        } else {
                            p.line_segment([pos2(rr.left() + 52.0, rr.center().y), pos2(rr.right() - 60.0, rr.center().y)], Stroke::new(1.0, Color32::from_rgb(0x24, 0x24, 0x2A)));
                            p.text(pos2(rr.right() - 14.0, rr.center().y), Align2::RIGHT_CENTER, "libre", FontId::new(11.5, egui::FontFamily::Proportional), INK_FAINT);
                        }
                        resp.hint("Unité libre : double-clique sur un plugin de la bibliothèque, ou glisse-le sur le rack");
                        continue;
                    }
                    let i = row;
                    let plug = &self.rack.plugins()[i];
                    let uid = plug.uid;
                    let bypass = plug.flags.bypass.load(Ordering::Relaxed);
                    let faulted = plug.flags.faulted.load(Ordering::Relaxed);
                    let nans = plug.flags.nan_events.load(Ordering::Relaxed);
                    let name = plug.entry.name.clone();
                    let vendor = plug.entry.vendor.clone();
                    let (code, fam) = family(&plug.entry.sub_categories, &plug.entry.name);
                    let has_editor = plug.has_editor();
                    let editor_open = plug.editor.is_some();
                    let sr = self.rack.engine.running.as_ref().map(|nn| nn.sample_rate as f32);
                    let lat = sr.map(|s| plug.latency as f32 * 1000.0 / s).unwrap_or(0.0);
                    let (pi, po) = self.diag.plug.get(&uid).copied().unwrap_or((0.0, 0.0));
                    let safe = self.rack.is_recall_safe(uid);
                    let selected = sel_uid == Some(uid);
                    let rack_on = cfg.on;
                    let active = !bypass && rack_on && !faulted;

                    let resp = ui.interact(rr, egui::Id::unique(("unit", uid)), Sense::click_and_drag());
                    let bg = if selected { SELECT_BG } else if resp.hovered() { PANEL_TOP } else { PANEL_BOTTOM };
                    p.rect_filled(rr.shrink2(vec2(0.0, 0.5)), 0.0, bg);
                    if selected {
                        p.rect_stroke(rr, 0.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
                    }
                    if drag_unit && resp.contains_pointer() {
                        p.line_segment([rr.left_top(), rr.right_top()], Stroke::new(2.0, ACCENT));
                    }
                    let cy = rr.center().y;
                    p.text(pos2(rr.left() + 10.0, cy), Align2::LEFT_CENTER, &u_txt, FontId::monospace(11.0), INK_DIM);
                    // Témoin : vert = traite le son ; éteint = contourné ; rouge = en erreur.
                    let led_c = pos2(rr.left() + 42.0, cy);
                    let led_col = if faulted { LED_RED } else if nans > 0 { LED_AMBER } else { LED_GREEN };
                    if active || faulted {
                        p.circle_filled(led_c, 4.5, led_col);
                    } else {
                        p.circle_filled(led_c, 4.5, EDGE_STRONG);
                    }
                    let tag = Rect::from_min_size(pos2(rr.left() + 52.0, cy - 9.0), vec2(38.0, 18.0));
                    p.rect_stroke(tag, 3.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
                    p.text(tag.center(), Align2::CENTER_CENTER, code, FontId::monospace(10.0), INK_DIM.gamma_multiply(1.1));

                    let nf = FontId::new(if rh >= 34.0 { 15.0 } else { 13.5 }, strong());
                    let name_x = rr.left() + 100.0;
                    let name_w = (name_right - name_x - 10.0).max(60.0);
                    let name_col = if faulted { LED_RED } else if active { INK } else { INK_DIM };
                    let shown = fit(&p, &name, &nf, name_w);
                    let used = p.text(pos2(name_x, cy), Align2::LEFT_CENTER, shown, nf, name_col).width();
                    let sub = if faulted { "en erreur, contourné".to_string() } else if nans > 0 { "valeurs invalides contournées".to_string() } else { vendor.clone() };
                    let room = name_w - used - 10.0;
                    if room > 30.0 {
                        let sf = FontId::new(12.5, egui::FontFamily::Proportional);
                        p.text(pos2(name_x + used + 8.0, cy), Align2::LEFT_CENTER, fit(&p, &format!("· {sub}"), &sf, room), sf, if faulted { LED_RED } else { INK_DIM });
                    }

                    // Colonnes de droite (mêmes x que les en-têtes, décalés du montant).
                    for (t, x, cw) in &cols {
                        let x = *x;
                        match *t {
                            "Scènes" => {
                                let (txt, col) = self.scene_summary(uid, safe);
                                let sf = FontId::new(12.0, egui::FontFamily::Proportional);
                                p.text(pos2(x - cw, cy), Align2::LEFT_CENTER, fit(&p, &txt, &sf, *cw), sf, col);
                            }
                            "MIDI" => {
                                let t = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid)).map(short_trigger).unwrap_or_else(|| "—".into());
                                p.text(pos2(x - cw, cy), Align2::LEFT_CENTER, t, FontId::monospace(11.0), INK_DIM);
                            }
                            "Latence" => {
                                let t = if sr.is_none() { "—".to_string() } else { format!("{:.1} ms", lat).replace('.', ",") };
                                p.text(pos2(x, cy), Align2::RIGHT_CENTER, t, FontId::monospace(11.0), if lat >= 0.1 { INK } else { INK_DIM });
                            }
                            _ => {
                                let show = self.rack.engine.is_running() && active;
                                let br = Rect::from_min_size(pos2(x - cw, cy - 5.0), vec2(*cw, 4.0));
                                hbar_linear(&p, br, if show { pi } else { 0.0 });
                                let br2 = Rect::from_min_size(pos2(x - cw, cy + 1.0), vec2(*cw, 4.0));
                                hbar_linear(&p, br2, if show { po } else { 0.0 });
                            }
                        }
                    }

                    // Boutons : contourner / rallumer, interface.
                    let bh = (rh - 8.0).clamp(18.0, 26.0);
                    let b2 = Rect::from_min_size(pos2(rr.right() - 12.0 - 78.0, cy - bh / 2.0), vec2(78.0, bh));
                    let b1 = Rect::from_min_size(pos2(b2.left() - 8.0 - 82.0, cy - bh / 2.0), vec2(82.0, bh));
                    let byp_label = if faulted || nans > 0 { "Réessayer" } else if bypass { "Rallumer" } else { "Contourner" };
                    let r1 = small_button(ui, b1, egui::Id::unique(("byp", uid)), byp_label, None);
                    if r1.hint(if faulted { "Module en erreur : il est contourné pour protéger la sortie. Clic pour réessayer." } else if bypass { "Contourné (bypass) : clic pour le rallumer" } else { "Clic pour le contourner (bypass)" }).clicked() {
                        if faulted || nans > 0 {
                            actions.push(Action::ResetFault(i));
                        } else {
                            actions.push(Action::Bypass(k, i, !bypass));
                        }
                    }
                    if has_editor {
                        let r2 = small_button(ui, b2, egui::Id::unique(("ed", uid)), if editor_open { "Ouverte" } else { "Interface" }, editor_open.then_some(ACCENT_INK));
                        if r2.hint(if editor_open { "Fermer l'interface du plugin" } else { "Ouvrir l'interface du plugin" }).clicked() {
                            actions.push(Action::Editor(k, i));
                        }
                    }
                    // Le témoin se clique aussi.
                    let lresp = ui.interact(Rect::from_center_size(led_c, vec2(18.0, 18.0)), egui::Id::unique(("led", uid)), Sense::click());
                    if lresp.hint(if active { "Actif : clic pour le contourner" } else if !rack_on { "Rack éteint : toute la chaîne est contournée" } else { "Contourné : clic pour le rallumer" }).clicked() {
                        if faulted || nans > 0 {
                            actions.push(Action::ResetFault(i));
                        } else {
                            actions.push(Action::Bypass(k, i, !bypass));
                        }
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
            });
        });

        if n == 0 && !drag_lib {
            let p = ui.painter();
            let msg = "Rack vide : double-clique sur un plugin de la bibliothèque, ou glisse-le ici";
            let g = p.layout_no_wrap(msg.to_string(), FontId::new(14.0, egui::FontFamily::Proportional), INK);
            let c = pos2(body.center().x, body.top() + (total.min(body.height())) / 2.0);
            let br = Rect::from_center_size(c, g.size() + vec2(32.0, 20.0));
            p.rect_filled(br, 8.0, PANEL_BOTTOM);
            p.rect_stroke(br, 8.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
            p.galley(br.min + vec2(16.0, 10.0), g, INK);
        }

        // Dépôt d'un plugin de la bibliothèque n'importe où sur le rack : monté en bas de la chaîne.
        let drop = ui.interact(body, egui::Id::unique("rack_drop"), Sense::hover());
        if let Some(entry) = drop.dnd_release_payload::<ClassEntry>() {
            actions.push(Action::Add((*entry).clone()));
        }
    }

    /// Ce que les scènes font de ce plugin, en quelques mots.
    fn scene_summary(&self, uid: u64, safe: bool) -> (String, Color32) {
        if safe {
            return ("protégé · fixe".into(), ACCENT_INK);
        }
        let snaps = &self.rack.session.snapshots;
        if snaps.is_empty() {
            return ("pas de scène".into(), INK_FAINT);
        }
        let scopes: Vec<Option<Scope>> = snaps.iter().map(|s| s.entries.iter().find(|e| e.uid == uid).map(|e| e.scope)).collect();
        let all = |sc: Scope| scopes.iter().all(|x| *x == Some(sc));
        if all(Scope::Full) {
            ("réglages + bypass".into(), INK_DIM)
        } else if all(Scope::BypassOnly) {
            ("bypass seul".into(), INK_DIM)
        } else if scopes.iter().all(|x| matches!(x, None | Some(Scope::Ignore))) {
            ("pas touché".into(), INK_FAINT)
        } else {
            ("varie selon la scène".into(), INK_DIM)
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
        // Par défaut : la première unité du rack.
        let idx = self.unit_sel.and_then(|u| self.rack.plugins().iter().position(|p| p.uid == u)).or(if n > 0 { Some(0) } else { None });
        let p = ui.painter().clone();
        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        cap(&p, hr.left_center(), Align2::LEFT_CENTER, "Unité choisie");
        let Some(i) = idx else {
            ui.add_space(8.0);
            ui.label(RichText::new("Le rack est vide. Monte un plugin depuis la bibliothèque : double-clic, ou glisse-le sur le rack.").color(INK_DIM));
            return;
        };
        let rack_name = self.rack.session.racks[k].name.clone();
        let plug = &self.rack.plugins()[i];
        let uid = plug.uid;
        let name = plug.entry.name.clone();
        let vendor = plug.entry.vendor.clone();
        let (_, fam) = family(&plug.entry.sub_categories, &plug.entry.name);
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let faulted = plug.flags.faulted.load(Ordering::Relaxed);
        let has_editor = plug.has_editor();
        let editor_open = plug.editor.is_some();
        let lat = self.rack.engine.running.as_ref().map(|nn| plug.latency as f32 * 1000.0 / nn.sample_rate as f32);
        let (pi, po) = self.diag.plug.get(&uid).copied().unwrap_or((0.0, 0.0));
        let safe = self.rack.is_recall_safe(uid);
        let rack_on = self.rack.session.racks[k].on;

        ui.add_space(6.0);
        ui.label(RichText::new(format!("U{:02} · {rack_name}", i + 1)).font(FontId::monospace(12.0)).color(ACCENT_INK));
        ui.label(RichText::new(&name).font(FontId::new(24.0, strong())).color(INK));
        ui.label(RichText::new(format!("{} · VST3 · {fam}", if vendor.is_empty() { "Éditeur inconnu" } else { &vendor })).color(INK_DIM));
        ui.add_space(8.0);

        // Trois cases : latence, activité, état.
        let (gr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let cw = (gr.width() - 16.0) / 3.0;
        let state = if faulted { ("en erreur", LED_RED) } else if !rack_on { ("rack éteint", LED_AMBER) } else if bypass { ("contourné", INK_DIM) } else { ("actif", LED_GREEN) };
        for j in 0..3 {
            let br = Rect::from_min_size(pos2(gr.left() + j as f32 * (cw + 8.0), gr.top()), vec2(cw, 52.0));
            p.rect_stroke(br, 6.0, Stroke::new(1.0, PANEL_EDGE), egui::StrokeKind::Inside);
            let title = ["Latence", "Activité", "État"][j];
            p.text(br.left_top() + vec2(9.0, 9.0), Align2::LEFT_TOP, title.to_uppercase(), FontId::new(10.0, strong()), INK_DIM);
            match j {
                0 => {
                    let t = lat.map(|l| format!("{:.1} ms", l).replace('.', ",")).unwrap_or_else(|| "—".into());
                    p.text(br.left_bottom() + vec2(9.0, -10.0), Align2::LEFT_BOTTOM, t, FontId::monospace(15.0), INK);
                }
                1 => {
                    let show = self.rack.engine.is_running() && !bypass && rack_on;
                    hbar_linear(&p, Rect::from_min_size(br.left_bottom() + vec2(9.0, -22.0), vec2(cw - 18.0, 4.0)), if show { pi } else { 0.0 });
                    hbar_linear(&p, Rect::from_min_size(br.left_bottom() + vec2(9.0, -14.0), vec2(cw - 18.0, 4.0)), if show { po } else { 0.0 });
                }
                _ => {
                    p.text(br.left_bottom() + vec2(9.0, -10.0), Align2::LEFT_BOTTOM, state.0, FontId::new(14.5, strong()), state.1);
                }
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if has_editor && widgets::hw_button(ui, if editor_open { "Fermer l'interface" } else { "Ouvrir l'interface" }, (!editor_open).then_some(ACCENT)).clicked() {
                actions.push(Action::Editor(k, i));
            }
            let lbl = if faulted { "Réessayer" } else if bypass { "Rallumer" } else { "Contourner" };
            if widgets::hw_button(ui, lbl, None).clicked() {
                if faulted {
                    actions.push(Action::ResetFault(i));
                } else {
                    actions.push(Action::Bypass(k, i, !bypass));
                }
            }
        });

        // Ce que les scènes changent.
        ui.add_space(14.0);
        let (cr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        cap(&p, cr.left_center(), Align2::LEFT_CENTER, "Ce que les scènes changent");
        ui.add_space(4.0);
        let snaps: Vec<(String, Option<(bool, Scope)>)> = self.rack.session.snapshots.iter().map(|s| (s.name.clone(), s.entries.iter().find(|e| e.uid == uid).map(|e| (e.bypass, e.scope)))).collect();
        let all = |sc: Scope| !snaps.is_empty() && snaps.iter().all(|(_, e)| e.map(|x| x.1) == Some(sc));
        let current = if safe { 2 } else if all(Scope::Full) { 0 } else if all(Scope::BypassOnly) { 1 } else { 9 };
        let (sr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let weights = [0.42, 0.30, 0.28];
        let mut sx = sr.left();
        for (j, label) in ["Réglages + bypass", "Bypass seul", "Protégé"].into_iter().enumerate() {
            let sw = sr.width() * weights[j];
            let br = Rect::from_min_size(pos2(sx, sr.top()), vec2(sw, 30.0));
            sx += sw;
            let resp = ui.interact(br, egui::Id::unique(("scope", j, uid)), Sense::click());
            let on = current == j;
            let rad = match j {
                0 => egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 },
                2 => egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 },
                _ => egui::CornerRadius::ZERO,
            };
            p.rect_filled(br, rad, if on { ACCENT } else if resp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
            let lf = FontId::new(12.0, if on { strong() } else { egui::FontFamily::Proportional });
            p.text(br.center(), Align2::CENTER_CENTER, fit(&p, label, &lf, sw - 6.0), lf, if on { Color32::WHITE } else { INK_DIM });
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
        p.rect_stroke(sr, 6.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
        if current == 9 && !snaps.is_empty() {
            ui.label(RichText::new("Varie selon la scène (réglé scène par scène dans « Modifier »).").size(12.0).color(INK_DIM));
        }
        ui.add_space(4.0);
        let active_scene = self.rack.session.active_snapshot;
        if snaps.is_empty() {
            ui.label(RichText::new("Pas encore de scène : règle ton rack, puis « Capturer une scène » en bas.").size(12.5).color(INK_DIM));
        }
        let list_h = (ui.available_height() - 130.0).max(60.0);
        egui::ScrollArea::vertical().id_salt("insp_scenes").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (s, (sname, e)) in snaps.iter().enumerate() {
                let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                let pp = ui.painter();
                let cur = active_scene == Some(s);
                if cur {
                    pp.rect_filled(rr, 4.0, SELECT_BG);
                } else if resp.hovered() {
                    pp.rect_filled(rr, 4.0, PANEL_BOTTOM);
                }
                pp.line_segment([rr.left_bottom(), rr.right_bottom()], Stroke::new(1.0, Color32::from_rgb(0x1F, 0x1F, 0x23)));
                pp.text(pos2(rr.left() + 4.0, rr.center().y), Align2::LEFT_CENTER, (s + 1).to_string(), FontId::monospace(11.0), INK_DIM);
                let (txt, lit) = match (safe, e) {
                    (true, _) => ("protégé", false),
                    (_, None) => ("absent", false),
                    (_, Some((_, Scope::Ignore))) => ("pas touché", false),
                    (_, Some((true, _))) => ("contourné", false),
                    (_, Some((false, Scope::BypassOnly))) => ("allumé", true),
                    (_, Some((false, _))) => ("allumé", true),
                };
                let st_w = 86.0;
                let nf = FontId::new(13.0, if cur { strong() } else { egui::FontFamily::Proportional });
                pp.text(pos2(rr.left() + 26.0, rr.center().y), Align2::LEFT_CENTER, fit(pp, sname, &nf, rr.width() - 26.0 - st_w - 18.0), nf, INK);
                pp.circle_filled(pos2(rr.right() - st_w - 8.0, rr.center().y), 4.0, if lit { LED_GREEN } else { EDGE_STRONG });
                let extra = if !safe && matches!(e, Some((_, Scope::BypassOnly))) { " ·b" } else { "" };
                pp.text(pos2(rr.right() - st_w, rr.center().y), Align2::LEFT_CENTER, format!("{txt}{extra}"), FontId::new(12.0, egui::FontFamily::Proportional), INK_DIM);
                if resp.hint(format!("Scène {} « {sname} » : {txt} · clic : modifier la scène", s + 1)).clicked() {
                    actions.push(Action::EditScene(s));
                }
            }
        });

        // Commande MIDI.
        ui.add_space(12.0);
        let (mr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        cap(&p, mr.left_center(), Align2::LEFT_CENTER, "Commande MIDI");
        ui.add_space(4.0);
        let learning = self.learning == Some(Target::Bypass(uid));
        let trig = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::hw_button(ui, "Apprendre", learning.then_some(LAMP)).hint("Associe une note ou un CC au contournement de ce plugin").clicked() {
                    actions.push(Action::Learn(Target::Bypass(uid)));
                }
                let t = if learning { "Appuie sur la touche MIDI…".to_string() } else { trig.map(|t| format!("{} › contourner", t.label())).unwrap_or_else(|| "Aucune".into()) };
                let (lr, lresp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 30.0), Sense::hover());
                let pp = ui.painter();
                let f = FontId::monospace(12.0);
                pp.text(lr.left_center(), Align2::LEFT_CENTER, fit(pp, &t, &f, lr.width()), f, if learning { LAMP } else if trig.is_some() { INK } else { INK_DIM });
                lresp.hint(t);
            });
        });

        // En bas : déplacer, retirer.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.horizontal(|ui| {
                if self.confirm_remove == Some(i) {
                    if widgets::hw_button(ui, "Retirer", Some(LED_RED)).clicked() {
                        actions.push(Action::Remove(i));
                        self.confirm_remove = None;
                        self.unit_sel = None;
                    }
                    if widgets::hw_button(ui, "Annuler", None).clicked() {
                        self.confirm_remove = None;
                    }
                    ui.label(RichText::new("Ses réglages seront perdus.").size(12.5).color(INK_DIM));
                } else {
                    if ui.button(RichText::new("Retirer du rack").color(RED_INK)).clicked() {
                        self.confirm_remove = Some(i);
                    }
                }
            });
            if self.confirm_remove != Some(i) {
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("Monter")).clicked() {
                        actions.push(Action::Move(i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("Descendre")).clicked() {
                        actions.push(Action::Move(i, i + 1));
                    }
                });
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
