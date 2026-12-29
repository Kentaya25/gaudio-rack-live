//! Page Réglages : une partie à la fois, choisie dans le menu de gauche (carte son, affichage,
//! plugins, diagnostic), chacune entière à l'écran, sans défiler.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, UiBuilder};

use super::baie::{dark_button, first_fit, panel_title, rack_plate, regular, HEAD, SEC_INK};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::routage::{menu_row, para};
use super::scenes::REMOVE_INK;
use super::ua::{self, caps, hex, Label};
use super::{Action, App, View};
use crate::engine::AudioSettings;
use crate::session::{config_dir, ConsoleTop, TEXT_SIZES};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{Hint, MeterState};

/// Nom d'un réglage, à gauche de sa valeur.
const LABEL_W: f32 = 92.0;

/// Parties de la page, dans l'ordre du menu de gauche.
const CARTE: usize = 0;
const AFFICHAGE: usize = 1;
const PLUGINS: usize = 2;
const DIAGNOSTIC: usize = 3;
const AIDE: usize = 4;

/// Mesures de la carte « Carte son » : hauteur d'un champ, écart entre les lignes, bouton du bas.
#[derive(Clone, Copy, Debug)]
struct Fiche {
    champ: f32,
    ecart: f32,
    bouton: f32,
}

impl Fiche {
    /// `h` : hauteur du panneau ; `etat` : bloc d'état ; `note` : phrase sous le pilote.
    fn of(h: f32, etat: f32, note: f32) -> Fiche {
        let mesure = |k: f32| Fiche { champ: 30.0 + 10.0 * k, ecart: 6.0 + 10.0 * k, bouton: 36.0 + 8.0 * k };
        let (serre, ample) = (mesure(0.0).total(etat, note), mesure(1.0).total(etat, note));
        mesure(((h - serre) / (ample - serre)).clamp(0.0, 1.0))
    }
    /// Tout ce qui est posé dans le panneau : l'état, cinq champs, la phrase, l'interrupteur, le bouton.
    fn total(self, etat: f32, note: f32) -> f32 {
        HEAD - 2.0 + etat + note + 5.0 * self.champ + 24.0 + self.bouton + 7.0 * self.ecart + 14.0
    }
}

/// Partie Affichage : hauteur du panneau du haut, et de la petite console dessinée dans chaque choix.
fn affichage(h: f32, w: f32, sub: f32) -> (f32, f32) {
    let autour = HEAD + CHOIX + sub + 12.0;
    let large = (w - 28.0 - 24.0) / 3.0 - 24.0;
    let mini = (h - 12.0 - RACKS_H - autour).min(large * 0.45);
    (autour + mini, mini)
}
/// Autour de la petite console dans un choix : marges, nom.
const CHOIX: f32 = 12.0 + 12.0 + 20.0 + 8.0 + 14.0;
/// Le panneau des racks : titre, boutons, phrase.
const TEXT_W: f32 = 270.0;
const RACKS_H: f32 = HEAD + 36.0 + 10.0 + 20.0 + 14.0;

/// Des réglages de carte son attendent « Appliquer » ? Le démarrage automatique, lui, s'enregistre tout de suite.
fn waiting(draft: &AudioSettings, now: &AudioSettings) -> bool {
    // Les canaux et le démarrage automatique ne se règlent pas ici.
    let of = |a: &AudioSettings| (a.host.clone(), a.input.clone(), a.output.clone(), a.sample_rate, a.buffer);
    of(draft) != of(now)
}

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

/// Un réglage : son nom, puis un puits avec la valeur et une flèche.
/// `changed` : la valeur choisie n'est pas encore appliquée, son nom passe en ambre.
fn dropdown(ui: &mut egui::Ui, r: Rect, id: egui::Id, name: &str, text: &str, changed: bool) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("{name} : {text}{}", if changed { ", pas encore appliqué" } else { "" })));
    let p = ui.painter();
    p.text(pos2(r.left() - LABEL_W, r.center().y), Align2::LEFT_CENTER, name, regular(15.0), if changed { ua::AMBER } else { ua::PALE });
    ua::well(p, r, false);
    if resp.hovered() {
        p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(50)), egui::StrokeKind::Inside);
    }
    let f = FontId::new(15.0, strong());
    p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, fit(p, text, &f, r.width() - 40.0), f, if changed { ua::AMBER } else { ua::LCD });
    ua::caret(p, pos2(r.right() - 14.0, r.center().y), SEC_INK);
    resp
}

/// Titre d'une carte et sa note à droite ; la note s'efface si elle ne tient pas entière.
fn card_title(p: &Painter, r: Rect, title: &str, count: &str, note: &str) {
    let from = panel_title(p, r, title, count) + 12.0;
    let (x, f) = (r.right() - 14.0, regular(13.0));
    p.text(pos2(x, r.top() + HEAD / 2.0), Align2::RIGHT_CENTER, first_fit(p, &[note], &f, x - from), f, ua::SOFT);
}

/// Titre de la liste des plugins ; ses boutons commencent à `left`. Les ignorés sont recomptés dessous.
fn found_title(p: &Painter, r: Rect, left: f32, found: usize, ignored: usize) {
    let from = panel_title(p, r, "PLUGINS", "") + 10.0;
    let (short, bare) = (format!("{found} trouvés"), found.to_string());
    let long = if ignored > 0 { format!("{short} · {ignored} ignorés") } else { short.clone() };
    let count = first_fit(p, &[&long, &short, &bare], &caps(14.0), left - 10.0 - from);
    p.text(pos2(from, r.top() + HEAD / 2.0), Align2::LEFT_CENTER, count, caps(14.0), ua::SOFT);
}

/// Petite console dessinée, pour choisir le haut de la Console.
fn mini_console(p: &Painter, r: Rect, kind: ConsoleTop) {
    let k = r.height() / 92.0;
    p.rect_filled(r.expand(1.0), 5.0, Color32::BLACK);
    let mut body = r;
    if kind != ConsoleTop::Rien {
        let top = Rect::from_min_size(r.min, vec2(r.width(), 16.0 * k));
        p.rect_filled(top, 0.0, ua::BAR_BG);
        let inner = top.shrink(3.0 * k);
        match kind {
            ConsoleTop::Scenes => {
                let (gw, g) = (20.0 * k, 3.0 * k);
                let cw = (inner.width() - gw - 4.0 * g) / 4.0;
                let fills = [ua::TILE, ua::YELLOW_WELL, ua::RULE, ua::RULE];
                for (j, f) in fills.into_iter().enumerate() {
                    let c = Rect::from_min_size(pos2(inner.left() + j as f32 * (cw + g), inner.top()), vec2(cw, inner.height()));
                    p.rect_filled(c, 1.0, f);
                    if j == 1 {
                        p.rect_stroke(c, 1.0, Stroke::new(1.0, ua::YELLOW), egui::StrokeKind::Inside);
                    }
                }
                p.rect_filled(Rect::from_min_max(pos2(inner.right() - gw, inner.top()), inner.max), 1.0, ua::GREEN);
            }
            _ => {
                let mw = 56.0 * k;
                let cols = [ua::RED, ua::YELLOW, ua::RED, ua::SEC_FADE, ua::BAR_BG];
                let cw = (inner.width() - mw) / cols.len() as f32;
                for (j, c) in cols.into_iter().enumerate() {
                    let x = inner.left() + j as f32 * cw;
                    p.rect_filled(Rect::from_min_size(pos2(x, inner.top() + k), vec2(cw * 0.6, 2.0 * k)), 0.0, hex(0x6F737A));
                    p.rect_filled(Rect::from_min_size(pos2(x, inner.top() + 5.0 * k), vec2(cw * 0.4, 3.0 * k)), 0.0, c);
                }
                p.rect_filled(Rect::from_center_size(pos2(inner.right() - mw / 2.0, inner.center().y), vec2(30.0, 5.0) * k), 0.0, ua::YELLOW);
            }
        }
        body.min.y = top.bottom();
    }
    // Cinq tranches en argent, deux sorties, le maître.
    let mw = 26.0 * k;
    let ow = 16.0 * k;
    let sw = (body.width() - mw - 2.0 * ow) / 5.0;
    let colors = [ua::CYAN, ua::MAGENTA, ua::YELLOW, ua::GREEN, hex(0x2F6BFF)];
    for (j, c) in colors.into_iter().enumerate() {
        let s = Rect::from_min_size(pos2(body.left() + j as f32 * sw, body.top()), vec2(sw, body.height()));
        p.rect_filled(s, 0.0, ua::SILVER);
        p.line_segment([s.right_top(), s.right_bottom()], Stroke::new(1.0, hex(0x8A8D92)));
        p.rect_filled(Rect::from_min_size(s.min, vec2(sw, 3.0 * k)), 0.0, c);
        let fh = body.height() * 0.45;
        p.rect_filled(Rect::from_min_size(pos2(s.center().x - 1.5 * k, s.bottom() - 6.0 * k - fh), vec2(3.0 * k, fh)), 1.0, ua::WELL_BG);
    }
    for j in 0..2 {
        let o = Rect::from_min_size(pos2(body.left() + 5.0 * sw + j as f32 * ow, body.top()), vec2(ow, body.height()));
        p.rect_filled(o, 0.0, ua::RULE);
        p.line_segment([o.right_top(), o.right_bottom()], Stroke::new(1.0, ua::INK));
    }
    p.rect_filled(Rect::from_min_max(pos2(body.right() - mw, body.top()), body.max), 0.0, ua::DARK);
}

