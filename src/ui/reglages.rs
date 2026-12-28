//! Page Réglages façon UA (planche 14 validée le 21/12) : la carte son à gauche ; à droite
//! l'affichage (le haut de la Console), les plugins, le renvoi vers la page MIDI et le diagnostic.
//! Mêmes réglages et mêmes mots que l'ancienne fenêtre « Réglages audio ».

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, UiBuilder};

use super::baie::{dark_button, regular, section, SEC_INK};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::routage::{menu_row, para};
use super::ua::{self, caps, hex, Label};
use super::{Action, App, View};
use crate::session::{config_dir, ConsoleTop};
use crate::ui::theme::strong;
use crate::ui::widgets::{Hint, MeterState};

const GAP: f32 = 12.0;
const SOFT: Color32 = hex(0xC9CBCF);
const SUB: Color32 = hex(0x9A9DA3);
/// En dessous, la page défile.
const MIN_H: f32 = 880.0;
/// Hauteur la plus petite de la carte Diagnostic (avec quelques lignes du journal).
const DIAG_MIN_H: f32 = 250.0;
const LABEL_W: f32 = 170.0;
const FIELD_H: f32 = 34.0;

/// « 48 000 Hz », ou « Auto ».
pub(super) fn hz_text(sr: u32) -> String {
    if sr == 0 {
        return "Auto (celle du périphérique)".into();
    }
    if sr >= 1000 {
        format!("{} {:03} Hz", sr / 1000, sr % 1000)
    } else {
        format!("{sr} Hz")
    }
}

/// « 128 échantillons (2,7 ms) », ou « Auto ».
pub(super) fn buffer_text(b: u32, sr: u32) -> String {
    if b == 0 {
        "Auto (pilote)".to_string()
    } else {
        format!("{b} échantillons ({:.1} ms)", b as f32 * 1000.0 / if sr == 0 { 48_000 } else { sr } as f32).replace('.', ",")
    }
}

/// Liste déroulante : un puits avec la valeur et une flèche.
fn dropdown(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    ua::well(p, r, false);
    if resp.hovered() {
        p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(50)), egui::StrokeKind::Inside);
    }
    let f = FontId::new(15.0, strong());
    p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, fit(p, text, &f, r.width() - 40.0), f, ua::LCD);
    ua::caret(p, pos2(r.right() - 14.0, r.center().y), SEC_INK);
    resp
}

/// Fond d'une carte et son titre ; rend le haut du contenu.
pub(super) fn card(p: &Painter, r: Rect, title: &str, right: &str, pad_top: f32) -> f32 {
    ua::dark_panel(p, r);
    let ty = r.top() + pad_top + 12.0;
    let t = p.text(pos2(r.left() + 18.0, ty), Align2::LEFT_CENTER, title, FontId::new(20.0, strong()), LIT);
    if !right.is_empty() {
        let f = regular(13.0);
        let w = r.right() - 18.0 - t.right() - 20.0;
        p.text(pos2(r.right() - 18.0, ty + 2.0), Align2::RIGHT_CENTER, fit(p, right, &f, w), f, SEC_INK);
    }
    r.top() + pad_top + 24.0 + 14.0
}

/// Case à cocher verte et sa phrase.
fn check_row(ui: &mut egui::Ui, r: Rect, id: egui::Id, on: bool, text: &str) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, text));
    let p = ui.painter();
    let b = Rect::from_min_size(pos2(r.left(), r.center().y - 10.0), vec2(20.0, 20.0));
    if on {
        p.rect_filled(b.expand(2.0), 6.0, ua::GREEN.gamma_multiply(0.18));
        ua::vgrad_rounded(p, b, hex(0x3BE771), hex(0x1FB84E));
        let c = b.center();
        p.line_segment([c + vec2(-5.0, 0.0), c + vec2(-1.5, 4.0)], Stroke::new(2.4, hex(0x04140A)));
        p.line_segment([c + vec2(-1.5, 4.0), c + vec2(5.5, -4.5)], Stroke::new(2.4, hex(0x04140A)));
    } else {
        p.rect_filled(b, 4.0, ua::WELL_BG);
        p.rect_stroke(b, 4.0, Stroke::new(1.5, hex(0x6C7076)), egui::StrokeKind::Inside);
    }
    if resp.hovered() {
        p.rect_stroke(b.expand(1.0), 5.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Outside);
    }
    let f = regular(14.0);
    p.text(pos2(b.right() + 10.0, r.center().y), Align2::LEFT_CENTER, fit(p, text, &f, r.right() - b.right() - 10.0), f, ua::INK_D);
    resp
}

