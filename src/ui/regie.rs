//! Direction « Régie » : barre des pages à gauche (F1 à F5), barre du haut avec le rack
//! choisi, la scène et le GO, et page Rack rangée comme
//! une vraie baie : la liste des racks et la bibliothèque à gauche, le rack en unités
//! (12 ou 24 U) au centre, l'unité choisie à droite.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Painter, Pos2, Rect, RichText, Sense, Stroke};

use super::racks::fit;
use super::{Action, App, View};
use crate::control::{self, Target, Trigger};
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::Hint;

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

pub(super) fn family_rank(code: &str) -> usize {
    FAMILY_ORDER.iter().position(|c| *c == code).unwrap_or(FAMILY_ORDER.len())
}

/// Commande MIDI en abrégé pour une colonne étroite : « N38 c10 », « CC20 c1 ».
pub(super) fn short_trigger(t: Trigger) -> String {
    match t {
        Trigger::Note { ch, note } => format!("N{note} c{}", ch + 1),
        Trigger::Cc { ch, cc } => format!("CC{cc} c{}", ch + 1),
        Trigger::Key(c) => format!("touche {c}"),
    }
}

// ---------------------------------------------------------------------------
// Petits dessins
// ---------------------------------------------------------------------------

/// Petite flèche vers le bas (liste déroulante), dessinée : la police n'a pas le glyphe.
fn caret(p: &Painter, c: Pos2, color: Color32) {
    p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)], color, Stroke::NONE));
}

impl App {
    // -----------------------------------------------------------------------
    // Barre du haut
    // -----------------------------------------------------------------------
    /// F1 à F5 : les pages.
    pub(super) fn page_keys(&mut self, ctx: &egui::Context) {
        let keys = ctx.input_mut(|i| {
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
    }

    pub(super) fn regie_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {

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
        caret(p, pos2(r.right() - 16.0, r.center().y), INK_DIM);
        let resp = resp.hint("Le rack choisi : c'est lui que montrent les pages Rack et Routing · clic : en choisir un autre (Ctrl+Tab)");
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
                    (View::Routing, "Routing", "F4", "Qui entre où, qui sort où, sortie Windows, alignement"),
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

    /// Menu d'une unité (clic droit).
    /// `at` : sa place parmi les `n` de la chaîne affichée, introuvables compris.
    pub(super) fn unit_menu(&mut self, ui: &mut egui::Ui, k: usize, i: usize, at: usize, n: usize, actions: &mut Vec<Action>) {
        let Some(plug) = self.rack.chains.get(k).and_then(|c| c.plugins.get(i)) else {
            ui.close();
            return;
        };
        let uid = plug.uid;
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let has_editor = plug.has_editor();
        let safe = self.rack.is_recall_safe(uid);
        if ui.button(if bypass { "Rallumer" } else { "Bypass" }).clicked() {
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
        self.unit_move_menu(ui, k, uid, at, n, actions);
    }

    /// Menu d'un plugin introuvable : sa place, et le retirer.
    pub(super) fn unit_move_menu(&mut self, ui: &mut egui::Ui, k: usize, uid: u64, at: usize, n: usize, actions: &mut Vec<Action>) {
        if ui.add_enabled(at > 0, egui::Button::new("Monter")).clicked() {
            actions.push(Action::MoveTo(k, uid, at - 1));
            ui.close();
        }
        if ui.add_enabled(at + 1 < n, egui::Button::new("Descendre")).clicked() {
            actions.push(Action::MoveTo(k, uid, at + 1));
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new("Retirer du rack…").color(LED_RED)).clicked() {
            self.confirm_remove = Some((self.rack.chains[k].id, uid));
            ui.close();
        }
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