/// Un vumètre par canal de la carte, avec son numéro. `empty` : le texte s'il n'y a rien à montrer.
fn channel_well(p: &Painter, well: Rect, states: &[MeterState], empty: &str, running: bool) {
    ua::well(p, well, false);
    if !running || states.is_empty() {
        let f = regular(15.0);
        p.text(well.center(), Align2::CENTER_CENTER, fit(p, empty, &f, well.width() - 24.0), f, ua::PALE);
        return;
    }
    let mut inner = well.shrink2(vec2(14.0, 12.0));
    // Échelle en dB, à gauche, sur toute la largeur des barres.
    let (top, h) = (inner.top() + 2.0, inner.height() - 26.0);
    if h >= 70.0 {
        let marks: &[f32] = if h >= 130.0 { &[0.0, -6.0, -12.0, -24.0, -48.0] } else { &[0.0, -12.0, -48.0] };
        for db in marks {
            let y = (top + h * (1.0 - ua::meter_t(*db))).round() + 0.5;
            p.text(pos2(inner.left() + 22.0, y), Align2::RIGHT_CENTER, format!("{}", db.abs() as i32), regular(13.0), SEC_INK);
            p.line_segment([pos2(inner.left() + 28.0, y), pos2(inner.right(), y)], Stroke::new(1.0, ua::RAISED));
        }
        inner.min.x += 34.0;
    }
    // Peu de canaux : des barres larges, réparties sur toute la largeur.
    let slot = (inner.width() / states.len() as f32).min(120.0);
    let bw = (slot * 0.5).clamp(3.0, 26.0);
    let num_h = 18.0;
    // Beaucoup de canaux : un numéro sur deux, sur quatre… pour rester lisible.
    let step = [1, 2, 4, 8].into_iter().find(|s| slot * *s as f32 >= 22.0).unwrap_or(16);
    for (c, m) in states.iter().enumerate() {
        let cx = inner.left() + slot * (c as f32 + 0.5);
        let bar = Rect::from_min_max(pos2(cx - bw / 2.0, inner.top()), pos2(cx + bw / 2.0, inner.bottom() - num_h - 4.0));
        ua::vmeter(p, bar, m.bar());
        if c % step == 0 {
            // Le numéro suit le trait de crête : il ne clignote pas entre deux syllabes.
            let ink = if m.hold > -50.0 { LIT } else { SEC_INK };
            p.text(pos2(cx, inner.bottom() - num_h / 2.0), Align2::CENTER_CENTER, (c + 1).to_string(), FontId::new(if slot >= 40.0 { 15.0 } else { 13.0 }, strong()), ink);
        }
    }
}

impl App {
    /// Ouvre la page Réglages. Une carte son choisie mais pas appliquée y attend toujours.
    pub(super) fn open_settings(&mut self) {
        if !self.audio_waiting() {
            self.draft = self.rack.session.audio.clone();
        }
        self.view = View::Settings;
    }

    /// Des réglages de carte son attendent « Appliquer ».
    pub(super) fn audio_waiting(&self) -> bool {
        waiting(&self.draft, &self.rack.session.audio)
    }