/// Petite console dessinée, pour choisir le haut de la Console.
fn mini_console(p: &Painter, r: Rect, kind: ConsoleTop) {
    p.rect_filled(r.expand(1.0), 5.0, Color32::BLACK);
    let mut body = r;
    if kind != ConsoleTop::Rien {
        let top = Rect::from_min_size(r.min, vec2(r.width(), 16.0));
        p.rect_filled(top, 0.0, ua::BAR_BG);
        let inner = top.shrink(3.0);
        match kind {
            ConsoleTop::Scenes => {
                let gw = 20.0;
                let cw = (inner.width() - gw - 4.0 * 3.0) / 4.0;
                let fills = [hex(0x232528), hex(0x3A3410), hex(0x2E3034), hex(0x2E3034)];
                for (j, f) in fills.into_iter().enumerate() {
                    let c = Rect::from_min_size(pos2(inner.left() + j as f32 * (cw + 3.0), inner.top()), vec2(cw, inner.height()));
                    p.rect_filled(c, 1.0, f);
                    if j == 1 {
                        p.rect_stroke(c, 1.0, Stroke::new(1.0, ua::YELLOW), egui::StrokeKind::Inside);
                    }
                }
                p.rect_filled(Rect::from_min_max(pos2(inner.right() - gw, inner.top()), inner.max), 1.0, ua::GREEN);
            }
            _ => {
                let mw = 56.0;
                let cols = [ua::RED, ua::YELLOW, ua::RED, hex(0x7C8086), ua::BAR_BG];
                let cw = (inner.width() - mw) / cols.len() as f32;
                for (j, c) in cols.into_iter().enumerate() {
                    let x = inner.left() + j as f32 * cw;
                    p.rect_filled(Rect::from_min_size(pos2(x, inner.top() + 1.0), vec2(cw * 0.6, 2.0)), 0.0, hex(0x6F737A));
                    p.rect_filled(Rect::from_min_size(pos2(x, inner.top() + 5.0), vec2(cw * 0.4, 3.0)), 0.0, c);
                }
                p.rect_filled(Rect::from_center_size(pos2(inner.right() - mw / 2.0, inner.center().y), vec2(30.0, 5.0)), 0.0, ua::YELLOW);
            }
        }
        body.min.y = top.bottom();
    }
    // Cinq tranches en argent, deux sorties, le maître.
    let mw = 26.0;
    let ow = 16.0;
    let sw = (body.width() - mw - 2.0 * ow) / 5.0;
    let colors = [ua::CYAN, ua::MAGENTA, ua::YELLOW, ua::GREEN, hex(0x2F6BFF)];
    for (j, c) in colors.into_iter().enumerate() {
        let s = Rect::from_min_size(pos2(body.left() + j as f32 * sw, body.top()), vec2(sw, body.height()));
        p.rect_filled(s, 0.0, hex(0xC4C7CB));
        p.line_segment([s.right_top(), s.right_bottom()], Stroke::new(1.0, hex(0x8A8D92)));
        p.rect_filled(Rect::from_min_size(s.min, vec2(sw, 3.0)), 0.0, c);
        let fh = (body.height() * 0.45).min(34.0);
        p.rect_filled(Rect::from_min_size(pos2(s.center().x - 1.5, s.bottom() - 6.0 - fh), vec2(3.0, fh)), 1.0, hex(0x0D0E0F));
    }
    for j in 0..2 {
        let o = Rect::from_min_size(pos2(body.left() + 5.0 * sw + j as f32 * ow, body.top()), vec2(ow, body.height()));
        p.rect_filled(o, 0.0, hex(0x2E3034));
        p.line_segment([o.right_top(), o.right_bottom()], Stroke::new(1.0, hex(0x111111)));
    }
    p.rect_filled(Rect::from_min_max(pos2(body.right() - mw, body.top()), body.max), 0.0, hex(0x1C1D20));
}

/// Un vumètre par canal de la carte, avec son numéro. `empty` : le texte s'il n'y a rien à montrer.
fn channel_well(p: &Painter, well: Rect, states: &[MeterState], empty: &str, running: bool) {
    ua::well(p, well, false);
    if !running || states.is_empty() {
        p.text(well.center(), Align2::CENTER_CENTER, empty, regular(13.0), SEC_INK);
        return;
    }
    let inner = well.shrink2(vec2(14.0, 12.0));
    let slot = (inner.width() / states.len() as f32).min(28.0);
    let bw = (slot * 0.5).clamp(3.0, 14.0);
    let small = slot < 22.0;
    let num_h = if small { 14.0 } else { 18.0 };
    // Beaucoup de canaux : un numéro sur deux, sur quatre… pour rester lisible.
    let step = [1, 2, 4, 8].into_iter().find(|s| slot * *s as f32 >= 16.0).unwrap_or(16);
    for (c, m) in states.iter().enumerate() {
        let cx = inner.left() + slot * (c as f32 + 0.5);
        let bar = Rect::from_min_max(pos2(cx - bw / 2.0, inner.top()), pos2(cx + bw / 2.0, inner.bottom() - num_h - 4.0));
        ua::vmeter(p, bar, m.bar());
        if c % step == 0 {
            // Le numéro suit le trait de crête : il ne clignote pas entre deux syllabes.
            let ink = if m.hold > -50.0 { LIT } else { SEC_INK };
            p.text(pos2(cx, inner.bottom() - num_h / 2.0), Align2::CENTER_CENTER, (c + 1).to_string(), FontId::new(if small { 10.0 } else { 13.0 }, strong()), ink);
        }
    }
}