    /// La même, sur la carte son : depuis le bandeau d'une panne.
    pub(super) fn open_audio_settings(&mut self) {
        self.settings_part = CARTE;
        self.open_settings();
    }

    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.devices_host != self.draft.host {
            self.refresh_devices();
        }
        let area = ui.max_rect();
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Settings);
        let rest = Rect::from_min_max(pos2(nav.right(), area.top()), area.max);
        let (pad, gap) = if rest.width() < 1282.0 || rest.height() < 730.0 { (10.0, 8.0) } else { (14.0, 12.0) };
        let body = rest.shrink(pad);
        // Deux panneaux côte à côte, celui de gauche entre `min` et `max`.
        let split = |share: f32, min: f32, max: f32| {
            let l = Rect::from_min_size(body.min, vec2((body.width() * share).clamp(min, max), body.height()));
            (l, Rect::from_min_max(pos2(l.right() + gap, body.top()), body.max))
        };
        match self.settings_part {
            CARTE => {
                let (l, r) = split(0.42, 470.0, 620.0);
                self.audio_card(ui, l, actions);
                self.channels(ui, r, gap);
            }
            AFFICHAGE => self.display_part(ui, body, gap, actions),
            PLUGINS => {
                let (l, r) = split(0.5, 470.0, 760.0);
                self.folders_card(ui, l, actions);
                self.found_card(ui, r, actions);
            }
            AIDE => {
                let (l, r) = split(0.5, 470.0, 760.0);
                self.steps_card(ui, l, gap);
                self.keys_card(ui, r);
            }
            _ => {
                debug_assert_eq!(self.settings_part, DIAGNOSTIC);
                let (l, r) = split(0.46, 470.0, 760.0);
                self.diag_card(ui, l);
                self.journal_card(ui, r);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Carte son
    // -----------------------------------------------------------------------
    fn audio_card(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "CARTE SON", "");
        let ab = Rect::from_min_size(pos2(r.right() - 10.0 - 118.0, r.top() + 8.0), vec2(118.0, 30.0));
        if dark_button(ui, ab, egui::Id::unique("reg_refresh"), "ACTUALISER", true, 13.0).hint("Relire les cartes son branchées").clicked() {
            self.refresh_devices();
        }
        let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
        let w = x1 - x0;

        // État de l'audio, avec toute l'explication en cas d'erreur.
        let running = self.rack.engine.running.as_ref().map(|n| (n.out_device.clone(), n.sample_rate, n.buffer));
        let error = if running.is_none() { self.rack.engine.error.lock().clone() } else { None };
        let (title, sub) = match &running {
            Some((dev, rate, buf)) => {
                let b = match buf {
                    cpal::BufferSize::Fixed(b) => buffer_text(*b, *rate),
                    cpal::BufferSize::Default => "buffer du pilote".to_string(),
                };
                (dev.clone(), format!("Audio en marche · {} · {b}", hz_text(*rate)))
            }
            None => ("Audio arrêté".to_string(), error.clone().unwrap_or_else(|| "Choisis le pilote et la sortie, puis Appliquer et démarrer".into())),
        };
        let label = if running.is_some() { "ARRÊTER L'AUDIO" } else { "DÉMARRER L'AUDIO" };
        let bw = p.layout_no_wrap(label.into(), caps(13.0), LIT_INK).size().x + 28.0;
        let g = p.layout_job({
            let ink = if error.is_some() { ua::RED_INK } else { SEC_INK };
            let mut job = egui::text::LayoutJob::simple(sub.clone(), regular(13.0), ink, w - 34.0 - 14.0 - bw - 12.0);
            job.wrap.max_rows = 3;
            job
        });
        let state_h = (g.size().y + 38.0).max(54.0);
        let asio = self.draft.host.eq_ignore_ascii_case("asio");
        // ASIO n'existe pas sur Mac.
        let note = (!cfg!(target_os = "macos")).then(|| {
            let t = if asio {
                "Latence minimale. La fréquence et le buffer du pilote passent en priorité : règle-les aussi dans le panneau de ta carte."
            } else if !self.hosts.iter().any(|h| h.eq_ignore_ascii_case("asio")) {
                "Cette version de Rack Live ne parle pas aux pilotes ASIO. Celle qui les gère s'installe depuis gaudio.pro."
            } else {
                "Si ta carte a un pilote ASIO, choisis-le : latence minimale."
            };
            para(&p, t, 13.0, ua::SOFT, w - LABEL_W)
        });
        let note_h = note.as_ref().map_or(0.0, |g| g.size().y + 4.0);
        let z = Fiche::of(r.height(), state_h, note_h);

        let mut y = r.top() + HEAD - 2.0;
        let sr = Rect::from_min_size(pos2(x0, y), vec2(w, state_h));
        p.rect_filled(sr, 5.0, ua::INK_S);
        p.rect_stroke(sr, 5.0, Stroke::new(1.0, if error.is_some() { ua::RED } else { ua::EDGE }), egui::StrokeKind::Inside);
        ua::led(&p, pos2(sr.left() + 18.0, sr.top() + 19.0), 5.0, if running.is_some() { ua::GREEN } else { ua::RED }, true);
        let br = Rect::from_min_size(pos2(sr.right() - 10.0 - bw, sr.center().y - 17.0), vec2(bw, 34.0));
        let tf = FontId::new(16.0, strong());
        p.text(pos2(sr.left() + 34.0, sr.top() + 18.0), Align2::LEFT_CENTER, fit(&p, &title, &tf, br.left() - 12.0 - sr.left() - 34.0), tf, LIT);
        if g.elided {
            // Encore trop long : le texte entier au survol, et dans le diagnostic.
            ui.interact(Rect::from_min_max(sr.min, pos2(br.left(), sr.bottom())), egui::Id::unique("reg_err"), Sense::hover()).hint(sub);
        }
        p.galley(pos2(sr.left() + 34.0, sr.top() + 31.0), g, SEC_INK);
        let bresp = dark_button(ui, br, egui::Id::unique("reg_run"), label, true, 13.0);
        if running.is_some() {
            if bresp.hint("Arrêter le son (une confirmation est demandée)").clicked() {
                actions.push(Action::StopAudio);
            }
        } else if bresp.hint("Démarrer l'audio avec les réglages enregistrés").clicked() {
            self.draft.autostart = true;
            actions.push(Action::StartAudio);
        }
        y = sr.bottom() + z.ecart;

        let fx = x0 + LABEL_W;
        let fw = x1 - fx;
        let field = |y: f32| Rect::from_min_size(pos2(fx, y), vec2(fw, z.champ));

        // Pilote.
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_host"), "Pilote", &self.draft.host.clone(), self.draft.host != self.rack.session.audio.host);
        let before = self.draft.host.clone();
        let hosts = self.hosts.clone();
        let now = self.rack.session.audio.clone();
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
        y += z.champ;
        if let Some(g) = note {
            p.galley(pos2(fx, y + 4.0), g, ua::SOFT);
            y += note_h;
        }
        y += z.ecart;

        let (ins, outs) = self.devices.clone();

        // Sortie.
        let shown = self.draft.output.clone().unwrap_or_else(|| if asio { "Choisir…".into() } else { "Par défaut".into() });
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_out"), "Sortie", &shown, self.draft.output != now.output);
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
        y += z.champ + z.ecart;

        // Entrée.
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
            let resp = dropdown(ui, field(y), egui::Id::unique("reg_in"), "Entrée", &shown, self.draft.input != now.input).hint("Utiliser les entrées du pilote ASIO choisi en sortie");
            egui::Popup::menu(&resp).width(fw).show(|ui| {
                if menu_row(ui, &with, "") {
                    pick_in = Some(Some(String::new()));
                }
                if menu_row(ui, "Aucune", "sorties seulement") {
                    pick_in = Some(None);
                }
            });
        } else {
            let shown = match self.draft.input.as_deref() {
                None => "Aucune".to_string(),
                Some("") => "Par défaut".to_string(),
                Some(n) => n.to_string(),
            };
            let resp = dropdown(ui, field(y), egui::Id::unique("reg_in"), "Entrée", &shown, self.draft.input != now.input);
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
        }
        if let Some(i) = pick_in {
            self.draft.input = i;
        }
        y += z.champ + z.ecart;

        // Fréquence.
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_sr"), "Fréquence", &hz_text(self.draft.sample_rate), self.draft.sample_rate != now.sample_rate);
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            for sr in [0, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 32_000] {
                if menu_row(ui, &hz_text(sr), "") {
                    self.draft.sample_rate = sr;
                }
            }
        });
        y += z.champ + z.ecart;

        // Tampon.
        let resp = dropdown(ui, field(y), egui::Id::unique("reg_buf"), "Buffer", &buffer_text(self.draft.buffer, self.draft.sample_rate), self.draft.buffer != now.buffer);
        let resp = resp.hint("Plus petit : moins de retard, mais plus de risque de dropouts");
        egui::Popup::menu(&resp).width(fw).show(|ui| {
            for b in [0, 32, 64, 128, 256, 512, 1024, 2048] {
                if menu_row(ui, &buffer_text(b, self.draft.sample_rate), "") {
                    self.draft.buffer = b;
                }
            }
        });
        y += z.champ + z.ecart;

        // Démarrage automatique.
        let auto = "Démarrer l'audio automatiquement";
        let sw = ua::switch(ui, Rect::from_min_size(pos2(x0, y + 1.0), vec2(40.0, 22.0)), egui::Id::unique("reg_auto"), self.draft.autostart);
        sw.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, self.draft.autostart, auto));
        let t = p.text(pos2(x0 + 50.0, y + 12.0), Align2::LEFT_CENTER, auto, FontId::new(15.0, strong()), ua::INK_D);
        let f = regular(13.0);
        p.text(pos2(t.right() + 10.0, y + 12.0), Align2::LEFT_CENTER, fit(&p, "et après une coupure", &f, x1 - t.right() - 10.0), f, ua::SOFT);
        if sw.hint("Au lancement de Rack Live, et de nouveau quand la carte son revient après une coupure").clicked() {
            // Enregistré tout de suite : il ne touche pas au son en cours.
            self.draft.autostart = !self.draft.autostart;
            self.rack.session.audio.autostart = self.draft.autostart;
            self.rack.mark_dirty();
        }

        // Appliquer, au pied du panneau.
        let a = Rect::from_min_max(pos2(x0, r.bottom() - 14.0 - z.bouton), pos2(x1, r.bottom() - 14.0));
        let wait = self.audio_waiting();
        if !wait && running.is_some() {
            // Rien à faire : le bouton le dit, au lieu d'inviter à couper le son pour rien.
            dark_button(ui, a, egui::Id::unique("reg_apply"), "RÉGLAGES APPLIQUÉS", false, 15.0).hint("Ces réglages sont ceux en cours : rien à appliquer");
            return;
        }
        let back_w = if wait { 118.0 } else { -8.0 };
        let ar = Rect::from_min_max(a.min, pos2(a.right() - back_w - 8.0, a.bottom()));
        let text = if running.is_some() { "APPLIQUER · LE SON SE COUPE UN INSTANT" } else { "APPLIQUER ET DÉMARRER" };
        if ua::button(ui, ar, egui::Id::unique("reg_apply"), Label::Text(text), Some(LIT), LIT_INK, true, if running.is_some() { 14.0 } else { 15.0 })
            .hint("Enregistrer ces réglages et (re)démarrer l'audio")
            .clicked()
        {
            actions.push(Action::ApplySettings(self.draft.clone()));
        }
        if wait && dark_button(ui, Rect::from_min_max(pos2(ar.right() + 8.0, a.top()), a.max), egui::Id::unique("reg_back"), "ANNULER", true, 14.0).hint("Revenir aux réglages en cours : rien n'a encore changé").clicked() {
            self.draft = now;
        }
    }

    /// Signal de chaque canal de la carte : les entrées en haut, les sorties en bas.
    fn channels(&mut self, ui: &mut egui::Ui, r: Rect, gap: f32) {
        let p = ui.painter().clone();
        let running = self.rack.engine.running.is_some();
        let stopped = "Démarre l'audio pour voir le signal de chaque canal";
        let no_input = if self.draft.input.as_deref() == Some("") { "L'entrée par défaut n'envoie rien : choisis ta carte dans Entrée" } else { "Aucune entrée ouverte : choisis-en une dans Entrée" };
        let h = (r.height() - gap) / 2.0;
        for (i, (title, note, foot)) in [
            ("SIGNAL REÇU PAR CANAL", "Parle ou joue pour repérer le canal de ton micro", "Les canaux de chaque rack se choisissent dans la page Routing."),
            ("SIGNAL ENVOYÉ PAR CANAL", "Sorties de la carte, après les volumes", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let q = Rect::from_min_size(pos2(r.left(), r.top() + i as f32 * (h + gap)), vec2(r.width(), h));
            ua::dark_panel(&p, q);
            card_title(&p, q, title, "", note);
            let foot_h = if foot.is_empty() { 0.0 } else { 24.0 };
            let well = Rect::from_min_max(pos2(q.left() + 14.0, q.top() + HEAD - 2.0), pos2(q.right() - 14.0, q.bottom() - 14.0 - foot_h));
            let (states, empty) = if i == 0 { (&self.card_in, no_input) } else { (&self.card_out, stopped) };
            channel_well(&p, well, states, if running { empty } else { stopped }, running);
            if !foot.is_empty() {
                p.text(pos2(well.left(), q.bottom() - 19.0), Align2::LEFT_CENTER, foot, regular(13.0), ua::SOFT);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Affichage : le haut de la Console, le nombre de racks
    // -----------------------------------------------------------------------
    fn display_part(&mut self, ui: &mut egui::Ui, body: Rect, gap: f32, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let choices = [
            (ConsoleTop::Scenes, "Scènes", "Le conducteur : passée, en cours, suivante. Un clic pour sauter, GO à droite.", "Le conducteur des scènes en haut de la Console ; la scène et GO quittent le master"),
            (ConsoleTop::Etat, "État", "Au-dessus de chaque rack : CPU, retard ajouté, alertes. L'heure et la durée du concert.", "La bande d'état en haut de la Console (choix de départ)"),
            (ConsoleTop::Rien, "Rien", "Les faders prennent toute la hauteur.", "Rien en haut de la Console : les faders sont plus grands"),
        ];
        let tw = (body.width() - 28.0 - 2.0 * 12.0) / 3.0;
        let subs: Vec<_> = choices.iter().map(|c| para(&p, c.2, 14.0, ua::PALE, tw - 24.0)).collect();
        let sub_h = subs.iter().map(|g| g.size().y).fold(0.0, f32::max);
        let (top_h, mini_h) = affichage(body.height(), body.width(), sub_h);
        let r = Rect::from_min_size(body.min, vec2(body.width(), top_h));
        ua::dark_panel(&p, r);
        panel_title(&p, r, "EN HAUT DE LA CONSOLE", "");
        let cur = self.rack.session.console_top;
        for (j, ((kind, label, _, hint), sub)) in choices.into_iter().zip(subs).enumerate() {
            let tr = Rect::from_min_size(pos2(r.left() + 14.0 + j as f32 * (tw + 12.0), r.top() + HEAD - 2.0), vec2(tw, top_h - HEAD + 2.0 - 14.0));
            let resp = ui.interact(tr, egui::Id::unique(("reg_top", j)), Sense::click());
            let sel = cur == kind;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, label));
            p.rect_filled(tr, 6.0, if resp.hovered() && !sel { ua::RULE_HI } else { ua::INK_S });
            p.rect_stroke(tr, 6.0, if sel { Stroke::new(2.0, LIT) } else { Stroke::new(1.0, ua::EDGE) }, egui::StrokeKind::Inside);
            let mini = Rect::from_min_size(tr.min + vec2(12.0, 12.0), vec2(tw - 24.0, mini_h));
            mini_console(&p, mini, kind);
            let ry = mini.bottom() + 12.0 + 10.0;
            let rc = pos2(tr.left() + 21.0, ry);
            if sel {
                p.circle_filled(rc, 9.0, LIT);
                p.circle_filled(rc, 4.0, ua::INK);
            } else {
                p.circle_stroke(rc, 8.0, Stroke::new(2.0, ua::INK_D3));
            }
            p.text(pos2(rc.x + 18.0, ry), Align2::LEFT_CENTER, label, FontId::new(17.0, strong()), LIT);
            if kind == ConsoleTop::Etat {
                p.text(pos2(tr.right() - 14.0, ry), Align2::RIGHT_CENTER, "Par défaut", regular(13.0), ua::SOFT);
            }
            p.galley(pos2(tr.left() + 12.0, ry + 10.0 + 8.0), sub, ua::PALE);
            if resp.hint(hint).clicked() && !sel {
                self.rack.session.console_top = kind;
                self.rack.mark_dirty();
            }
        }
        let low = Rect::from_min_max(pos2(body.left(), r.bottom() + gap), body.max);
        let text = Rect::from_min_max(pos2(low.right() - TEXT_W, low.top()), low.max);
        self.racks_card(ui, Rect::from_min_max(low.min, pos2(text.left() - gap, low.bottom())), actions);
        self.text_card(ui, text);
    }

    /// Taille du texte et des boutons, sur toutes les pages.
    fn text_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "TAILLE DU TEXTE", "");
        let win = ui.ctx().content_rect().size() * ui.ctx().zoom_factor();
        let cur = self.rack.session.text_size.min(TEXT_SIZES.len() - 1);
        let w = (r.width() - 28.0 - 16.0) / 3.0;
        let mut all = true;
        for (i, z) in TEXT_SIZES.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(r.left() + 14.0 + i as f32 * (w + 8.0), r.top() + HEAD - 2.0), vec2(w, 36.0));
            let ok = super::regie::fits(z, win);
            all &= ok;
            let t = format!("{} %", (z * 100.0).round());
            let zoom_help = format!("Agrandit tout, sur toutes les pages · {} et +, −, 0", super::CTRL);
            let hint: &str = if ok { &zoom_help } else { "Pas la place dans cette fenêtre : agrandis-la d'abord" };
            let resp = ua::button(ui, b, egui::Id::unique(("reg_text", i)), Label::Text(&t), (cur == i).then_some(LIT), LIT_INK, true, 16.0).hint(hint);
            if resp.clicked() {
                self.set_text_size(i, win);
            }
            if !ok {
                ua::dim(ui, b, &resp, &t);
            }
        }
        let note = if all { "Le texte, les boutons et les faders." } else { "Agrandis la fenêtre pour aller plus loin." };
        let f = regular(14.0);
        p.text(pos2(r.left() + 14.0, r.top() + HEAD - 2.0 + 56.0), Align2::LEFT_CENTER, fit(&p, note, &f, r.width() - 28.0), f, ua::PALE);
    }

    /// Nombre de racks du projet : « − nombre + », les raccourcis, et les racks eux-mêmes.
    fn racks_card(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let n_racks = self.rack.chains.len();
        let used: Vec<bool> = (0..n_racks).map(|k| !self.rack.is_empty_rack(k)).collect();
        let n_used = used.iter().filter(|u| **u).count();
        card_title(&p, r, "RACKS DANS LE PROJET", "", &format!("{n_used} utilisé{} sur {n_racks}", if n_used > 1 { "s" } else { "" }));
        let x0 = r.left() + 14.0;
        let y = r.top() + HEAD - 2.0;
        let less = n_racks > 1 && n_used < n_racks;
        let at = |x: f32, w: f32| Rect::from_min_size(pos2(x0 + x, y), vec2(w, 36.0));
        let hint = if less { "Un rack de moins : le dernier rack vide" } else if n_racks > 1 { "Tous les racks servent : choisis lequel retirer dans la Console" } else { "Il faut garder au moins un rack" };
        if dark_button(ui, at(0.0, 48.0), egui::Id::unique("reg_racks_less"), "−", less, 20.0).hint(hint).clicked() && less {
            actions.push(Action::SetBaseRacks(n_racks - 1));
        }
        let nb = at(56.0, 64.0);
        ua::well(&p, nb, false);
        p.text(nb.center(), Align2::CENTER_CENTER, n_racks.to_string(), FontId::new(20.0, strong()), LIT);
        let more = n_racks < crate::engine::MAX_RACKS;
        let hint = if more { "Un rack de plus : vide, sans entrée et éteint".to_string() } else { format!("{} racks au plus", crate::engine::MAX_RACKS) };
        if dark_button(ui, at(128.0, 48.0), egui::Id::unique("reg_racks_more"), "+", more, 20.0).hint(hint).clicked() && more {
            actions.push(Action::SetBaseRacks(n_racks + 1));
        }
        let mut x = 128.0 + 48.0 + 24.0;
        for n in crate::session::RACK_CHOICES {
            let on = n_racks == n;
            // Moins que ce qui sert : impossible, et on dit pourquoi.
            let short = n < n_used;
            let hint = if short {
                format!("{n_used} racks servent : retires-en d'abord dans la Console")
            } else if on {
                format!("Le projet a {n} racks")
            } else if n < n_racks {
                format!("{n} racks : retire des racks vides en partant de la fin, jamais un rack qui sert")
            } else {
                format!("{n} racks : ceux ajoutés sont vides, sans entrée et éteints")
            };
            let resp = ua::button(ui, at(x, 56.0), egui::Id::unique(("reg_racks", n)), Label::Text(&n.to_string()), on.then_some(LIT), LIT_INK, true, 16.0).hint(hint);
            if resp.clicked() && !on && !short {
                actions.push(Action::SetBaseRacks(n));
            }
            if short {
                ua::dim(ui, at(x, 56.0), &resp, &n.to_string());
            }
            x += 56.0 + 8.0;
        }
        let note = if n_racks <= 1 {
            "Il faut garder au moins un rack."
        } else if n_used == n_racks {
            "Tous les racks servent : choisis lequel retirer dans la Console."
        } else {
            "« − » et les raccourcis ne retirent que des racks vides, jamais un rack qui sert."
        };
        let f = regular(14.0);
        p.text(pos2(x0, y + 36.0 + 10.0 + 10.0), Align2::LEFT_CENTER, fit(&p, note, &f, r.width() - 28.0), f, ua::PALE);

        // La place qui reste : les racks, pour voir lesquels sont vides.
        let list = Rect::from_min_max(pos2(x0, r.top() + RACKS_H - 2.0), pos2(r.right() - 14.0, r.bottom() - 10.0));
        let rows = (list.height() / 38.0).max(0.0) as usize;
        let cols = (list.width() / 240.0) as usize;
        if rows == 0 || rows * cols < n_racks {
            return;
        }
        let cw = (list.width() - (cols - 1) as f32 * 8.0) / cols as f32;
        for (k, cfg) in self.rack.session.racks.iter().enumerate().take(n_racks) {
            let b = Rect::from_min_size(pos2(list.left() + (k % cols) as f32 * (cw + 8.0), list.top() + (k / cols) as f32 * 38.0), vec2(cw, 32.0));
            rack_plate(&p, b, &cfg.name, rack_color(cfg.color), if used[k] { "utilisé" } else { "vide" }, false);
            if !used[k] {
                p.rect_filled(b, 4.0, Color32::from_black_alpha(70));
            }
        }
    }

    // -----------------------------------------------------------------------
    // Plugins
    // -----------------------------------------------------------------------
    /// Dossiers où Rack Live cherche les plugins.
    fn folders_card(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let base = crate::vst::scan::search_paths(&[]);
        let extra = self.rack.session.extra_vst3_paths.clone();
        panel_title(&p, r, "DOSSIERS VST3", &(base.len() + extra.len()).to_string());
        let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);

        // Au pied : ajouter un dossier.
        let note = para(&p, "Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.", 13.0, ua::SOFT, x1 - x0);
        let ny = r.bottom() - 12.0 - note.size().y;
        p.galley(pos2(x0, ny), note, ua::SOFT);
        let ey = ny - 10.0 - 36.0;
        let ar = Rect::from_min_size(pos2(x1 - 94.0, ey), vec2(94.0, 36.0));
        let pr = Rect::from_min_size(pos2(ar.left() - 8.0 - 116.0, ey), vec2(116.0, 36.0));
        let er = Rect::from_min_max(pos2(x0, ey), pos2(pr.left() - 8.0, ey + 36.0));
        ua::well(&p, er, false);
        // Pourquoi le dossier n'a pas été ajouté, juste au-dessus du champ, jusqu'à la prochaine frappe.
        let wrong_h = if let Some(t) = &self.path_wrong {
            p.rect_stroke(er, 3.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
            let f = regular(13.0);
            p.text(pos2(x0, ey - 14.0), Align2::LEFT_CENTER, fit(&p, t, &f, x1 - x0), f, ua::RED_INK);
            24.0
        } else {
            0.0
        };
        if self.new_path.is_empty() {
            let eg = if cfg!(target_os = "macos") { "Exemple : /Volumes/Disque/VST3" } else { r"Exemple : D:\Plugins\VST3" };
            p.text(pos2(er.left() + 12.0, er.center().y), Align2::LEFT_CENTER, eg, regular(15.0), ua::SCALE_INK);
        }
        let mut enter = false;
        ui.scope_builder(UiBuilder::new().max_rect(er.shrink2(vec2(12.0, 6.0))), |ui| {
            let te = ui.add(
                egui::TextEdit::singleline(&mut self.new_path)
                    .frame(egui::Frame::NONE)
                    .font(regular(15.0))
                    .text_color(ua::LCD)
                    .desired_width(f32::INFINITY)
                    .align(egui::Align2::LEFT_CENTER),
            );
            enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if te.changed() {
                self.path_wrong = None;
            }
            te.widget_info(|| egui::WidgetInfo::text_edit(true, "", &self.new_path, "Dossier de plugins à ajouter"));
        });
        if dark_button(ui, pr, egui::Id::unique("reg_vst_pick"), "PARCOURIR…", true, 13.0).hint("Choisir le dossier dans l'ordinateur, puis chercher les plugins qu'il contient").clicked() {
            self.choisir_dossier();
        }
        let add = dark_button(ui, ar, egui::Id::unique("reg_vst_add"), "AJOUTER", true, 13.0).hint("Ajouter ce dossier, puis chercher les plugins qu'il contient").clicked();
        if (add || enter) && !self.new_path.trim().is_empty() {
            // Un chemin copié depuis l'Explorateur arrive entre guillemets.
            let path = self.new_path.trim().trim_matches('"').into();
            self.add_folder(path, actions);
        }

        const ROW: f32 = 44.0;
        let zone = Rect::from_min_max(pos2(x0, r.top() + HEAD), pos2(x1, ey - 10.0 - wrong_h));
        let full = (base.len() + extra.len()) as f32 * ROW;
        let mut remove = None;
        let out = ui.scope_builder(UiBuilder::new().max_rect(zone), |ui| {
            egui::ScrollArea::vertical().id_salt("reg_vst").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let (c, _) = ui.allocate_exact_size(vec2(ui.available_width(), full), Sense::hover());
                let p = ui.painter().clone();
                for (i, path) in base.iter().chain(&extra).enumerate() {
                    let b = Rect::from_min_size(pos2(c.left(), c.top() + i as f32 * ROW), vec2(c.width(), ROW - 6.0));
                    p.rect_filled(b, 5.0, ua::INK_S);
                    p.rect_stroke(b, 5.0, Stroke::new(1.0, ua::EDGE), egui::StrokeKind::Inside);
                    let text = path.display().to_string();
                    let right = if i < base.len() {
                        p.text(pos2(b.right() - 12.0, b.center().y), Align2::RIGHT_CENTER, "toujours lu", regular(13.0), ua::SOFT).left()
                    } else {
                        let k = i - base.len();
                        let xr = Rect::from_min_size(pos2(b.right() - 6.0 - 88.0, b.center().y - 14.0), vec2(88.0, 28.0));
                        if ua::button_ink(ui, xr, egui::Id::unique(("reg_vst_rm", k)), "RETIRER", REMOVE_INK, 13.0).hint(format!("Ne plus lire {text}")).clicked() {
                            remove = Some(k);
                        }
                        xr.left()
                    };
                    let f = FontId::new(15.0, strong());
                    p.text(pos2(b.left() + 12.0, b.center().y), Align2::LEFT_CENTER, fit(&p, &text, &f, right - 12.0 - b.left() - 12.0), f, ua::INK_D);
                }
            })
        });
        let track = Rect::from_min_max(pos2(r.right() - 7.0, zone.top()), pos2(r.right() - 3.0, zone.bottom()));
        ua::scroll_mark(&p, track, out.inner.state.clamped_offset().y, zone.height(), full);
        if let Some(k) = remove {
            let gone = self.rack.session.extra_vst3_paths.remove(k);
            self.rack.info(format!("Dossier retiré : {} · AJOUTER le remet", gone.display()));
            self.new_path = gone.display().to_string();
            self.rack.mark_dirty();
        }
    }

    /// Ajoute un dossier où chercher des plugins, ou dit pourquoi il ne l'est pas.
    pub(super) fn add_folder(&mut self, path: std::path::PathBuf, actions: &mut Vec<Action>) {
        let known = crate::vst::scan::search_paths(&self.rack.session.extra_vst3_paths);
        self.path_wrong = if !path.is_dir() {
            Some(format!("Ce dossier n'existe pas : {}", path.display()))
        } else if known.contains(&path) {
            Some("Ce dossier est déjà dans la liste".into())
        } else {
            None
        };
        if self.path_wrong.is_some() {
            return;
        }
        self.rack.info(format!("Dossier de plugins ajouté : {}", path.display()));
        self.rack.session.extra_vst3_paths.push(path);
        self.new_path.clear();
        self.rack.mark_dirty();
        actions.push(Action::Rescan(false));
    }

    /// Ce que l'analyse a trouvé, et les fichiers qu'elle a ignorés, avec la raison.
    fn found_card(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let ignored = self.cache.failures().len();
        let idle = self.scan_rx.is_none();
        found_title(&p, r, r.right() - if idle { 280.0 } else { 190.0 }, self.classes.len(), ignored);
        let mut x = r.right() - 10.0;
        if !idle {
            self.stop_scan(ui, Rect::from_min_size(pos2(x - 180.0, r.top() + 8.0), vec2(180.0, 30.0)));
        }
        for (all, t, w, hint) in [
            (true, "TOUT RESCANNER", 158.0, "Rescanne tous les fichiers, même ceux déjà connus"),
            (false, "ACTUALISER", 104.0, "Cherche les plugins installés depuis le dernier scan"),
        ] {
            let b = Rect::from_min_size(pos2(x - w, r.top() + 8.0), vec2(w, 30.0));
            if idle && dark_button(ui, b, egui::Id::unique(("reg_scan", all)), t, idle, 13.0).hint(hint).clicked() {
                actions.push(Action::Rescan(all));
            }
            x -= w + 8.0;
        }
        let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
        let mut y = r.top() + HEAD;
        if let Some((d, t, name)) = &self.scan_progress {
            ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x0, y), vec2(x1 - x0, 40.0))), |ui| {
                crate::ui::widgets::progress(ui, if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }, &format!("Scan des plugins : {d} sur {t} ({name})"));
            });
            y += 48.0;
        }
        let fails = self.cache.failures();
        let head = Rect::from_min_size(pos2(x0, y), vec2(x1 - x0, 24.0));
        let t = p.text(head.left_center(), Align2::LEFT_CENTER, "FICHIERS IGNORÉS", caps(13.0), ua::SOFT);
        p.text(pos2(t.right() + 8.0, t.center().y), Align2::LEFT_CENTER, fails.len().to_string(), caps(13.0), ua::SOFT);
        let zone = Rect::from_min_max(pos2(x0, head.bottom() + 6.0), pos2(x1, r.bottom() - 14.0));
        if fails.is_empty() {
            p.text(pos2(x0, zone.top() + 12.0), Align2::LEFT_CENTER, "Aucun : tous les plugins trouvés s'ouvrent.", regular(15.0), ua::PALE);
            return;
        }
        // Rangés par cause : une cause se règle d'un coup pour tous ses fichiers.
        let mut causes: Vec<(String, Vec<(&std::path::PathBuf, &String)>)> = Vec::new();
        for (path, tech) in fails.iter() {
            let why = crate::vst::scan::plain_reason(tech);
            match causes.iter_mut().find(|c| c.0 == why) {
                Some(c) => c.1.push((path, tech)),
                None => causes.push((why, vec![(path, tech)])),
            }
        }
        causes.sort_by_key(|c| std::cmp::Reverse(c.1.len()));
        const FILE: f32 = 30.0;
        let w = zone.width() - 24.0;
        let titles: Vec<_> = causes.iter().map(|c| para(&p, &c.0, 15.0, ua::INK_D, w - 40.0)).collect();
        let tall = |i: usize| titles[i].size().y + 20.0 + causes[i].1.len() as f32 * FILE + 6.0;
        let full = (0..causes.len()).map(|i| tall(i) + 10.0).sum::<f32>() - 10.0;
        let out = ui.scope_builder(UiBuilder::new().max_rect(zone), |ui| {
            egui::ScrollArea::vertical().id_salt("reg_fails").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let (c, _) = ui.allocate_exact_size(vec2(ui.available_width(), full), Sense::hover());
                let p = ui.painter().clone();
                let mut y = c.top();
                for (i, (why, files)) in causes.iter().enumerate() {
                    let b = Rect::from_min_size(pos2(c.left(), y), vec2(c.width(), tall(i)));
                    p.rect_filled(b, 5.0, ua::INK_S);
                    p.rect_stroke(b, 5.0, Stroke::new(1.0, ua::EDGE), egui::StrokeKind::Inside);
                    p.galley(b.min + vec2(12.0, 10.0), titles[i].clone(), ua::INK_D);
                    p.text(pos2(b.right() - 12.0, b.top() + 20.0), Align2::RIGHT_CENTER, files.len().to_string(), caps(15.0), ua::SOFT);
                    let mut fy = b.top() + titles[i].size().y + 20.0;
                    for (path, tech) in files {
                        let l = Rect::from_min_size(pos2(b.left() + 1.0, fy), vec2(b.width() - 2.0, FILE));
                        p.line_segment([l.left_top(), l.right_top()], Stroke::new(1.0, ua::EDGE));
                        let f = regular(14.0);
                        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
                        p.text(pos2(l.left() + 11.0, l.center().y), Align2::LEFT_CENTER, fit(&p, &name, &f, w), f, ua::PALE);
                        ui.interact(l, egui::Id::unique(("reg_fail", *path)), Sense::hover()).hint(format!("{name} · {why} · {} ({tech})", path.display()));
                        fy += FILE;
                    }
                    y = b.bottom() + 10.0;
                }
            })
        });
        let track = Rect::from_min_max(pos2(r.right() - 7.0, zone.top()), pos2(r.right() - 3.0, zone.bottom()));
        ua::scroll_mark(&p, track, out.inner.state.clamped_offset().y, zone.height(), full);
    }

    // -----------------------------------------------------------------------
    // Aide : premiers pas, raccourcis, version
    // -----------------------------------------------------------------------
    /// Du silence au concert, en cinq étapes cochées toutes seules ; en bas, la version et les liens.
    fn steps_card(&mut self, ui: &mut egui::Ui, r: Rect, gap: f32) {
        let foot = Rect::from_min_max(pos2(r.left(), r.bottom() - 104.0), r.max);
        let r = Rect::from_min_max(r.min, pos2(r.right(), foot.top() - gap));
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let s = &self.rack.session;
        let plugged = s.racks.iter().any(|c| c.on && !c.outs.is_empty()) && self.rack.chains.iter().any(|c| !c.plugins.is_empty());
        let heard = self.midi_deaf().len() < s.midi_bindings.len();
        let steps: [(&str, &str, bool, &str, View); 5] = [
            ("Choisis ta carte son", "Pilote, sortie et entrée, puis Appliquer.", self.rack.engine.running.is_some(), "CARTE SON", View::Settings),
            ("Ajoute tes plugins", "Double-clic dans la liste des plugins, ou glisse-les.", self.rack.chains.iter().any(|c| !c.plugins.is_empty()), "RACK", View::Rack),
            ("Branche tes racks", "Qui entre où, qui sort où : une case par canal.", plugged, "ROUTING", View::Routing),
            ("Capture tes scènes", "Règle le son, capture-le ; puis le suivant.", !s.snapshots.is_empty(), "SCÈNES", View::Show),
            ("Prends ta pédale", "Clique un bouton, touche la pédale : c'est appris.", heard, "MIDI", View::Midi),
        ];
        let done = steps.iter().filter(|s| s.2).count();
        panel_title(&p, r, "PREMIERS PAS", &format!("{done} / {}", steps.len()));
        let h = ((r.height() - HEAD - 10.0) / steps.len() as f32).min(112.0);
        let first = steps.iter().position(|s| !s.2);
        let mut go = None;
        for (i, (title, sub, ok, page, view)) in steps.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(r.left() + 14.0, r.top() + HEAD - 2.0 + i as f32 * h), vec2(r.width() - 28.0, h - 8.0));
            p.rect_filled(b, 5.0, ua::INK_S);
            p.rect_stroke(b, 5.0, if first == Some(i) { Stroke::new(2.0, LIT) } else { Stroke::new(1.0, ua::EDGE) }, egui::StrokeKind::Inside);
            let c = pos2(b.left() + 28.0, b.center().y);
            if ok {
                p.circle_filled(c, 14.0, ua::GREEN_BG);
                p.add(egui::Shape::line(vec![c + vec2(-6.0, 0.5), c + vec2(-2.0, 4.5), c + vec2(6.5, -5.0)], Stroke::new(2.5, ua::GREEN)));
            } else {
                p.circle_filled(c, 14.0, ua::RULE);
                p.text(c, Align2::CENTER_CENTER, (i + 1).to_string(), caps(16.0), LIT);
            }
            let br = Rect::from_min_size(pos2(b.right() - 10.0 - 116.0, b.center().y - 16.0), vec2(116.0, 32.0));
            if dark_button(ui, br, egui::Id::unique(("reg_step", i)), page, true, 13.0).hint(format!("{title} : ouvrir la page")).clicked() {
                go = Some(view);
            }
            let x = b.left() + 56.0;
            let (tf, sf) = (FontId::new(17.0, strong()), regular(14.0));
            let w = br.left() - 12.0 - x;
            p.text(pos2(x, b.center().y - 11.0), Align2::LEFT_CENTER, fit(&p, title, &tf, w), tf, LIT);
            p.text(pos2(x, b.center().y + 11.0), Align2::LEFT_CENTER, fit(&p, sub, &sf, w), sf, ua::PALE);
        }
        match go {
            Some(View::Settings) => self.settings_part = CARTE,
            Some(v) => self.view = v,
            None => {}
        }

        ua::dark_panel(&p, foot);
        card_title(&p, foot, "GAUDIO RACK LIVE", env!("CARGO_PKG_VERSION"), "Logiciel libre, GPL-3.0");
        let w = (foot.width() - 28.0 - 2.0 * 8.0) / 3.0;
        for (i, (t, url, hint)) in [
            ("NOUVEAUTÉS", "https://github.com/Kentaya25/gaudio-rack-live/releases", "Les versions et ce qu'elles changent, sur GitHub (s'ouvre dans ton navigateur)"),
            ("GAUDIO.PRO", "https://gaudio.pro", "Le site de Gaudio (s'ouvre dans ton navigateur)"),
            ("SOUTENIR", "https://paypal.me/GAmoureux", "Rack Live est gratuit ; un don aide à le faire avancer (s'ouvre dans ton navigateur)"),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::from_min_size(pos2(foot.left() + 14.0 + i as f32 * (w + 8.0), foot.bottom() - 14.0 - 36.0), vec2(w, 36.0));
            if dark_button(ui, b, egui::Id::unique(("reg_link", i)), t, true, 13.0).hint(hint).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    }

    /// Tout ce qui se fait au clavier et à la souris, par famille ; ou le sens des mots de l'appli.
    fn keys_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let which = egui::Id::unique("reg_help_words");
        let mut words = ui.data(|d| d.get_temp::<bool>(which)).unwrap_or(false);
        let bw = [118.0, 96.0];
        let mut x = r.left() + 10.0;
        for (i, (t, hint)) in [("RACCOURCIS", "Tout ce qui se fait au clavier et à la souris"), ("LES MOTS", "Rack, scène, bypass, trim, buffer… en une phrase")].into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(x, r.top() + 8.0), vec2(bw[i], 30.0));
            let on = words == (i == 1);
            if ua::button(ui, b, egui::Id::unique(("reg_help", i)), Label::Text(t), on.then_some(LIT), LIT_INK, true, 13.0).hint(hint).clicked() {
                words = i == 1;
                ui.data_mut(|d| d.insert_temp(which, words));
            }
            x = b.right() + 6.0;
        }
        if words {
            words_list(&p, r);
        } else {
            keys_list(&p, r);
        }
    }

    // -----------------------------------------------------------------------
    // Diagnostic et journal
    // -----------------------------------------------------------------------
    fn diag_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "DIAGNOSTIC", "");
        let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
        let w = x1 - x0;
        let g = para(&p, "Ce texte décrit le trajet du signal. Copie-le et envoie-le à la personne qui t'aide.", 14.0, ua::PALE, w);
        let mut y = r.top() + HEAD - 2.0;
        let gh = g.size().y;
        p.galley(pos2(x0, y), g, ua::PALE);
        y += gh + 10.0;
        let a = Rect::from_min_size(pos2(x0, y), vec2((w - 8.0) / 2.0, 36.0));
        // Relu une fois par seconde : il suit le son sans se reconstruire à chaque image.
        let id = egui::Id::unique("reg_diag_text");
        let now = ui.input(|i| i.time);
        let kept: Option<(f64, std::sync::Arc<str>)> = ui.data(|d| d.get_temp(id));
        let report = match kept {
            Some((t, s)) if now - t < 1.0 => s,
            _ => {
                let s: std::sync::Arc<str> = self.diag.report(&self.rack).into();
                ui.data_mut(|d| d.insert_temp(id, (now, s.clone())));
                s
            }
        };
        if ua::button(ui, a, egui::Id::unique("reg_diag_copy"), Label::Text("COPIER LE DIAGNOSTIC"), Some(LIT), LIT_INK, true, 13.0)
            .hint(format!("Copie le trajet du signal : colle-le avec {}+V", super::CTRL))
            .clicked()
        {
            ui.ctx().copy_text(self.diag.report(&self.rack));
            self.rack.info(format!("Diagnostic copié : colle-le avec {}+V", super::CTRL));
        }
        let b = a.translate(vec2(a.width() + 8.0, 0.0));
        if dark_button(ui, b, egui::Id::unique("reg_diag_save"), "ENREGISTRER SUR LE BUREAU", true, 13.0)
            .hint("Crée Gaudio-Rack-Live-diagnostic.txt, à joindre à ton message")
            .clicked()
        {
            // Essais : dans leur propre dossier, jamais sur le vrai Bureau.
            let dir = dirs::desktop_dir().filter(|_| !cfg!(test)).unwrap_or_else(config_dir);
            let path = dir.join("Gaudio-Rack-Live-diagnostic.txt");
            match std::fs::write(&path, self.diag.report(&self.rack)) {
                Ok(()) => {
                    self.rack.info(format!("Diagnostic enregistré : {}", path.display()));
                    // Dossier ouvert sur le fichier, prêt à être glissé.
                    show_file(&path);
                }
                Err(e) => self.rack.fail(format!("Enregistrement impossible : {e}")),
            }
        }
        let well = Rect::from_min_max(pos2(x0, a.bottom() + 10.0), pos2(x1, r.bottom() - 14.0));
        ua::well(&p, well, false);
        ui.scope_builder(UiBuilder::new().max_rect(well.shrink2(vec2(12.0, 8.0))), |ui| {
            let out = egui::ScrollArea::vertical().id_salt("reg_diag").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let g = para(ui.painter(), &report, 13.0, ua::PALE_TOP, ui.available_width() - 6.0);
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, ua::PALE);
            });
            let track = Rect::from_min_max(pos2(well.right() - 7.0, well.top() + 4.0), pos2(well.right() - 3.0, well.bottom() - 4.0));
            ua::scroll_mark(ui.painter(), track, out.state.clamped_offset().y, out.inner_rect.height(), out.content_size.y);
        });
    }

    /// Ce qui s'est passé depuis le lancement, le plus récent en haut.
    fn journal_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "JOURNAL", &self.rack.journal.len().to_string());
        let cb = Rect::from_min_size(pos2(r.right() - 10.0 - 90.0, r.top() + 8.0), vec2(90.0, 30.0));
        let mb = Rect::from_min_size(pos2(cb.left() - 8.0 - 176.0, r.top() + 8.0), vec2(176.0, 30.0));
        if dark_button(ui, mb, egui::Id::unique("reg_log_show"), "MONTRER LE FICHIER", true, 13.0).hint("Ouvrir le dossier de journal.txt").clicked() {
            show_file(&config_dir().join("journal.txt"));
        }
        if dark_button(ui, cb, egui::Id::unique("reg_log_copy"), "COPIER", true, 13.0).hint("Copier tout le journal").clicked() {
            let text: String = self.rack.journal.iter().map(|(t, m)| format!("{t}  {m}\n")).collect();
            ui.ctx().copy_text(text);
            self.rack.info(format!("Journal copié : colle-le avec {}+V", super::CTRL));
        }
        let room = Rect::from_min_max(pos2(r.left() + 14.0, r.top() + HEAD), pos2(r.right() - 14.0, r.bottom() - 14.0));
        // Des lignes entières, qui remplissent tout le puits : rien de coupé, le bas aligné sur le diagnostic.
        let row_h = (room.height() - 12.0) / ((room.height() - 12.0) / 26.0).floor().max(1.0);
        let well = room;
        ua::well(&p, well, false);
        let n = self.rack.journal.len();
        ui.scope_builder(UiBuilder::new().max_rect(well.shrink2(vec2(12.0, 6.0))), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let out = egui::ScrollArea::vertical().id_salt("reg_log").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show_rows(ui, row_h, n.max(1), |ui, rows| {
                let w = ui.available_width();
                if n == 0 {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                    ui.painter().text(rr.left_center(), Align2::LEFT_CENTER, "Rien pour l'instant", regular(14.0), SEC_INK);
                    return;
                }
                for (t, m) in self.rack.journal.iter().rev().skip(rows.start).take(rows.len()) {
                    let (rr, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                    let p = ui.painter();
                    p.text(rr.left_center(), Align2::LEFT_CENTER, t.get(..5).unwrap_or(t), regular(14.0), ua::SCALE_INK);
                    let f = regular(14.0);
                    let short = fit(p, m, &f, w - 62.0);
                    let cut = short != *m;
                    p.text(rr.left_center() + vec2(56.0, 0.0), Align2::LEFT_CENTER, short, f, ua::PALE_TOP);
                    if cut {
                        resp.hint(m.clone());
                    }
                }
            });
            let track = Rect::from_min_max(pos2(well.right() - 7.0, well.top() + 4.0), pos2(well.right() - 3.0, well.bottom() - 4.0));
            ua::scroll_mark(ui.painter(), track, out.state.clamped_offset().y, out.inner_rect.height(), out.content_size.y);
        });
    }
}

/// Les raccourcis, par famille.
fn keys_list(p: &Painter, r: Rect) {
    let ctrl = super::CTRL;
    let groups: [(&str, Vec<(Vec<String>, &str)>); 3] = [
        (
            "JOUER",
            vec![
                (vec!["Espace".into()], "GO, la scène suivante · Jouer, Scènes, Console"),
                (vec!["1 à 9".into()], "Une scène directement · mêmes pages"),
                (vec!["Flèches".into()], "Scène précédente, suivante · Jouer et Scènes"),
                (vec!["Page préc.".into(), "Page suiv.".into()], "Précédente, suivante · sur toutes les pages"),
                (vec!["F9".into()], "MUTE ALL, puis rétablir le son · partout"),
                (vec!["F11".into()], "Mode Jouer · Échap en sort, sauf verrouillé"),
                (vec!["A à Z".into()], "Ce que tu leur as assigné (page MIDI)"),
            ],
        ),
        (
            "RÉGLER",
            vec![
                (vec![format!("{ctrl}+Z"), format!("{ctrl}+Y")], "Annuler, rétablir"),
                (vec![format!("{ctrl}+S")], "Enregistrer tout de suite (sinon, c'est automatique)"),
                (vec![format!("{ctrl}+"), format!("{ctrl}−"), format!("{ctrl}+0")], "Taille du texte"),
                (vec!["Suppr".into()], "Retirer le plugin ou le câble choisi"),
                (vec!["F1 à F7".into()], "Les sept pages, dans l'ordre du menu"),
                (vec!["Tab".into(), "Flèches".into()], "Choisir un réglage, le bouger (Maj : plus fin)"),
            ],
        ),
        (
            "À LA SOURIS",
            vec![
                (vec!["Molette".into()], "Le volume ou le bouton sous la souris"),
                (vec!["Double-clic".into()], "Remettre à 0 dB ; ouvrir un plugin"),
                (vec!["Clic".into()], "Sur une valeur à fond noir : l'écrire au clavier"),
                (vec!["Clic droit".into()], "Le menu d'un rack, d'un plugin, d'une scène"),
            ],
        ),
    ];
    let n: usize = groups.iter().map(|g| g.1.len()).sum();
    let room = r.height() - HEAD - 10.0;
    let row = ((room - 3.0 * 24.0) / n as f32).clamp(23.0, 52.0);
    let head = ((room - n as f32 * row) / 3.0).clamp(24.0, 40.0);
    let mut y = r.top() + HEAD - 6.0;
    let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
    let kf = caps(13.0);
    // Les explications s'alignent après la plus large paire de touches.
    let kw = |k: &str| p.layout_no_wrap(k.to_string(), kf.clone(), LIT).size().x + 18.0;
    let col = groups.iter().flat_map(|g| &g.1).map(|(k, _)| k.iter().map(|k| kw(k)).sum::<f32>() + (k.len() - 1) as f32 * 6.0).fold(0.0, f32::max) + 16.0;
    for (title, lines) in &groups {
        p.text(pos2(x0, y + head - 12.0), Align2::LEFT_CENTER, *title, caps(13.0), ua::SOFT);
        y += head;
        for (keys, what) in lines {
            let cy = y + row / 2.0;
            p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, ua::RULE));
            let mut x = x0;
            for k in keys {
                let b = Rect::from_min_size(pos2(x, cy - 11.0), vec2(kw(k), 22.0));
                p.rect_filled(b, 4.0, ua::EDGE);
                p.rect_filled(b.shrink2(vec2(1.0, 1.0)).with_max_y(b.bottom() - 2.5), 3.0, ua::RAISED);
                p.text(b.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, k, kf.clone(), LIT);
                x = b.right() + 6.0;
            }
            let f = regular(14.0);
            p.text(pos2(x0 + col, cy), Align2::LEFT_CENTER, fit(&p, what, &f, x1 - x0 - col), f, ua::PALE);
            y += row;
        }
    }
}