impl App {
    /// Ouvre la page Réglages en repartant des réglages audio en cours.
    pub(super) fn open_settings(&mut self) {
        if self.view != View::Settings {
            self.draft = self.rack.session.audio.clone();
        }
        self.view = View::Settings;
    }

    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.devices_host != self.draft.host {
            self.refresh_devices();
        }
        let area = ui.max_rect();
        // Hauteur voulue par la colonne de droite à l'image précédente (le journal garde sa place).
        let need_id = egui::Id::unique("reg_need_h");
        let need = ui.ctx().data(|d| d.get_temp::<f32>(need_id)).unwrap_or(0.0);
        let h = area.height().max(MIN_H).max(need).floor();
        // Le menu reste en place ; seul le contenu défile quand la fenêtre est basse.
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Pages);
        let content = Rect::from_min_max(pos2(nav.right(), area.top()), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
            egui::ScrollArea::vertical().id_salt("reg_v").auto_shrink([false, false]).show(ui, |ui| {
                let (full, _) = ui.allocate_exact_size(vec2(content.width(), h), Sense::hover());
                let rest = full.shrink(GAP);
                let p = ui.painter().clone();
                let t = p.text(pos2(rest.left() + 2.0, rest.top() + 20.0), Align2::LEFT_CENTER, "Réglages", FontId::new(26.0, strong()), LIT);
                let f = regular(14.0);
                p.text(
                    pos2(t.right() + 16.0, rest.top() + 22.0),
                    Align2::LEFT_CENTER,
                    fit(&p, "La carte son, l'affichage, les plugins et l'aide en cas de souci", &f, rest.right() - t.right() - 18.0),
                    f,
                    SEC_INK,
                );
                let body = Rect::from_min_max(pos2(rest.left(), rest.top() + 34.0 + GAP), rest.max);
                let lw = ((body.width() - GAP) * 0.5).clamp(460.0, 640.0);
                let left = Rect::from_min_size(body.min, vec2(lw, body.height()));
                let right = Rect::from_min_max(pos2(left.right() + GAP, body.top()), body.max);
                // Bas de la fenêtre quand la page n'est pas défilée : les deux rangées de vumètres y tiennent si possible.
                let fold = full.top() + area.height() - GAP;
                let left_need = self.audio_card(ui, left, fold, actions);
                let mut y = right.top();
                y += self.display_card(ui, right.left(), y, right.width(), actions) + GAP;
                y += self.plugins_card(ui, right.left(), y, right.width(), actions) + GAP;
                y += self.midi_card(ui, right.left(), y, right.width()) + GAP;
                ui.ctx().data_mut(|d| d.insert_temp(need_id, (y + DIAG_MIN_H).max(left_need) + GAP - full.top()));
                self.diag_card(ui, Rect::from_min_max(pos2(right.left(), y), right.max));
            });
        });
    }

    // -----------------------------------------------------------------------
    // Carte son
    // -----------------------------------------------------------------------
    /// Renvoie le bas voulu de la carte, pour que les vumètres gardent une hauteur lisible.
    fn audio_card(&mut self, ui: &mut egui::Ui, r: Rect, fold: f32, actions: &mut Vec<Action>) -> f32 {
        let p = ui.painter().clone();
        let running = self.rack.engine.running.as_ref().map(|n| (n.out_device.clone(), n.sample_rate, n.buffer));
        let head = running.as_ref().map(|r| r.0.clone()).or_else(|| self.draft.output.clone()).unwrap_or_default();
        let mut y = card(&p, r, "Carte son", &head, 16.0);
        let x0 = r.left() + 18.0;
        let x1 = r.right() - 18.0;
        let w = x1 - x0;

        // État de l'audio.
        let sr = Rect::from_min_size(pos2(x0, y), vec2(w, 62.0));
        let error = if running.is_none() { self.rack.engine.error.lock().clone() } else { None };
        let (tint, title, sub) = match &running {
            Some((_, rate, buf)) => {
                let b = match buf {
                    cpal::BufferSize::Fixed(b) => buffer_text(*b, *rate),
                    cpal::BufferSize::Default => "tampon du pilote".to_string(),
                };
                (Some(ua::GREEN), "Audio en marche", format!("{} · {b}", hz_text(*rate)))
            }
            None => match &error {
                Some(e) => (Some(ua::RED), "Audio arrêté", e.clone()),
                None => (None, "Audio arrêté", "Choisis le pilote et la sortie, puis Appliquer et démarrer".to_string()),
            },
        };
        match tint {
            Some(c) => {
                p.rect_filled(sr, 5.0, c.gamma_multiply(0.08));
                p.rect_stroke(sr, 5.0, Stroke::new(1.0, c.gamma_multiply(0.4)), egui::StrokeKind::Inside);
            }
            None => {
                p.rect_filled(sr, 5.0, hex(0x232528));
                p.rect_stroke(sr, 5.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
            }
        }
        ua::led(&p, pos2(sr.left() + 20.0, sr.center().y), 6.0, if running.is_some() { ua::GREEN } else { ua::RED }, true);
        let label = if running.is_some() { "ARRÊTER L'AUDIO" } else { "DÉMARRER L'AUDIO" };
        let bw = p.layout_no_wrap(label.into(), caps(12.0), LIT_INK).size().x + 40.0;
        let br = Rect::from_min_size(pos2(sr.right() - 14.0 - bw, sr.center().y - 17.0), vec2(bw, 34.0));
        let tx = sr.left() + 38.0;
        let tw = br.left() - 14.0 - tx;
        p.text(pos2(tx, sr.center().y - 10.0), Align2::LEFT_CENTER, title, FontId::new(16.0, strong()), LIT);
        let sf = regular(13.0);
        p.text(pos2(tx, sr.center().y + 11.0), Align2::LEFT_CENTER, fit(&p, &sub, &sf, tw), sf, if error.is_some() { ua::RED_INK } else { SUB });
        if let Some(e) = &error {
            ui.interact(Rect::from_min_max(sr.min, pos2(br.left(), sr.bottom())), egui::Id::unique("reg_err"), Sense::hover()).hint(e.clone());
        }
        let bresp = dark_button(ui, br, egui::Id::unique("reg_run"), label, true, 12.0);
        if running.is_some() {
            if bresp.hint("Arrêter le son (Rack Live ne redémarrera pas tout seul)").clicked() {
                self.draft.autostart = false;
                actions.push(Action::StopAudio);
            }
        } else if bresp.hint("Démarrer l'audio avec les réglages enregistrés").clicked() {
            self.rack.session.audio.autostart = true;
            self.draft.autostart = true;
            actions.push(Action::StartAudio);
        }
        y = sr.bottom() + 14.0;

        let fx = x0 + LABEL_W + 14.0;
        let fw = x1 - fx;
        let kf = regular(14.0);
        let field = |y: f32| Rect::from_min_size(pos2(fx, y), vec2(fw, FIELD_H));
        let hint_below = |p: &Painter, y: f32, text: &str| -> f32 {
            let g = para(p, text, 12.0, SEC_INK, fw);
            let h = g.size().y;
            p.galley(pos2(fx, y + FIELD_H + 8.0), g, SEC_INK);
            FIELD_H + 8.0 + h + 14.0
        };

        // Pilote.
        p.text(pos2(x0, y + FIELD_H / 2.0), Align2::LEFT_CENTER, "Pilote", kf.clone(), SOFT);
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_host"), &self.draft.host.clone());
        let before = self.draft.host.clone();
        let hosts = self.hosts.clone();
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            for h in &hosts {
                if menu_row(ui, h, if h.eq_ignore_ascii_case("asio") { "latence minimale" } else { "" }) {
                    self.draft.host = h.clone();
                }
            }
        });
        if self.draft.host != before {
            // Les périphériques d'un pilote n'existent pas dans un autre :
            // on repart des périphériques par défaut du nouveau pilote.
            self.draft.output = None;
            self.draft.input = Some(String::new());
        }
        // ASIO n'existe pas sur Mac.
        y += if cfg!(target_os = "macos") {
            FIELD_H + 14.0
        } else {
            hint_below(&p, y, "ASIO : latence minimale ; la fréquence et le tampon du pilote passent en priorité (règle-les aussi dans le panneau de ta carte)")
        };

        let (ins, outs) = self.devices.clone();
        let asio = self.draft.host.eq_ignore_ascii_case("asio");

        // Sortie.
        p.text(pos2(x0, y + FIELD_H / 2.0), Align2::LEFT_CENTER, "Sortie", kf.clone(), SOFT);
        let shown = self.draft.output.clone().unwrap_or_else(|| if asio { "Choisir…".into() } else { "Par défaut".into() });
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_out"), &shown);
        let resp = if asio { resp.hint("Le pilote ASIO de ta carte : il sert aussi pour les entrées") } else { resp };
        let mut pick_out: Option<Option<String>> = None;
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                if menu_row(ui, "Par défaut", "") {
                    pick_out = Some(None);
                }
                for d in &outs {
                    if menu_row(ui, &d.name, &format!("{} can.", d.channels)) {
                        pick_out = Some(Some(d.name.clone()));
                    }
                }
            });
        });
        if let Some(o) = pick_out {
            self.draft.output = o;
        }
        y += FIELD_H + 14.0;

        // Entrée.
        p.text(pos2(x0, y + FIELD_H / 2.0), Align2::LEFT_CENTER, "Entrée", kf.clone(), SOFT);
        let mut pick_in: Option<Option<String>> = None;
        if asio {
            // Un seul pilote ASIO à la fois : l'entrée vient forcément du même pilote.
            let out = self.draft.output.clone();
            let n_in = out.as_ref().and_then(|o| ins.iter().find(|d| &d.name == o)).map(|d| d.channels);
            let with = match (&out, n_in) {
                (Some(o), Some(n)) => format!("{o} ({n} can.)"),
                (Some(o), None) => o.clone(),
                (None, _) => "Entrées du pilote ASIO".to_string(),
            };
            let shown = if self.draft.input.is_some() { with.clone() } else { "Aucune".to_string() };
            let resp = dropdown(ui, field(y), egui::Id::unique("reg_in"), &shown);
            egui::Popup::menu(&resp).width(fw).show(|ui| {
                if menu_row(ui, &with, "") {
                    pick_in = Some(Some(String::new()));
                }
                if menu_row(ui, "Aucune", "sorties seulement") {
                    pick_in = Some(None);
                }
            });
            if let Some(i) = pick_in.take() {
                self.draft.input = i;
            }
            y += hint_below(&p, y, "Utiliser les entrées du pilote ASIO choisi en sortie");
        } else {
            let shown = match self.draft.input.as_deref() {
                None => "Aucune".to_string(),
                Some("") => "Par défaut".to_string(),
                Some(n) => n.to_string(),
            };
            let resp = dropdown(ui, field(y), egui::Id::unique("reg_in"), &shown);
            egui::Popup::menu(&resp).width(fw).show(|ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if menu_row(ui, "Aucune", "") {
                        pick_in = Some(None);
                    }
                    if menu_row(ui, "Par défaut", "") {
                        pick_in = Some(Some(String::new()));
                    }
                    for d in &ins {
                        if menu_row(ui, &d.name, &format!("{} can.", d.channels)) {
                            pick_in = Some(Some(d.name.clone()));
                        }
                    }
                });
            });
            if let Some(i) = pick_in {
                self.draft.input = i;
            }
            y += FIELD_H + 14.0;
        }

        // Fréquence.
        p.text(pos2(x0, y + FIELD_H / 2.0), Align2::LEFT_CENTER, "Fréquence", kf.clone(), SOFT);
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_sr"), &hz_text(self.draft.sample_rate));
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            for sr in [0, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 32_000] {
                if menu_row(ui, &hz_text(sr), "") {
                    self.draft.sample_rate = sr;
                }
            }
        });
        y += FIELD_H + 14.0;

        // Tampon.
        p.text(pos2(x0, y + FIELD_H / 2.0), Align2::LEFT_CENTER, "Tampon", kf, SOFT);
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_buf"), &buffer_text(self.draft.buffer, self.draft.sample_rate));
        let resp = resp.hint("Plus petit : moins de retard, mais plus de risque de coupures");
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            for b in [0, 32, 64, 128, 256, 512, 1024, 2048] {
                if menu_row(ui, &buffer_text(b, self.draft.sample_rate), "") {
                    self.draft.buffer = b;
                }
            }
        });
        y += FIELD_H + 14.0;

        // Démarrage automatique.
        let cr = Rect::from_min_size(pos2(x0, y), vec2(w, 22.0));
        if check_row(ui, cr, egui::Id::unique("reg_auto"), self.draft.autostart, "Démarrer l'audio automatiquement (et relancer après une coupure)").clicked() {
            self.draft.autostart = !self.draft.autostart;
        }
        y += 22.0 + 14.0;

        // Appliquer, actualiser.
        let a = Rect::from_min_size(pos2(x0, y), vec2(210.0_f32.min(w * 0.45), 36.0));
        if ua::button(ui, a, egui::Id::unique("reg_apply"), Label::Text("APPLIQUER ET DÉMARRER"), Some(LIT), LIT_INK, true, 12.0)
            .hint("Enregistrer ces réglages et (re)démarrer l'audio")
            .clicked()
        {
            actions.push(Action::ApplySettings(self.draft.clone()));
        }
        let b = Rect::from_min_max(pos2(a.right() + 10.0, y), pos2((a.right() + 10.0 + 250.0).min(x1), y + 36.0));
        if dark_button(ui, b, egui::Id::unique("reg_refresh"), "ACTUALISER LES PÉRIPHÉRIQUES", true, 12.0)
            .hint("Relire les cartes son branchées")
            .clicked()
        {
            self.refresh_devices();
        }
        y += 36.0;
        if cfg!(windows) && !asio && !self.hosts.iter().any(|h| h.eq_ignore_ascii_case("asio")) {
            p.text(pos2(x0, y + 14.0), Align2::LEFT_CENTER, "Pilote ASIO non inclus dans cet exécutable.", regular(12.0), SEC_INK);
            y += 20.0;
        }
        y += 14.0;
        p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, hex(0x3A3D42)));
        y += 14.0;

        // Signal reçu par canal.
        section(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 18.0)), "SIGNAL REÇU PAR CANAL", "");
        let rf = FontId::new(12.0, strong());
        p.text(pos2(x1 - 2.0, y + 9.0), Align2::RIGHT_CENTER, fit(&p, "Parle ou joue pour repérer le canal de ton micro", &rf, w * 0.55), rf, SEC_INK);
        y += 18.0 + 10.0;
        let note = para(&p, "Les canaux de chaque rack se choisissent dans la page Routing.", 13.0, SEC_INK, w);
        // Deux puits de même hauteur : les entrées, puis les sorties.
        const BETWEEN: f32 = 16.0 + 18.0 + 10.0;
        const WELL_MIN: f32 = 110.0;
        let foot = 14.0 + note.size().y + 16.0;
        let wh = ((r.bottom().min(fold) - foot - BETWEEN - y) / 2.0).clamp(WELL_MIN, 170.0);
        let stopped = "Démarre l'audio pour voir le signal de chaque canal";
        let well = Rect::from_min_size(pos2(x0, y), vec2(w, wh));
        channel_well(&p, well, &self.card_in, if running.is_some() { "Aucune entrée ouverte : choisis-en une ci-dessus" } else { stopped }, running.is_some());

        let hy = well.bottom() + 16.0;
        section(&p, Rect::from_min_size(pos2(x0, hy), vec2(w, 18.0)), "SIGNAL ENVOYÉ PAR CANAL", "");
        let rf = FontId::new(12.0, strong());
        p.text(pos2(x1 - 2.0, hy + 9.0), Align2::RIGHT_CENTER, fit(&p, "Sorties de la carte, après les volumes", &rf, w * 0.55), rf, SEC_INK);
        let well2 = well.translate(vec2(0.0, wh + BETWEEN));
        channel_well(&p, well2, &self.card_out, stopped, running.is_some());
        p.galley(pos2(x0, well2.bottom() + 14.0), note, SEC_INK);
        y + 2.0 * WELL_MIN + BETWEEN + foot
    }

    // -----------------------------------------------------------------------
    // Affichage : le haut de la Console
    // -----------------------------------------------------------------------
    fn display_card(&mut self, ui: &mut egui::Ui, x: f32, y: f32, w: f32, actions: &mut Vec<Action>) -> f32 {
        let p = ui.painter().clone();
        let choices = [
            (ConsoleTop::Scenes, "Scènes", "Le conducteur : passée, en cours, suivante. Un clic pour sauter, GO à droite.", "Le conducteur des scènes en haut de la Console ; la scène et GO quittent le maître"),
            (ConsoleTop::Etat, "État", "Au-dessus de chaque rack : CPU, retard ajouté, alertes. L'heure et la durée du concert.", "La bande d'état en haut de la Console (choix de départ)"),
            (ConsoleTop::Rien, "Rien", "Les faders prennent toute la hauteur.", "Rien en haut de la Console : les faders sont plus grands"),
        ];
        let tw = (w - 36.0 - 2.0 * 12.0) / 3.0;
        let subs: Vec<_> = choices.iter().map(|c| para(&p, c.2, 12.0, SUB, tw - 24.0)).collect();
        let sub_h = subs.iter().map(|g| g.size().y).fold(0.0, f32::max);
        let th = 12.0 + 92.0 + 10.0 + 18.0 + 10.0 + sub_h + 12.0;
        let n_racks = self.rack.chains.len();
        let n_used = (0..n_racks).filter(|k| !self.rack.is_empty_rack(*k)).count();
        let note_txt = if n_racks <= 1 {
            "Il faut garder au moins un rack."
        } else if n_used == n_racks {
            "Tous les racks servent : choisis lequel retirer dans la Console."
        } else {
            "« − » et les raccourcis ne retirent que des racks vides, jamais un rack qui sert."
        };
        let note = para(&p, note_txt, 12.0, SUB, w - 36.0);
        let racks_h = 22.0 + 16.0 + 10.0 + 34.0 + 10.0 + note.size().y;
        let h = 16.0 + 24.0 + 14.0 + 16.0 + 10.0 + th + racks_h + 16.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let top = card(&p, r, "Affichage", "", 16.0);
        let x0 = r.left() + 18.0;
        section(&p, Rect::from_min_size(pos2(x0, top), vec2(w - 36.0, 16.0)), "EN HAUT DE LA CONSOLE", "");
        let ty = top + 26.0;
        let cur = self.rack.session.console_top;
        for (j, ((kind, label, _, hint), sub)) in choices.into_iter().zip(subs).enumerate() {
            let tr = Rect::from_min_size(pos2(x0 + j as f32 * (tw + 12.0), ty), vec2(tw, th));
            let resp = ui.interact(tr, egui::Id::unique(("reg_top", j)), Sense::click());
            let sel = cur == kind;
            if sel {
                p.rect_filled(tr.expand(4.0), 10.0, Color32::from_white_alpha(8));
                ua::vgrad_rounded(&p, tr, hex(0x3A3D42), hex(0x2E3034));
                p.rect_stroke(tr, 6.0, Stroke::new(2.0, LIT), egui::StrokeKind::Inside);
            } else {
                p.rect_filled(tr, 6.0, if resp.hovered() { hex(0x2A2C30) } else { hex(0x232528) });
                p.rect_stroke(tr, 6.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
            }
            let mini = Rect::from_min_size(tr.min + vec2(12.0, 12.0), vec2(tw - 24.0, 92.0));
            mini_console(&p, mini, kind);
            let ry = mini.bottom() + 10.0 + 9.0;
            let rc = pos2(tr.left() + 21.0, ry);
            if sel {
                p.circle_filled(rc, 9.0, LIT);
                p.circle_filled(rc, 4.0, hex(0x101113));
            } else {
                p.circle_stroke(rc, 8.0, Stroke::new(2.0, hex(0x6C7076)));
            }
            p.text(pos2(rc.x + 17.0, ry), Align2::LEFT_CENTER, label, FontId::new(15.0, strong()), LIT);
            if kind == ConsoleTop::Etat {
                let cf = caps(11.0);
                let cwid = p.layout_no_wrap("PAR DÉFAUT".into(), cf.clone(), SUB).size().x + 12.0;
                let chip = Rect::from_min_size(pos2(tr.right() - 12.0 - cwid, ry - 9.0), vec2(cwid, 18.0));
                if chip.left() > rc.x + 17.0 + 40.0 {
                    p.rect_filled(chip, 3.0, hex(0x1B1C1E));
                    p.text(chip.center(), Align2::CENTER_CENTER, "PAR DÉFAUT", cf, SUB);
                }
            }
            p.galley(pos2(tr.left() + 12.0, ry + 9.0 + 10.0), sub, SUB);
            if resp.hint(hint).clicked() && !sel {
                self.rack.session.console_top = kind;
                self.rack.mark_dirty();
            }
        }

        // Nombre de racks du projet : « − nombre + », puis les raccourcis.
        let sy = ty + th + 22.0;
        section(&p, Rect::from_min_size(pos2(x0, sy), vec2(w - 36.0, 16.0)), "RACKS DANS LE PROJET", &format!("{n_used} UTILISÉ{}", if n_used > 1 { "S" } else { "" }));
        let by = sy + 16.0 + 10.0;
        let less = n_racks > 1 && n_used < n_racks;
        let at = |x: f32, w: f32| Rect::from_min_size(pos2(x0 + x, by), vec2(w, 34.0));
        let hint = if less { "Un rack de moins : le dernier rack vide" } else if n_racks > 1 { "Tous les racks servent : choisis lequel retirer dans la Console" } else { "Il faut garder au moins un rack" };
        if dark_button(ui, at(0.0, 40.0), egui::Id::unique("reg_racks_less"), "−", less, 18.0).hint(hint).clicked() && less {
            actions.push(Action::SetBaseRacks(n_racks - 1));
        }
        let nb = at(48.0, 56.0);
        ua::well(&p, nb, false);
        p.text(nb.center(), Align2::CENTER_CENTER, n_racks.to_string(), FontId::new(18.0, strong()), LIT);
        let more = n_racks < crate::engine::MAX_RACKS;
        let hint = if more { "Un rack de plus : vide, sans entrée et éteint".to_string() } else { format!("{} racks au plus", crate::engine::MAX_RACKS) };
        if dark_button(ui, at(112.0, 40.0), egui::Id::unique("reg_racks_more"), "+", more, 18.0).hint(hint).clicked() && more {
            actions.push(Action::SetBaseRacks(n_racks + 1));
        }
        let choices = crate::session::RACK_CHOICES;
        let sx = 112.0 + 40.0 + 20.0;
        let bw = ((w - 36.0 - sx - (choices.len() - 1) as f32 * 8.0) / choices.len() as f32).min(48.0);
        for (j, n) in choices.into_iter().enumerate() {
            let br = at(sx + j as f32 * (bw + 8.0), bw);
            let on = n_racks == n;
            let t = n.to_string();
            let hint = if on {
                format!("Le projet a {n} racks")
            } else if n < n_racks {
                format!("{n} racks : retire des racks vides en partant de la fin, jamais un rack qui sert")
            } else {
                format!("{n} racks : ceux ajoutés sont vides, sans entrée et éteints")
            };
            if ua::button(ui, br, egui::Id::unique(("reg_racks", n)), Label::Text(&t), on.then_some(LIT), LIT_INK, true, 14.0).hint(hint).clicked() && !on {
                actions.push(Action::SetBaseRacks(n));
            }
        }
        p.galley(pos2(x0, by + 34.0 + 10.0), note, SUB);
        h
    }

    // -----------------------------------------------------------------------
    // Plugins
    // -----------------------------------------------------------------------
    fn plugins_card(&mut self, ui: &mut egui::Ui, x: f32, y: f32, w: f32, actions: &mut Vec<Action>) -> f32 {
        let p = ui.painter().clone();
        let iw = w - 36.0;
        let note = para(&p, "Le dossier VST3 commun de Windows est toujours lu. Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.", 13.0, SEC_INK, iw);
        let paths = self.rack.session.extra_vst3_paths.clone();
        let h = 16.0 + 24.0 + 14.0 + 16.0 + 8.0 + paths.len() as f32 * (38.0 + 8.0) + FIELD_H + 14.0 + note.size().y + 16.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let mut yy = card(&p, r, "Plugins", "", 16.0);
        let x0 = r.left() + 18.0;
        let x1 = r.right() - 18.0;
        section(&p, Rect::from_min_size(pos2(x0, yy), vec2(iw, 16.0)), "DOSSIERS VST3 SUPPLÉMENTAIRES", "");
        yy += 24.0;
        let mut remove = None;
        for (k, path) in paths.iter().enumerate() {
            let rr = Rect::from_min_size(pos2(x0, yy), vec2(iw, 38.0));
            ua::well(&p, rr, false);
            let xr = Rect::from_center_size(pos2(rr.right() - 18.0, rr.center().y), vec2(24.0, 24.0));
            let f = FontId::new(14.0, strong());
            let text = path.display().to_string();
            p.text(pos2(rr.left() + 12.0, rr.center().y), Align2::LEFT_CENTER, fit(&p, &text, &f, xr.left() - rr.left() - 20.0), f, ua::LCD);
            let xresp = ui.interact(xr, egui::Id::unique(("reg_vst_rm", k)), Sense::click());
            p.text(xr.center(), Align2::CENTER_CENTER, "×", FontId::new(17.0, strong()), if xresp.hovered() { ua::RED_INK } else { hex(0x6C7076) });
            if xresp.hint(format!("Ne plus lire {text}")).clicked() {
                remove = Some(k);
            }
            yy += 38.0 + 8.0;
        }
        if let Some(k) = remove {
            self.rack.session.extra_vst3_paths.remove(k);
            self.rack.mark_dirty();
        }
        let bw = 110.0;
        let er = Rect::from_min_max(pos2(x0, yy), pos2(x1 - bw - 10.0, yy + FIELD_H));
        ua::well(&p, er, false);
        if self.new_path.is_empty() {
            // Exemple en gris foncé (la couleur du texte d'aide d'egui est imposée par son thème).
            p.text(pos2(er.left() + 12.0, er.center().y), Align2::LEFT_CENTER, r"D:\Plugins\VST3", regular(14.0), hex(0x5C6066));
        }
        let mut enter = false;
        ui.scope_builder(UiBuilder::new().max_rect(er.shrink2(vec2(10.0, 6.0))), |ui| {
            let te = ui.add(
                egui::TextEdit::singleline(&mut self.new_path)
                    .frame(egui::Frame::NONE)
                    .font(regular(14.0))
                    .text_color(ua::LCD)
                    .desired_width(f32::INFINITY)
                    .align(egui::Align2::LEFT_CENTER),
            );
            enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        let ar = Rect::from_min_size(pos2(x1 - bw, yy), vec2(bw, FIELD_H));
        let add = dark_button(ui, ar, egui::Id::unique("reg_vst_add"), "AJOUTER", true, 12.0).hint("Ajouter ce dossier, puis chercher les plugins qu'il contient").clicked();
        if (add || enter) && !self.new_path.trim().is_empty() {
            self.rack.session.extra_vst3_paths.push(self.new_path.trim().into());
            self.new_path.clear();
            self.rack.mark_dirty();
            actions.push(Action::Rescan(false));
        }
        yy += FIELD_H + 14.0;
        p.galley(pos2(x0, yy), note, SEC_INK);
        h
    }

    // -----------------------------------------------------------------------
    // MIDI : renvoi vers sa page
    // -----------------------------------------------------------------------
    fn midi_card(&mut self, ui: &mut egui::Ui, x: f32, y: f32, w: f32) -> f32 {
        let p = ui.painter().clone();
        let label = "OUVRIR LA PAGE MIDI ›";
        let bw = p.layout_no_wrap(label.into(), caps(12.0), LIT_INK).size().x + 40.0;
        let x0 = x + 18.0;
        let x1 = x + w - 18.0;
        let g = para(&p, "Appareils, Program change et assignations : tout est dans la page MIDI.", 14.0, SOFT, x1 - bw - 16.0 - x0 - 22.0);
        let row_h = g.size().y.max(32.0);
        let h = 14.0 + 24.0 + 14.0 + row_h + 14.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let top = card(&p, r, "MIDI", "", 14.0);
        let cy = top + row_h / 2.0;
        ua::led(&p, pos2(x0 + 5.0, cy), 5.0, ua::AMBER, true);
        let br = Rect::from_min_size(pos2(x1 - bw, cy - 16.0), vec2(bw, 32.0));
        p.galley(pos2(x0 + 22.0, cy - g.size().y / 2.0), g, SOFT);
        if dark_button(ui, br, egui::Id::unique("reg_midi"), label, true, 12.0).hint("Page MIDI (F5)").clicked() {
            self.view = View::Midi;
        }
        h
    }

    // -----------------------------------------------------------------------
    // Diagnostic et journal
    // -----------------------------------------------------------------------
    fn diag_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        let mut y = card(&p, r, "Diagnostic", "", 16.0);
        let x0 = r.left() + 18.0;
        let x1 = r.right() - 18.0;
        let w = x1 - x0;
        let g = para(&p, "Ce texte décrit le trajet du signal. Copie-le et colle-le dans la conversation d'assistance.", 13.0, SUB, w);
        let gh = g.size().y;
        p.galley(pos2(x0, y), g, SUB);
        y += gh + 12.0;
        let a = Rect::from_min_size(pos2(x0, y), vec2(200.0_f32.min(w * 0.47), 34.0));
        if ua::button(ui, a, egui::Id::unique("reg_diag_copy"), Label::Text("COPIER LE DIAGNOSTIC"), Some(LIT), LIT_INK, true, 12.0)
            .hint("Copie le trajet du signal : colle-le avec Ctrl+V")
            .clicked()
        {
            let report = self.diag.report(&self.rack);
            ui.ctx().copy_text(report);
            self.rack.info("Diagnostic copié : colle-le avec Ctrl+V");
        }
        let b = Rect::from_min_max(pos2(a.right() + 10.0, y), pos2((a.right() + 10.0 + 220.0).min(x1), y + 34.0));
        if dark_button(ui, b, egui::Id::unique("reg_diag_save"), "ENREGISTRER SUR LE BUREAU", true, 12.0)
            .hint("Crée Gaudio-Rack-Live-diagnostic.txt, à glisser dans la conversation")
            .clicked()
        {
            let report = self.diag.report(&self.rack);
            let dir = dirs::desktop_dir().unwrap_or_else(config_dir);
            let path = dir.join("Gaudio-Rack-Live-diagnostic.txt");
            match std::fs::write(&path, &report) {
                Ok(()) => {
                    self.rack.info(format!("Diagnostic enregistré : {}", path.display()));
                    // Dossier ouvert sur le fichier, prêt à être glissé.
                    show_file(&path);
                }
                Err(e) => self.rack.info(format!("Enregistrement impossible : {e}")),
            }
        }
        y += 34.0 + 12.0;

        // Journal.
        let cb = Rect::from_min_size(pos2(x1 - 90.0, y), vec2(90.0, 28.0));
        let mb = Rect::from_min_size(pos2(cb.left() - 10.0 - 160.0, y), vec2(160.0, 28.0));
        p.text(pos2(x0 + 2.0, y + 14.0), Align2::LEFT_CENTER, "JOURNAL · JOURNAL.TXT", caps(12.0), SEC_INK);
        if dark_button(ui, mb, egui::Id::unique("reg_log_show"), "MONTRER LE FICHIER", true, 11.0).hint("Ouvrir le dossier de journal.txt").clicked() {
            show_file(&config_dir().join("journal.txt"));
        }
        if dark_button(ui, cb, egui::Id::unique("reg_log_copy"), "COPIER", true, 11.0).hint("Copier tout le journal").clicked() {
            let text: String = self.rack.journal.iter().map(|(t, m)| format!("{t}  {m}\n")).collect();
            ui.ctx().copy_text(text);
            self.rack.info("Journal copié : colle-le avec Ctrl+V");
        }
        y += 28.0 + 6.0;
        // Hauteur en lignes entières de 24 px (aucune ligne coupée en bas).
        let rows_h = (((r.bottom() - 10.0 - y - 12.0) / 24.0 + 0.01).floor().max(1.0)) * 24.0;
        let jr = Rect::from_min_size(pos2(x0, y), vec2(w, rows_h + 12.0));
        ua::well(&p, jr, false);
        let rows: Vec<(String, String)> = self.rack.journal.iter().rev().map(|(t, m)| (t.chars().take(5).collect(), m.clone())).collect();
        ui.scope_builder(UiBuilder::new().max_rect(jr.shrink2(vec2(12.0, 6.0))), |ui| {
            egui::ScrollArea::vertical().id_salt("reg_log").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                if rows.is_empty() {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                    ui.painter().text(rr.left_center(), Align2::LEFT_CENTER, "Rien pour l'instant", regular(13.0), SEC_INK);
                }
                for (t, m) in &rows {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                    let p = ui.painter();
                    p.text(rr.left_center(), Align2::LEFT_CENTER, t, regular(12.0), hex(0x7C8086));
                    let f = regular(13.0);
                    p.text(rr.left_center() + vec2(56.0, 0.0), Align2::LEFT_CENTER, fit(p, m, &f, w - 56.0), f, hex(0xD9DADD));
                }
            });
        });
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static MONTRE: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Montre un fichier dans l'Explorateur de Windows ou le Finder du Mac.
pub(super) fn show_file(path: &std::path::Path) {
    // Essais : l'explorateur ne s'ouvre pas, on note seulement ce qui aurait été montré.
    #[cfg(test)]
    MONTRE.with(|m| *m.borrow_mut() = Some(path.to_path_buf()));
    if cfg!(test) {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
}

#[cfg(test)]
mod tests {
    use super::{buffer_text, hz_text};

    #[test]
    fn settings_read_like_the_mockup() {
        assert_eq!(hz_text(48_000), "48 000 Hz");
        assert_eq!(hz_text(44_100), "44 100 Hz");
        assert_eq!(hz_text(0), "Auto (celle du périphérique)");
        assert_eq!(buffer_text(128, 48_000), "128 échantillons (2,7 ms)");
        assert_eq!(buffer_text(0, 48_000), "Auto (pilote)");
    }
}