/// Les mots de l'appli, une phrase chacun.
const WORDS: [(&str, &str); 17] = [
    ("Rack", "Une chaîne de plugins, de son entrée jusqu'à ses sorties."),
    ("Scène", "L'état de tes plugins à un moment, rappelé d'un geste."),
    ("GO", "Passe à la scène suivante."),
    ("Inserts", "Les plugins d'un rack, l'un après l'autre."),
    ("Bypass", "Le son passe sans être traité."),
    ("Mute", "Le rack ne sort plus ; ses plugins tournent toujours."),
    ("Safe", "Aucune scène ne touche ce plugin."),
    ("Trim", "Le volume à l'entrée du rack, avant ses plugins."),
    ("Phase (Ø)", "Retourne le signal : à essayer si deux micros s'annulent."),
    ("Send", "Ce qu'un rack envoie vers une sortie, avec son propre volume."),
    ("Dim", "Baisse tout de 20 dB, le temps de parler."),
    ("Clip", "Le son dépasse le maximum et sature : baisse le niveau."),
    ("Latence", "Le retard entre ton micro et la sortie."),
    ("Buffer", "Petit : moins de retard. Grand : moins de dropouts."),
    ("Dropout", "Un calcul arrivé trop tard : ça craque. Agrandis le buffer."),
    ("Align", "Sur une sortie, les racks rapides attendent le plus lent."),
    ("ASIO", "Le pilote des cartes son de studio : le moins de retard."),
];

fn words_list(p: &Painter, r: Rect) {
    let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
    let top = r.top() + HEAD + 4.0;
    let row = ((r.bottom() - 10.0 - top) / WORDS.len() as f32).clamp(28.0, 56.0);
    let (wf, tf) = (FontId::new(15.0, strong()), regular(14.0));
    let col = WORDS.iter().map(|(w, _)| p.layout_no_wrap(w.to_string(), wf.clone(), LIT).size().x).fold(0.0, f32::max) + 18.0;
    for (i, (word, what)) in WORDS.iter().enumerate() {
        let y = top + i as f32 * row;
        if i > 0 {
            p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, ua::RULE));
        }
        p.text(pos2(x0, y + row / 2.0), Align2::LEFT_CENTER, *word, wf.clone(), LIT);
        // Deux lignes au plus, serrées, quand la fenêtre est étroite.
        let g = p.layout(what.to_string(), tf.clone(), ua::PALE, x1 - x0 - col);
        p.galley(pos2(x0 + col, y + (row - g.size().y) / 2.0), g, ua::PALE);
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
    use super::{affichage, buffer_text, hz_text, waiting, AudioSettings, Fiche, CHOIX, RACKS_H};
    use super::{card_title, found_title};
    use crate::app::baie::{textes, HEAD};
    use eframe::egui::{pos2, vec2, Rect};

    /// Hauteurs utiles : 1200×640 avec le bandeau, sans, 1280×720, 1600×1000.
    const HAUTEURS: [f32; 4] = [490.0, 550.0, 630.0, 902.0];

    #[test]
    fn the_sound_card_part_fits_without_scrolling() {
        for h in HAUTEURS {
            // Une erreur sur trois lignes, la phrase d'ASIO sur deux.
            for (etat, note) in [(54.0, 0.0), (54.0, 48.0), (96.0, 48.0)] {
                let z = Fiche::of(h, etat, note);
                assert!(z.total(etat, note) <= h + 0.5, "{h} {etat}/{note} : {z:?} prend {}", z.total(etat, note));
                assert!(z.champ >= 30.0 && z.ecart >= 6.0 && z.bouton >= 36.0, "{h} {etat}/{note} : {z:?}");
            }
        }
    }

    #[test]
    fn the_display_part_fits_without_scrolling() {
        for h in HAUTEURS {
            for w in [1062.0f32, 1142.0, 1454.0, 1774.0] {
                for sub in [20.0, 40.0, 60.0] {
                    let (haut, mini) = affichage(h, w, sub);
                    assert!((HEAD + CHOIX + sub + mini + 12.0 - haut).abs() < 0.5, "{h}×{w} : {haut} pour {mini}");
                    assert!(haut + 12.0 + RACKS_H <= h + 0.5, "{h}×{w} : le haut prend {haut}");
                    assert!(mini >= 92.0, "{h}×{w} : petite console de {mini}");
                }
            }
        }
    }

    /// Écran de 1024 de large (MacBook en « texte plus grand ») : une note ou un compte ne passe
    /// jamais sur un titre ni sous un bouton.
    #[test]
    fn titles_never_run_into_each_other() {
        for w in [387.0, 420.0, 560.0, 700.0] {
            let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(w, 200.0));
            let t = textes(|p| card_title(p, r, "SIGNAL REÇU PAR CANAL", "", "Parle ou joue pour repérer le canal de ton micro"));
            assert!(t.iter().any(|(s, _)| s == "SIGNAL REÇU PAR CANAL"));
            for (i, (a, ra)) in t.iter().enumerate() {
                assert!(ra.right() <= r.right(), "{w} : {a}");
                for (b, rb) in &t[i + 1..] {
                    assert!(ra.right() + 6.0 <= rb.left() || rb.right() + 6.0 <= ra.left(), "{w} : « {a} » touche « {b} »");
                }
            }
            if w >= 560.0 {
                assert_eq!(t.len(), 2, "{w} : la note se lit quand il y a la place");
            }
            for left in [r.right() - 280.0, r.right() - 190.0] {
                for (s, q) in textes(|p| found_title(p, r, left, 349, 88)) {
                    assert!(q.right() + 6.0 <= left, "{w} : « {s} » passe sous les boutons");
                }
            }
        }
        let large = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 200.0));
        assert!(textes(|p| found_title(p, large, 420.0, 349, 88)).iter().any(|(s, _)| s == "349 trouvés · 88 ignorés"));
    }

    #[test]
    fn a_changed_sound_card_waits_for_apply() {
        let now = AudioSettings::default();
        assert!(!waiting(&now, &now));
        assert!(!waiting(&AudioSettings { autostart: !now.autostart, ..now.clone() }, &now), "enregistré tout seul");
        assert!(waiting(&AudioSettings { buffer: 512, ..now.clone() }, &now));
        assert!(waiting(&AudioSettings { output: Some("Autre".into()), ..now.clone() }, &now));
        assert!(waiting(&AudioSettings { input: None, ..now.clone() }, &now));
        assert!(!waiting(&AudioSettings { in_l: 4, out_r: 7, ..now.clone() }, &now), "canaux d'une vieille version : invisibles ici");
    }

    #[test]
    fn settings_read_like_the_mockup() {
        assert_eq!(hz_text(48_000), "48 000 Hz");
        assert_eq!(hz_text(44_100), "44 100 Hz");
        assert_eq!(hz_text(0), "Auto (celle du périphérique)");
        assert_eq!(buffer_text(128, 48_000), "128 échantillons (2,7 ms)");
        assert_eq!(buffer_text(0, 48_000), "Auto (pilote)");
    }
}
