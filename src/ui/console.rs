//! Page Console façon Universal Audio (maquettes validées le 21/12) : une tranche en argent
//! par rack (entrée, chaîne, départs, sortie, fader), une tranche anthracite par sortie
//! utilisée, le maître en noir avec un vrai fader. En haut, au choix dans Réglages : le
//! conducteur des scènes (A), la bande d'état (C, par défaut) ou rien (B). En bas : la carte son et l'aide de l'élément survolé.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Painter, Rect, RichText, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::ua::{self, caps, hex, Label};
use super::{Action, App, View};
use crate::control::{self, Target};
use crate::engine;
use crate::rack::pair_label;
use crate::session::{toggle_out, ConsoleTop, OutPair};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{Hint, MeterState};

pub(super) const NAV_W: f32 = 118.0;
const STRIP_W: f32 = 160.0;
const ADD_W: f32 = 44.0;
const OUT_W: f32 = 150.0;
const MASTER_W: f32 = 286.0;
const TITLE_H: f32 = 40.0;
const BAND_H: f32 = 66.0;
pub(super) const INFO_H: f32 = 30.0;
const COLOR_H: f32 = 5.0;
const LABEL_H: f32 = 34.0;
const MIN_FADER: f32 = 150.0;
/// Bas d'une tranche sans le fader : marges, sortie, Solo / Muet.
const FOOT_H: f32 = 10.0 + 26.0 + 9.0 + 28.0 + 10.0;
/// Avec le fader : les écarts et l'afficheur du volume.
const FADER_EXTRA: f32 = 9.0 + 9.0 + 24.0;
/// Le menu de gauche ne se replie pas en dessous.
/// Hauteur de la barre de défilement des racks, sous les tranches.
const SB_H: f32 = 16.0;
/// Racks par banque (menu de gauche de la Console).
const BANK: usize = 8;
/// Éclairage neutre (page affichée, Mono, Atténuer, Alignée).
pub(super) const LIT: Color32 = hex(0xF4F5F6);
pub(super) const LIT_INK: Color32 = hex(0x101113);

fn entree_h() -> f32 {
    9.0 + 26.0 + 8.0 + 50.0 + 10.0
}
fn chain_h(rows: usize) -> f32 {
    24.0 + 16.0 + rows as f32 * 26.0 + rows.saturating_sub(1) as f32 * 4.0
}
fn departs_h(n: usize) -> f32 {
    24.0 + 18.0 + n as f32 * 36.0 + n.saturating_sub(1) as f32 * 8.0
}
/// Haut du maître : Mono et Atténuer, Couper tout, scène et GO, charge.
fn master_top_h(with_scene: bool) -> f32 {
    12.0 + 30.0 + 12.0 + 52.0 + if with_scene { 12.0 + 83.0 + 12.0 + 84.0 } else { 0.0 } + 12.0 + 38.0
}
fn master_fixed(with_scene: bool) -> f32 {
    COLOR_H + 24.0 + master_top_h(with_scene) + 10.0 + 9.0 + 24.0 + 10.0 + LABEL_H
}

/// Encre du nom sur l'étiquette : blanc sur magenta, bleu et violet.
fn label_ink(color: usize) -> Color32 {
    match color % crate::rack::RACK_COLORS {
        1 | 4 | 6 => Color32::WHITE,
        _ => hex(0x0B0B0C),
    }
}

fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn ms_text(samples: u32, rate: u32) -> String {
    if samples == 0 {
        "0 ms".into()
    } else {
        format!("+{:.1} ms", samples as f32 * 1000.0 / rate.max(1) as f32).replace('.', ",")
    }
}

/// Hauteurs des parties des tranches, communes à toutes pour que les faders s'alignent.
#[derive(Clone, Copy)]
struct Layout {
    show: [bool; 4],
    rows: usize,
    sends: usize,
    fh: f32,
}

impl Layout {
    fn fixed(&self) -> f32 {
        COLOR_H
            + LABEL_H
            + FOOT_H
            + if self.show[0] { entree_h() } else { 0.0 }
            + if self.show[1] { chain_h(self.rows) } else { 0.0 }
            + if self.show[2] { departs_h(self.sends) } else { 0.0 }
            + if self.show[3] { FADER_EXTRA } else { 0.0 }
    }
}

/// Colonnes qui défilent entre le menu et le maître.
#[derive(Clone, Copy)]
enum Col {
    Rack(usize),
    Add,
    Out(OutPair),
}

impl App {
    fn layout(&self, h: f32) -> Layout {
        let show = self.rack.session.console_show;
        let sends = self.rack.session.racks.iter().map(|r| r.outs.len()).max().unwrap_or(0).max(2);
        let mut l = Layout { show, rows: 6, sends, fh: 0.0 };
        if show[3] {
            // Peu de hauteur : moins de lignes de plugins avant de réduire le fader.
            while l.rows > 3 && h - l.fixed() < 190.0 {
                l.rows -= 1;
            }
            l.fh = (h - l.fixed()).max(MIN_FADER);
        } else if show[1] {
            // Sans fader, la chaîne prend la place.
            let spare = h - l.fixed();
            if spare > 30.0 {
                l.rows += (spare / 30.0) as usize;
            }
        }
        l
    }

    /// Entrées proposées : chaque canal seul, puis les paires stéréo.
    pub(super) fn input_choices(&self) -> Vec<(usize, usize)> {
        let (n_in, _) = self.channel_counts();
        let mut v: Vec<(usize, usize)> = (0..n_in).map(|j| (j, j)).collect();
        v.extend((0..n_in / 2).map(|j| (2 * j, 2 * j + 1)));
        v
    }

    /// Sorties utilisées par au moins un rack, une par tranche (voir `Session::strips`).
    pub(super) fn used_outputs(&self) -> Vec<OutPair> {
        self.rack.session.strips()
    }

    /// Choix de sorties : une ligne par paire de la carte, à prendre en stéréo ou canal par canal
    /// en mono, puis les sorties Windows (`windows`). `extra` : sorties à montrer même si la carte ne les a pas.
    /// `state` : la case est-elle allumée, et pourquoi elle ne se clique pas ; `tip` : son aide.
    /// Renvoie la sortie cliquée.
    pub(super) fn out_picker(
        &self,
        ui: &mut egui::Ui,
        title: &str,
        extra: &[OutPair],
        windows: bool,
        state: &dyn Fn(&OutPair) -> (bool, Option<&'static str>),
        tip: &dyn Fn(&OutPair, bool) -> String,
    ) -> Option<OutPair> {
        const W: f32 = 344.0;
        const ROW: f32 = 34.0;
        // Colonnes : le nom, STÉRÉO, puis les deux canaux en MONO ; à droite, le repère de défilement.
        const ST_W: f32 = 84.0;
        const MO_W: f32 = 44.0;
        let xs = [W - 12.0 - 2.0 * MO_W - 6.0 - 6.0 - ST_W, W - 12.0 - 2.0 * MO_W - 6.0, W - 12.0 - MO_W];
        let (_, n_out) = self.channel_counts();
        let mut rows: Vec<(String, Vec<(usize, OutPair)>)> = Vec::new();
        for j in 0..n_out.div_ceil(2) {
            let (l, r) = (2 * j, 2 * j + 1);
            rows.push(if r < n_out {
                (format!("Carte {}", pair_label(l, r)), vec![(0, OutPair { l, r }), (1, OutPair::mono(l)), (2, OutPair::mono(r))])
            } else {
                (format!("Carte {}", l + 1), vec![(1, OutPair::mono(l))])
            });
        }
        for o in extra {
            if o.micro_place().is_none() && !rows.iter().any(|r| r.1.iter().any(|c| c.1 == *o)) {
                rows.push((format!("{} · absente", self.out_name(o)), vec![(if o.is_mono() { 1 } else { 0 }, *o)]));
            }
        }
        if windows {
            rows.extend(self.rack.micros.iter().map(|m| OutPair::micro(m.info.place)).map(|o| (self.out_name(&o), vec![(0, o)])));
        }

        ui.set_width(W);
        ui.add_space(2.0);
        let (hr, _) = ui.allocate_exact_size(vec2(W, 18.0), Sense::hover());
        let hf = caps(11.0);
        let hc = hex(0x8C9096);
        let p = ui.painter();
        p.text(hr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(p, title, &hf, xs[0] - 16.0), hf.clone(), hc);
        p.text(pos2(hr.left() + xs[0] + ST_W / 2.0, hr.center().y), Align2::CENTER_CENTER, "STÉRÉO", hf.clone(), hc);
        p.text(pos2(hr.left() + xs[1] + MO_W + 3.0, hr.center().y), Align2::CENTER_CENTER, "MONO", hf, hc);
        ui.add_space(2.0);

        // À l'ouverture, la liste se place sur la première sortie allumée.
        let seen_id = ui.scope_id().with("out_picker_seen");
        let pass = ui.ctx().cumulative_pass_nr();
        let (last, first) = ui.data(|d| d.get_temp::<(u64, u64)>(seen_id)).filter(|(last, _)| last + 2 >= pass).unwrap_or((pass, pass));
        ui.data_mut(|d| d.insert_temp(seen_id, (pass.max(last), first)));
        let opening = pass < first + 3;

        let full_h = rows.len() as f32 * ROW;
        let list_h = full_h.min((ui.ctx().content_rect().height() * 0.55).clamp(6.0 * ROW, 13.0 * ROW));
        let mut clicked = None;
        let out = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("out_picker").min_scrolled_height(list_h).max_height(list_h).show(ui, |ui| {
                for (name, cells) in &rows {
                    let (rr, _) = ui.allocate_exact_size(vec2(W, ROW), Sense::hover());
                    let nf = FontId::new(14.0, strong());
                    let any = cells.iter().any(|(_, o)| state(o).0);
                    let p = ui.painter().clone();
                    p.text(rr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(&p, name, &nf, xs[0] - 16.0), nf.clone(), if any { ua::LCD } else { hex(0xC3C5C9) });
                    if any && opening && list_h < full_h && ui.data(|d| d.get_temp::<u64>(seen_id.with("to"))) != Some(first) {
                        ui.scroll_to_rect(rr, Some(egui::Align::Center));
                        if pass > first {
                            ui.data_mut(|d| d.insert_temp(seen_id.with("to"), first));
                        }
                    }
                    for (col, o) in cells {
                        let (on, blocked) = state(o);
                        let c = Rect::from_min_size(pos2(rr.left() + xs[*col], rr.center().y - 14.0), vec2(if *col == 0 { ST_W } else { MO_W }, 28.0));
                        let resp = ui.interact(c, egui::Id::unique(("out_cell", title, o.l, o.r)), if blocked.is_some() { Sense::hover() } else { Sense::click() });
                        let kind = if o.micro_place().is_some() { "" } else if o.is_mono() { " mono" } else { " stéréo" };
                        let full = format!("{}{kind}", self.out_name(o));
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, blocked.is_none(), on, &full));
                        if on {
                            ua::vgrad_rounded(&p, c, hex(0xF23DA6), ua::MAGENTA);
                        } else {
                            p.rect_filled(c, 4.0, if blocked.is_none() && resp.hovered() { hex(0x3A3D42) } else { hex(0x2A2C30) });
                            p.rect_stroke(c, 4.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
                        }
                        let ink = if on { Color32::WHITE } else if blocked.is_some() { hex(0x5C6066) } else { hex(0xC3C5C9) };
                        let label = if o.micro_place().is_some() { self.out_short(o) } else { pair_label(o.l, o.r) };
                        p.text(c.center(), Align2::CENTER_CENTER, label, FontId::new(13.0, strong()), ink);
                        let resp = resp.hint(blocked.map(str::to_string).unwrap_or_else(|| tip(o, on)));
                        if resp.clicked() {
                            clicked = Some(*o);
                        }
                    }
                }
            })
        });
        let view = out.inner.inner_rect;
        let track = Rect::from_min_max(pos2(view.left() + W - 4.0, view.top() + 2.0), pos2(view.left() + W - 1.0, view.bottom() - 2.0));
        ua::scroll_mark(ui.painter(), track, out.inner.state.clamped_offset().y, list_h, full_h);
        clicked
    }

    /// « Carte 1-2 », « Sortie Windows ».
    pub(super) fn out_name(&self, o: &OutPair) -> String {
        match o.micro_place() {
            None => format!("Carte {}", pair_label(o.l, o.r)),
            Some(_) => self.rack.out_label(o),
        }
    }

    /// Nom court dans le sélecteur de sortie : « 1-2 », « WIN ».
    fn out_short(&self, o: &OutPair) -> String {
        match o.micro_place() {
            None if o.is_mono() => format!("{} mono", o.l + 1),
            None => pair_label(o.l, o.r),
            Some(_) => self.rack.out_label(o).replace("Sortie Windows", "WIN").replace("WIN absente", "WIN ?"),
        }
    }

    /// Ce qu'il y a derrière la sortie : la carte son, ou le nom du micro dans les applis.
    pub(super) fn out_desc(&self, o: &OutPair) -> String {
        match o.micro_place() {
            None => match &self.rack.engine.running {
                Some(n) => n.out_device.clone(),
                None => self.rack.session.audio.output.clone().unwrap_or_else(|| "carte son".into()),
            },
            Some(k) => self.rack.micros.iter().find(|m| m.info.place == k).map(|m| m.info.nom.clone()).unwrap_or_else(|| "absente".into()),
        }
    }

    fn card_rate(&self) -> u32 {
        self.rack.engine.running.as_ref().map(|n| n.sample_rate).unwrap_or(self.rack.session.audio.sample_rate).max(1)
    }

    /// Scène suivie à chaque image : la durée du concert part du premier rappel de scène.
    pub(super) fn track_show(&mut self) {
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        match self.show_seen {
            None => self.show_seen = Some(active),
            Some(prev) if prev != active => {
                self.show_seen = Some(active);
                if active.is_some() && self.show_start.is_none() {
                    self.show_start = Some(Instant::now());
                }
            }
            _ => {}
        }
        if self.scene_since.map(|(k, _)| k) != Some(active) {
            self.scene_since = Some((active, Instant::now()));
        }
    }

    /// Vu-mètres des sorties (après leur volume) et du maître (la plus forte des sorties).
    pub(super) fn feed_output_meters(&mut self) {
        // Chaque crête ne se lit qu'une fois (elle repart de zéro) ; plusieurs vu-mètres s'en servent.
        let m = &self.rack.engine.meters;
        let peaks: Vec<f32> = m.bus_peak.iter().map(engine::take_peak).collect();
        let pk = |ch: usize| engine::bus_slot(ch).map_or(0.0, |s| peaks[s]);
        let mut outs: Vec<OutPair> = Vec::new();
        for o in self.rack.session.racks.iter().flat_map(|r| &r.outs) {
            if !outs.contains(o) {
                outs.push(*o);
            }
        }
        self.out_meters.retain(|k, _| outs.iter().any(|o| (o.l, o.r) == *k));
        let (mut ml, mut mr) = (0.0f32, 0.0f32);
        for o in outs {
            let (a, b) = (pk(o.l), pk(o.r));
            let st = self.out_meters.entry((o.l, o.r)).or_default();
            st[0].feed(a);
            st[1].feed(b);
            ml = ml.max(a);
            mr = mr.max(b);
        }
        self.master_meters[0].feed(ml);
        self.master_meters[1].feed(mr);

        // Réglages : tous les canaux de sortie de la carte. « Couper tout » : rien ne part.
        let n = self.rack.engine.running.as_ref().map_or(0, |n| n.out_channels as usize).min(engine::MAX_CARD_OUT);
        let cut = self.rack.engine.controls.mute.load(Ordering::Relaxed);
        self.card_out.resize_with(n, MeterState::default);
        for (st, v) in self.card_out.iter_mut().zip(&peaks) {
            st.feed(if cut { 0.0 } else { *v });
        }
        if let Some(r) = &self.rack.engine.running {
            self.card_channels = (if r.in_device.is_some() { r.in_channels as usize } else { 0 }, r.out_channels as usize);
        }
    }

    // -----------------------------------------------------------------------
    // Page
    // -----------------------------------------------------------------------
    /// Pages au style UA (Console, Rack, Scènes, Routing, MIDI) : barre de titre, barre d'infos, puis la page.
    pub(super) fn ua_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::top("ua_title")
            .exact_size(TITLE_H)
            .frame(Frame::NONE.fill(ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| if self.learn_all { self.learn_band(ui) } else { self.ua_title(ui, actions) });
        egui::Panel::bottom("ua_info")
            .exact_size(INFO_H)
            .frame(Frame::NONE.fill(ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| self.ua_info(ui));
        egui::CentralPanel::default().frame(Frame::NONE.fill(hex(0x141517))).show(ui, |ui| match self.view {
            View::Rack => self.baie_body(ui, actions),
            View::Show => self.scenes_body(ui, actions, false),
            View::Routing => self.routing(ui, actions),
            View::Midi => self.midi_page(ui, actions),
            View::Projects => self.projets_page(ui, actions),
            View::Settings => self.settings_page(ui, actions),
            _ => self.ua_body(ui, actions),
        });
    }

    /// Barre de titre : la marque, puis l'état de l'audio (menu : réglages, diagnostic, marche).
    fn ua_title(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let c = pos2(r.left() + 26.0, r.center().y);
        for (d, col) in [(vec2(-3.5, -2.0), ua::CYAN), (vec2(3.5, -2.0), ua::MAGENTA), (vec2(0.0, 3.5), ua::YELLOW)] {
            p.circle_filled(c + d, 7.0, col.gamma_multiply(0.85));
        }
        let marque = p.text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, "Rack Live", FontId::new(14.0, strong()), ua::LCD);
        self.projet_barre(ui, (marque.right() + 14.0).max(r.left() + 114.0), actions);

        let running = self.rack.engine.running.is_some();
        let txt = if running { "AUDIO EN MARCHE" } else { "AUDIO ARRÊTÉ" };
        let f = caps(12.0);
        let tw = p.layout_no_wrap(txt.to_string(), f.clone(), ua::INK_D2).size().x;
        let ar = Rect::from_min_max(pos2(r.right() - 12.0 - tw - 34.0, r.top() + 6.0), pos2(r.right() - 8.0, r.bottom() - 6.0));
        let resp = ui.interact(ar, egui::Id::unique("ua_audio"), Sense::click());
        if resp.hovered() {
            p.rect_filled(ar, 4.0, Color32::from_white_alpha(12));
        }
        ua::led(&p, pos2(ar.left() + 12.0, ar.center().y), 4.0, if running { ua::GREEN } else { ua::RED }, true);
        p.text(pos2(ar.left() + 24.0, ar.center().y), Align2::LEFT_CENTER, txt, f, ua::INK_D2);
        let resp = resp.hint("Réglages et diagnostic, démarrer ou arrêter l'audio");
        egui::Popup::menu(&resp).show(|ui| {
            if ui.button("Réglages et diagnostic…").clicked() {
                self.open_settings();
            }
            ui.separator();
            if running {
                if ui.button("Arrêter l'audio").clicked() {
                    actions.push(Action::StopAudio);
                }
            } else if ui.button("Démarrer l'audio").clicked() {
                self.rack.session.audio.autostart = true;
                actions.push(Action::StartAudio);
            }
        });
    }

    /// Barre du bas : carte, fréquence, tampon, latence ; à droite l'aide ou le dernier message.
    pub(super) fn ua_info(&mut self, ui: &mut egui::Ui) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, Color32::BLACK));
        let items: Vec<(&str, String)> = match &self.rack.engine.running {
            Some(n) => {
                let buf = match n.buffer {
                    cpal::BufferSize::Fixed(b) => Some(b),
                    cpal::BufferSize::Default => None,
                };
                vec![
                    ("CARTE", format!("{} · {}", n.out_device, self.rack.session.audio.host)),
                    ("FRÉQUENCE", format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ",")),
                    ("TAMPON", buf.map(|b| b.to_string()).unwrap_or_else(|| "auto".into())),
                    ("LATENCE", buf.map(|b| format!("{:.1} ms", b as f32 * 1000.0 / n.sample_rate as f32).replace('.', ",")).unwrap_or_else(|| "—".into())),
                ]
            }
            None => vec![("CARTE", "audio arrêté".into())],
        };
        let mut x = r.left() + 14.0;
        for (k, v) in items {
            let kr = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, k, caps(11.0), hex(0x6F737A));
            let vr = p.text(pos2(kr.right() + 8.0, r.center().y), Align2::LEFT_CENTER, v, FontId::new(13.0, strong()), hex(0xD9DADD));
            x = vr.right() + 18.0;
        }
        let (txt, col) = match &self.hint {
            Some(h) => (h.clone(), ua::LCD),
            None => match self.rack.log.last() {
                Some((t, m)) if t.elapsed() < Duration::from_secs(8) => (m.clone(), ua::LCD),
                _ => ("Survole un réglage pour voir ce qu'il fait".to_string(), hex(0x8C9096)),
            },
        };
        let avail = r.right() - 14.0 - x;
        if avail > 80.0 {
            let f = FontId::new(12.0, egui::FontFamily::Proportional);
            p.text(pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, fit(&p, &txt, &f, avail), f, col);
        }
    }

    fn ua_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let top = self.rack.session.console_top;
        let band_h = if top == ConsoleTop::Rien { 0.0 } else { BAND_H };
        // En A, la scène et GO passent en haut : le maître ne les montre plus.
        let with_scene = top != ConsoleTop::Scenes;
        let band = Rect::from_min_size(area.min, vec2(area.width(), band_h));
        let body = Rect::from_min_max(pos2(area.left(), band.bottom()), area.max);
        let l0 = self.layout(body.height());
        let need = (l0.fixed() + if l0.show[3] { MIN_FADER } else { 0.0 }).max(master_fixed(with_scene) + MIN_FADER);

        let n = self.rack.chains.len();
        let outs = self.used_outputs();
        let mid_w = (body.width() - NAV_W - MASTER_W).max(0.0);
        let racks_w = n as f32 * STRIP_W + ADD_W;
        // Les sorties restent fixes, collées au maître, comme sur une console ; les racks défilent
        // à gauche (au moins deux tranches visibles : au-delà, les sorties défilent entre elles).
        let outs_all = outs.len() as f32 * OUT_W;
        let outs_w = outs_all.min((mid_w - 2.0 * STRIP_W).max(OUT_W).min(mid_w));
        let view_w = (mid_w - outs_w).max(0.0);
        let sb = if racks_w > view_w + 0.5 { SB_H } else { 0.0 };
        // La barre de défilement des racks reste en bas de la fenêtre, même quand la page défile.
        let h = (body.height() - sb).max(need).floor();
        let hs = h;
        let l = self.layout(hs);
        let mut cols: Vec<(Col, f32, f32)> = (0..n).map(|k| (Col::Rack(k), k as f32 * STRIP_W, STRIP_W)).collect();
        cols.push((Col::Add, n as f32 * STRIP_W, ADD_W));
        let out_cols: Vec<(Col, f32, f32)> = outs.iter().enumerate().map(|(j, o)| (Col::Out(*o), j as f32 * OUT_W, OUT_W)).collect();
        let max_off = (racks_w - view_w).max(0.0);
        let want = self.ua_scroll_to.take().map(|x| x.clamp(0.0, max_off));

        let mut x_off = 0.0;
        let mut o_off = 0.0;
        // Le menu de gauche reste en place ; les tranches défilent quand la fenêtre est basse.
        let nav_r = Rect::from_min_size(body.min, vec2(NAV_W, body.height()));
        self.ua_nav(ui, nav_r, actions, true);
        let content = Rect::from_min_max(pos2(nav_r.right(), body.top()), body.max);
        let strips = Rect::from_min_max(content.min, pos2(content.right(), content.bottom() - sb));
        ui.scope_builder(UiBuilder::new().max_rect(strips), |ui| {
            egui::ScrollArea::vertical().id_salt("ua_v").auto_shrink([false, false]).show(ui, |ui| {
                let (full, _) = ui.allocate_exact_size(vec2(content.width(), h), Sense::hover());
                let master_r = Rect::from_min_max(pos2(full.right() - MASTER_W, full.top()), pos2(full.right(), full.top() + hs));
                let view = Rect::from_min_size(full.min, vec2(view_w, hs));
                let outs_r = Rect::from_min_max(pos2(view.right(), full.top()), pos2(master_r.left(), full.top() + hs));
                self.ua_master(ui, master_r, &l, with_scene, actions);
                x_off = ui
                    .scope_builder(UiBuilder::new().max_rect(view), |ui| {
                        let mut sa = egui::ScrollArea::horizontal()
                            .id_salt("ua_h")
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
                        if let Some(x) = want {
                            sa = sa.horizontal_scroll_offset(x);
                        }
                        sa.show(ui, |ui| {
                            let (cr, _) = ui.allocate_exact_size(vec2(racks_w.max(view.width()), hs), Sense::hover());
                            for (col, x, w) in &cols {
                                let r = Rect::from_min_size(pos2(cr.left() + x, cr.top()), vec2(*w, hs));
                                match *col {
                                    Col::Rack(k) => self.ua_strip(ui, k, r, &l, actions),
                                    Col::Add => self.ua_add_col(ui, r, actions),
                                    Col::Out(_) => {}
                                }
                            }
                        })
                        .state
                        .clamped_offset()
                        .x
                    })
                    .inner;
                if outs_w > 0.0 {
                    o_off = ui
                        .scope_builder(UiBuilder::new().max_rect(outs_r), |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt("ua_outs")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let (cr, _) = ui.allocate_exact_size(vec2(outs_all.max(outs_r.width()), hs), Sense::hover());
                                    for (col, x, w) in &out_cols {
                                        if let Col::Out(o) = *col {
                                            self.ua_out_strip(ui, o, Rect::from_min_size(pos2(cr.left() + x, cr.top()), vec2(*w, hs)), &l, actions);
                                        }
                                    }
                                })
                                .state
                                .clamped_offset()
                                .x
                        })
                        .inner;
                }
            });
        });
        // Sous les tranches : la barre de défilement des racks, et un fond sombre ailleurs.
        if sb > 0.0 {
            let row = Rect::from_min_max(pos2(content.left(), strips.bottom()), content.max);
            ui.painter().rect_filled(row, 0.0, hex(0x0E0F10));
            let bar = Rect::from_min_max(row.min, pos2(row.left() + view_w, row.bottom()));
            if let Some(x) = self.ua_scrollbar(ui, bar, x_off, racks_w, view_w) {
                self.ua_scroll_to = Some(x);
            }
        }
        self.ua_x_off = x_off;
        if top == ConsoleTop::Scenes {
            self.ua_cues(ui, band, actions);
        } else if band_h > 0.0 {
            self.ua_band(ui, band, x_off, &cols, view_w, o_off, &out_cols);
        }
    }

    /// Barre de défilement des racks, sous les tranches : rend le décalage voulu si on la touche.
    fn ua_scrollbar(&mut self, ui: &mut egui::Ui, bar: Rect, off: f32, content: f32, view: f32) -> Option<f32> {
        let p = ui.painter().clone();
        let track = bar.shrink2(vec2(6.0, 3.0));
        p.rect_filled(track, 4.0, hex(0x1B1C1E));
        p.rect_stroke(track, 4.0, Stroke::new(1.0, hex(0x2A2C30)), egui::StrokeKind::Inside);
        let max_off = (content - view).max(1.0);
        let hw = (track.width() * view / content).max(48.0).min(track.width());
        let room = (track.width() - hw).max(1.0);
        let hx = track.left() + room * (off / max_off).clamp(0.0, 1.0);
        let handle = Rect::from_min_size(pos2(hx, track.top()), vec2(hw, track.height()));
        let resp = ui.interact(bar, egui::Id::unique("ua_hbar"), Sense::click_and_drag());
        let on_handle = resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|q| handle.expand2(vec2(0.0, 4.0)).contains(q));
        let lit = resp.dragged() || (resp.hovered() && on_handle);
        ua::vgrad_rounded(&p, handle, if lit { hex(0x8C9096) } else { hex(0x6A6D72) }, if lit { hex(0x6A6D72) } else { hex(0x4A4D52) });
        let first = (off / STRIP_W).round() as usize + 1;
        let last = (((off + view) / STRIP_W).floor() as usize).min(self.rack.chains.len()).max(first);
        let resp = resp.hint(format!("Racks {first} à {last} sur {} · glisse pour voir les autres, ou choisis une banque à gauche", self.rack.chains.len()));
        if resp.dragged() {
            let dx = resp.drag_delta().x;
            if dx != 0.0 {
                return Some((off + dx * max_off / room).clamp(0.0, max_off));
            }
        } else if resp.clicked() {
            if let Some(q) = resp.interact_pointer_pos() {
                if q.x < handle.left() {
                    return Some((off - view).max(0.0));
                } else if q.x > handle.right() {
                    return Some((off + view).min(max_off));
                }
            }
        }
        None
    }

    // -----------------------------------------------------------------------
    // Conducteur des scènes (A)
    // -----------------------------------------------------------------------
    /// Les scènes autour de celle en cours (passée, en cours, suivante…), Précédente et GO.
    fn ua_cues(&mut self, ui: &mut egui::Ui, band: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(band, 0.0, ua::BAR_BG);
        p.line_segment([band.left_bottom(), band.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let cy = band.center().y;
        p.text(pos2(band.left() + 18.0, cy), Align2::LEFT_CENTER, "SCÈNES", caps(12.0), hex(0x8C9096));
        let n = self.rack.session.snapshots.len();
        let active = self.rack.session.active_snapshot.filter(|a| *a < n);
        let next = control::next_scene(active, n);
        let prev = control::previous_scene(active, n);

        // GO, puis Précédente, à droite.
        let gr = Rect::from_min_size(pos2(band.right() - 10.0 - 190.0, cy - 25.0), vec2(190.0, 50.0));
        let pr = Rect::from_min_size(pos2(gr.left() - 8.0 - 130.0, cy - 25.0), vec2(130.0, 50.0));
        let presp = ua::button(ui, pr, egui::Id::unique("ua_cue_prev"), Label::Text("‹ PRÉCÉDENTE"), None, LIT_INK, true, 12.0);
        if prev.is_none() {
            p.rect_filled(pr, 4.0, Color32::from_black_alpha(130));
        }
        let presp = presp.hint(match prev {
            Some(k) => format!("Revenir à la scène {} « {} » (Page précédente)", k + 1, self.rack.session.snapshots[k].name),
            None => "Pas de scène avant celle-ci".to_string(),
        });
        if !self.learn_spot(&presp, Target::Previous, actions) && presp.clicked() && prev.is_some() {
            actions.push(Action::Run(Target::Previous));
        }
        let gresp = ui.interact(gr, egui::Id::unique("ua_cue_go"), if next.is_some() || self.learn_all { Sense::click() } else { Sense::hover() });
        match next {
            Some(nk) => {
                let lift = if gresp.hovered() { 1.0 } else { 0.94 };
                p.rect_filled(gr.expand(3.0), 9.0, ua::GREEN.gamma_multiply(0.16));
                p.rect_filled(gr, 6.0, hex(0x1FB84E));
                ua::vgrad(&p, gr.shrink2(vec2(3.0, 1.0)), &[(0.0, hex(0x3BE771).gamma_multiply(lift)), (1.0, hex(0x1FB84E))]);
                p.rect_stroke(gr, 6.0, Stroke::new(1.0, hex(0x0B4A1E)), egui::StrokeKind::Inside);
                let ink = hex(0x04140A);
                let gf = FontId::new(30.0, strong());
                let go = p.text(gr.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, "GO", gf, ink);
                let nf = FontId::new(15.0, strong());
                let name = format!("› {}", self.rack.session.snapshots[nk].name);
                p.text(pos2(gr.left() + 14.0, cy), Align2::LEFT_CENTER, fit(&p, &name, &nf, go.left() - 10.0 - gr.left() - 14.0), nf, ink);
            }
            None => {
                p.rect_filled(gr, 6.0, hex(0x26282B));
                p.rect_stroke(gr, 6.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
                let t = if n == 0 { "PAS DE SCÈNE" } else { "DERNIÈRE SCÈNE" };
                p.text(pos2(gr.left() + 14.0, cy), Align2::LEFT_CENTER, t, caps(11.0), hex(0x7C8086));
                p.text(gr.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, "GO", FontId::new(30.0, strong()), hex(0x4A4D52));
            }
        }
        let go_hint = match next {
            Some(nk) => format!("Rappelle la scène {} « {} » (Espace ou Page suivante)", nk + 1, self.rack.session.snapshots[nk].name),
            None if n == 0 => "Pas encore de scène : crée-les dans la page Scènes".to_string(),
            None => "Dernière scène atteinte".to_string(),
        };
        let gresp = gresp.hint(go_hint);
        if !self.learn_spot(&gresp, Target::Next, actions) && gresp.clicked() {
            actions.push(Action::Run(Target::Next));
        }

        // Les scènes : celle d'avant, celle en cours, puis les suivantes, autant que la place le permet.
        let x0 = band.left() + NAV_W;
        let avail = pr.left() - 8.0 - x0;
        if n == 0 {
            p.text(pos2(x0 + 4.0, cy), Align2::LEFT_CENTER, "Pas encore de scène : crée-les dans la page Scènes", FontId::new(14.0, egui::FontFamily::Proportional), hex(0x8C9096));
            return;
        }
        let fits = (((avail + 8.0) / (150.0 + 8.0)).floor() as usize).max(1);
        let shown = n.min(fits);
        let start = active.map(|a| a.saturating_sub(1)).unwrap_or(0).min(n - shown);
        let cw = ((avail - (shown - 1) as f32 * 8.0) / shown as f32).min(340.0);
        for j in 0..shown {
            let i = start + j;
            let cr = Rect::from_min_size(pos2(x0 + j as f32 * (cw + 8.0), cy - 25.0), vec2(cw, 50.0));
            let resp = ui.interact(cr, egui::Id::unique(("ua_cue", i)), Sense::click());
            let now = active == Some(i);
            let done = active.is_some_and(|a| i < a);
            let (ink, sub, sub_c) = if now {
                p.rect_filled(cr.expand(3.0), 8.0, ua::YELLOW.gamma_multiply(0.12));
                ua::vgrad_rounded(&p, cr, hex(0x3A3410), hex(0x262208));
                p.rect_stroke(cr, 5.0, Stroke::new(2.0, ua::YELLOW), egui::StrokeKind::Inside);
                let since = self.scene_since.map(|(_, t0)| format!(" · {}", duration_text(t0.elapsed()))).unwrap_or_default();
                (hex(0xFFF6C2), format!("EN COURS{since}"), ua::YELLOW)
            } else if done {
                p.rect_filled(cr, 5.0, hex(0x18191B));
                p.rect_stroke(cr, 5.0, Stroke::new(1.0, hex(0x26282B)), egui::StrokeKind::Inside);
                (hex(0x7C8086), "PASSÉE".to_string(), hex(0x5C6066))
            } else {
                ua::vgrad_rounded(&p, cr, hex(0x2E3034), hex(0x232528));
                p.rect_stroke(cr, 5.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
                if next == Some(i) {
                    (hex(0xF4F5F6), "SUIVANTE".to_string(), ua::GREEN)
                } else {
                    (hex(0xC9CBCF), String::new(), hex(0x6C7076))
                }
            };
            if resp.hovered() && !now {
                p.rect_stroke(cr, 5.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
            }
            let num = p.text(pos2(cr.left() + 12.0, cy), Align2::LEFT_CENTER, (i + 1).to_string(), FontId::new(20.0, strong()), ink.gamma_multiply(0.55));
            let tx = num.right() + 10.0;
            let tw = cr.right() - 10.0 - tx;
            let nf = FontId::new(16.0, strong());
            p.text(pos2(tx, cy - 8.0), Align2::LEFT_CENTER, fit(&p, &self.rack.session.snapshots[i].name, &nf, tw), nf, ink);
            if !sub.is_empty() {
                p.text(pos2(tx, cy + 11.0), Align2::LEFT_CENTER, fit(&p, &sub, &caps(11.0), tw), caps(11.0), sub_c);
            }
            let resp = resp.hint(format!("Scène {} « {} » · clic : la rappeler", i + 1, self.rack.session.snapshots[i].name));
            if !self.learn_spot(&resp, Target::Scene(i), actions) && resp.clicked() {
                actions.push(Action::SnapRecall(i));
            }
        }
    }

    // -----------------------------------------------------------------------
    // Bande d'état (C)
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn ua_band(&mut self, ui: &mut egui::Ui, band: Rect, x_off: f32, cols: &[(Col, f32, f32)], view_w: f32, o_off: f32, out_cols: &[(Col, f32, f32)]) {
        let p = ui.painter().clone();
        p.rect_filled(band, 0.0, ua::BAR_BG);
        p.line_segment([band.left_bottom(), band.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let er = Rect::from_min_size(band.min, vec2(NAV_W, band.height()));
        p.text(er.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, "ÉTAT", caps(12.0), hex(0x8C9096));
        p.line_segment([er.right_top(), er.right_bottom()], Stroke::new(1.0, hex(0x1E1F22)));
        let racks_r = Rect::from_min_size(pos2(band.left() + NAV_W, band.top()), vec2(view_w, band.height()));
        let outs_r = Rect::from_min_max(pos2(racks_r.right(), band.top()), pos2(band.right() - MASTER_W, band.bottom()));
        let rate = self.card_rate();
        let m = &self.rack.engine.meters;
        let drops = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
        let placed = cols.iter().map(|c| (c, racks_r, x_off)).chain(out_cols.iter().map(|c| (c, outs_r, o_off)));
        for ((col, x, w), midr, off) in placed {
            let pc = p.with_clip_rect(midr);
            let cr = Rect::from_min_size(pos2(midr.left() + x - off, band.top()), vec2(*w, band.height()));
            if !cr.intersects(midr) {
                continue;
            }
            match *col {
                Col::Rack(k) => {
                    let cfg = &self.rack.session.racks[k];
                    let ch = &self.rack.chains[k];
                    let cpu = format!("{} %", (engine::rack_cpu(&ch.controls) * 100.0).round() as i32);
                    let lat = if cfg.on { ms_text(ch.latency, rate) } else { "—".into() };
                    let st = self.rack_meters.get(&ch.id);
                    let clip = st.is_some_and(|s| s[2].clip || s[3].clip);
                    let alert = if !cfg.on {
                        Some(("ÉTEINT", hex(0x7C8086)))
                    } else if clip {
                        Some(("SATURE", ua::RED))
                    } else if cfg.mute {
                        Some(("MUET", ua::RED))
                    } else if cfg.solo {
                        Some(("SOLO", ua::YELLOW))
                    } else {
                        None
                    };
                    state_cell(&pc, cr, &[("CPU", cpu), ("RETARD", lat)], alert, !cfg.on);
                    let id = ch.id;
                    let resp = ui.interact(cr.intersect(midr), egui::Id::unique(("ua_state", id)), Sense::click());
                    if clip {
                        if resp.hint("Saturation détectée à la sortie de ce rack · clic : effacer").clicked() {
                            if let Some(s) = self.rack_meters.get_mut(&id) {
                                s[2].clip = false;
                                s[3].clip = false;
                            }
                        }
                    } else {
                        resp.hint("Charge du rack et retard ajouté par ses plugins");
                    }
                }
                Col::Out(o) => {
                    let al = if self.rack.session.align_outputs {
                        let most = self
                            .rack
                            .session
                            .racks
                            .iter()
                            .zip(&self.rack.chains)
                            .filter(|(c, _)| c.on && c.outs.contains(&o))
                            .map(|(_, ch)| ch.latency)
                            .max()
                            .unwrap_or(0);
                        ms_text(most, rate)
                    } else {
                        "non".into()
                    };
                    state_cell(&pc, cr, &[("ALIGNÉE", al), ("COUPURES", drops.to_string())], None, false);
                }
                Col::Add => {}
            }
        }
        // Au-dessus du maître : l'heure et la durée du concert.
        let mc = Rect::from_min_max(pos2(band.right() - MASTER_W, band.top()), band.max);
        let clock = crate::journal::now().1.chars().take(5).collect::<String>();
        let since = self.show_start.map(|t| duration_text(t.elapsed())).unwrap_or_else(|| "—".into());
        let x = mc.left() + 14.0;
        p.text(pos2(x, mc.center().y - 13.0), Align2::LEFT_CENTER, "HEURE", caps(11.0), hex(0x6F737A));
        let cw = p.text(pos2(x, mc.center().y + 8.0), Align2::LEFT_CENTER, clock, FontId::new(24.0, strong()), ua::LCD).width().max(60.0);
        let x2 = x + cw + 22.0;
        p.text(pos2(x2, mc.center().y - 13.0), Align2::LEFT_CENTER, "DEPUIS LE DÉBUT", caps(11.0), hex(0x6F737A));
        p.text(pos2(x2, mc.center().y + 8.0), Align2::LEFT_CENTER, since, FontId::new(24.0, strong()), ua::YELLOW);
        ui.interact(mc, egui::Id::unique("ua_clock"), Sense::hover()).hint("Heure, et temps écoulé depuis la première scène rappelée");
    }

    // -----------------------------------------------------------------------
    // Menu de gauche
    // -----------------------------------------------------------------------
    /// Menu de gauche : sur la Console, ce qu'on affiche et les racks ; partout, les pages en bas.
    pub(super) fn ua_nav(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>, console: bool) {
        // Hauteur du menu : le haut (Console : afficher, racks, banques), puis les pages en bas.
        let top_end = if !console {
            10.0
        } else if self.rack.chains.len() > BANK {
            369.0 + (self.rack.chains.len().div_ceil(BANK).div_ceil(2) - 1) as f32 * 34.0
        } else {
            306.0
        };
        let need = top_end + 16.0 + 29.0 + 8.0 * 38.0 - 6.0 + 10.0;
        if need <= r.height() + 0.5 {
            self.ua_nav_in(ui, r, actions, console);
            return;
        }
        // Fenêtre trop basse : le menu défile, rien ne passe sous un autre bouton.
        ui.painter().rect_filled(r, 0.0, hex(0x222326));
        let out = ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("ua_nav_v", console))
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    let (rr, _) = ui.allocate_exact_size(vec2(r.width(), need), Sense::hover());
                    self.ua_nav_in(ui, rr, actions, console);
                })
        });
        // Repère toujours visible à droite : on voit tout de suite que le menu continue.
        let (off, view_h) = (out.inner.state.clamped_offset().y, out.inner.inner_rect.height());
        let track = Rect::from_min_max(pos2(r.right() - 6.0, r.top() + 3.0), pos2(r.right() - 3.0, r.bottom() - 3.0));
        ua::scroll_mark(ui.painter(), track, off, view_h, need);
    }

    fn ua_nav_in(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>, console: bool) {
        let p = ui.painter().clone();
        ua::hgrad(&p, r, &[(0.0, hex(0x1E1F22)), (1.0, hex(0x26282B))]);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let x0 = r.left() + 9.0;
        let w = r.width() - 18.0;
        let head = |y: f32, t: &str| {
            p.text(pos2(x0 + 2.0, y + 15.0), Align2::LEFT_CENTER, t, caps(11.0), hex(0x7C8086));
        };
        let mut y = r.top() + 10.0;
        if console {
        head(y, "AFFICHER");
        y += 29.0;
        let parts = [("ENTRÉE", "l'entrée (canal, marche, trim, phase)"), ("CHAÎNE", "la chaîne de plugins"), ("DÉPARTS", "les départs vers les sorties"), ("FADER", "le fader et le vumètre")];
        for (i, (t, what)) in parts.into_iter().enumerate() {
            let rr = Rect::from_min_size(pos2(x0, y), vec2(w, 28.0));
            let on = self.rack.session.console_show[i];
            let resp = ui.interact(rr, egui::Id::unique(("ua_show", i)), Sense::click());
            if on || resp.hovered() {
                p.rect_filled(rr, 4.0, Color32::from_white_alpha(if resp.hovered() { 16 } else { 10 }));
            }
            p.text(rr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, t, caps(12.0), if on { hex(0xF1F2F3) } else { hex(0x7C8086) });
            let lc = rr.right_center() - vec2(14.0, 0.0);
            if on {
                ua::led(&p, lc, 4.0, ua::AMBER, true);
            } else {
                p.circle_filled(lc, 4.0, hex(0x4A4D52));
            }
            if resp.hint(format!("{} {what} dans toutes les tranches", if on { "Cacher" } else { "Afficher" })).clicked() {
                self.rack.session.console_show[i] = !on;
                self.rack.mark_dirty();
            }
            y += 34.0;
        }
        head(y, "RACK");
        y += 29.0;
        if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(w, 30.0)), egui::Id::unique("ua_addrack"), Label::Text("+ RACK"), None, LIT_INK, true, 12.0)
            .hint("Ajouter un rack vide (première entrée libre)")
            .clicked()
        {
            actions.push(Action::AddRack);
        }
        y += 36.0;
        if !self.rack.chains.is_empty() {
            let cur = self.rack.cur();
            let name = self.rack.session.racks[cur].name.clone();
            if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(w, 30.0)), egui::Id::unique("ua_copyrack"), Label::Text("COPIER"), None, LIT_INK, true, 12.0)
                .hint(format!("Dupliquer « {name} » avec ses plugins et réglages"))
                .clicked()
            {
                actions.push(Action::DuplicateRack(cur));
            }
            y += 36.0;
            // Retirer le rack choisi : texte rouge, et une confirmation avec son nom.
            let n = self.rack.chains.len();
            let br = Rect::from_min_size(pos2(x0, y), vec2(w, 30.0));
            let resp = ua::button_ink(ui, br, egui::Id::unique("ua_delrack"), "RETIRER", ua::RED_INK, 12.0);
            if n <= 1 {
                ui.painter().rect_filled(br, 4.0, Color32::from_black_alpha(130));
            }
            let hint = if n > 1 { format!("Retirer « {name} », le rack choisi (une confirmation est demandée)") } else { "Il faut garder au moins un rack".to_string() };
            if resp.hint(hint).clicked() && n > 1 {
                self.confirm_remove_rack = Some(cur);
            }
        }
        // Banques de 8 racks : un clic les amène à gauche de la Console.
        let n = self.rack.chains.len();
        if n > BANK {
            y += 36.0;
            head(y, "BANQUES");
            y += 29.0;
            let banks = n.div_ceil(BANK);
            let bw = (w - 6.0) / 2.0;
            let first = (self.ua_x_off / STRIP_W).round() as usize;
            for b in 0..banks {
                let br = Rect::from_min_size(pos2(x0 + (b % 2) as f32 * (bw + 6.0), y + (b / 2) as f32 * 34.0), vec2(bw, 28.0));
                let (a, z) = (b * BANK + 1, ((b + 1) * BANK).min(n));
                let t = format!("{a}-{z}");
                let on = first / BANK == b;
                if ua::button(ui, br, egui::Id::unique(("ua_bank", b)), Label::Text(&t), on.then_some(LIT), LIT_INK, true, 12.0)
                    .hint(format!("Montrer les racks {a} à {z}"))
                    .clicked()
                {
                    self.ua_scroll_to = Some((b * BANK) as f32 * STRIP_W);
                }
            }
        }
        }

        // Pages, en bas.
        let pages: [(Option<View>, &str, &str); 8] = [
            (Some(View::Overview), "CONSOLE", "Tous les racks en tranches (F1)"),
            (Some(View::Rack), "RACK", "Le rack choisi en détail, et la bibliothèque de plugins (F2)"),
            (Some(View::Show), "SCÈNES", "Conducteur des scènes, GO, ce qui change (F3)"),
            (Some(View::Routing), "ROUTING", "Qui entre où, qui sort où, sortie Windows, alignement (F4)"),
            (Some(View::Midi), "MIDI", "Assignations : pédalier, GO, scènes, racks, plugins (F5)"),
            (Some(View::Projects), "PROJETS", "Le projet ouvert, tes autres projets : nouveau, ouvrir, exporter"),
            (Some(View::Settings), "RÉGLAGES", "Carte son, affichage, plugins, diagnostic"),
            (None, "JOUER", "Plein écran pour le concert, verrouillable (F11)"),
        ];
        let total = 29.0 + pages.len() as f32 * 38.0 - 6.0;
        let mut y = r.bottom() - 10.0 - total;
        head(y, "PAGES");
        y += 29.0;
        for (v, label, hint) in pages {
            let br = Rect::from_min_size(pos2(x0, y), vec2(w, 32.0));
            let active = v == Some(self.view);
            if ua::button(ui, br, egui::Id::unique(("ua_page", label)), Label::Text(label), active.then_some(LIT), LIT_INK, true, 12.0).hint(hint).clicked() {
                match v {
                    Some(View::Settings) => self.open_settings(),
                    Some(v) => self.view = v,
                    None => {
                        let ctx = ui.ctx().clone();
                        self.set_stage(&ctx, true);
                    }
                }
            }
            y += 38.0;
        }
    }

    // -----------------------------------------------------------------------
    // Tranche d'un rack
    // -----------------------------------------------------------------------
    fn ua_strip(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, l: &Layout, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let color = rack_color(cfg.color);
        let on = cfg.on;
        let p = ui.painter().clone();
        ua::silver(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, color);
        let x0 = r.left() + 8.0;
        let x1 = r.right() - 8.0;
        let w = x1 - x0;
        let mut y = r.top() + COLOR_H;
        let mut changed = false;

        // 1. Entrée : canal, marche, trim, phase.
        if l.show[0] {
            y += 9.0;
            let pw = Rect::from_min_size(pos2(x1 - 34.0, y), vec2(34.0, 26.0));
            let sel = Rect::from_min_max(pos2(x0, y), pos2(pw.left() - 6.0, y + 26.0));
            let iresp = ui.interact(sel, egui::Id::unique(("ua_in", id)), Sense::click());
            ua::well(&p, sel, true);
            if iresp.hovered() {
                p.rect_stroke(sel, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
            }
            let f = caps(13.0);
            p.text(sel.left_center() + vec2(7.0, 0.0), Align2::LEFT_CENTER, fit(&p, &input_text(&cfg), &f, sel.width() - 26.0), f, if cfg.has_input() { ua::LCD } else { hex(0x8C9096) });
            ua::caret(&p, sel.right_center() - vec2(10.0, 0.0), hex(0x8C9096));
            let iresp = iresp.hint(input_hint(&cfg));
            let choices = self.input_choices();
            egui::Popup::menu(&iresp).show(|ui| input_menu(ui, k, &cfg, &choices, actions));
            let presp = ua::button(ui, pw, egui::Id::unique(("ua_on", id)), Label::Power, on.then_some(ua::GREEN), hex(0x06130A), false, 12.0)
                .hint(if on { "Allumé : la chaîne traite le son · clic : éteindre (le son passe sans traitement)" } else { "Éteint : le son passe sans traitement · clic : rallumer" });
            if !self.learn_spot(&presp, Target::RackOn(id), actions) && presp.clicked() {
                actions.push(Action::RackOn(k, !on));
            }
            y += 26.0 + 8.0;
            let kr = Rect::from_min_size(pos2(x0, y), vec2(50.0, 50.0));
            let phr = Rect::from_min_size(pos2(x1 - 30.0, y + 10.0), vec2(30.0, 30.0));
            let (ml, mr) = (kr.right() + 6.0, phr.left() - 6.0);
            let mut t = (cfg.in_gain_db + 24.0) / 48.0;
            let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("ua_trim", id)), &mut t, 0.5, ua::CYAN, false, 0.5 / 48.0);
            if ch {
                self.rack.session.racks[k].in_gain_db = ((t * 48.0 - 24.0) * 2.0).round() / 2.0;
                changed = true;
            }
            if kresp.double_clicked() {
                self.rack.session.racks[k].in_gain_db = 0.0;
                changed = true;
            }
            kresp.hint("Trim : niveau numérique après la carte · glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
            p.text(pos2(ml, y + 10.0), Align2::LEFT_CENTER, "TRIM", caps(12.0), ua::INK_S2);
            let gain = self.rack.session.racks[k].in_gain_db;
            ua::lcd(&p, Rect::from_min_max(pos2(ml, y + 21.0), pos2(mr, y + 43.0)), &ua::db_text(gain), ua::LCD, 13.0, true);
            if ua::button(ui, phr, egui::Id::unique(("ua_phase", id)), Label::Text("Ø"), cfg.invert.then_some(ua::CYAN), LIT_INK, false, 15.0)
                .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
                .clicked()
            {
                self.rack.set_rack_invert(k, !cfg.invert);
            }
            y += 50.0 + 10.0;
        }

        // 2. Chaîne : un emplacement par plugin.
        if l.show[1] {
            let plugs: Vec<Plug> = self.rack.chains[k]
                .plugins
                .iter()
                .map(|pl| Plug {
                    uid: pl.uid,
                    name: pl.entry.name.clone(),
                    bypass: pl.flags.bypass.load(Ordering::Relaxed),
                    faulted: pl.flags.faulted.load(Ordering::Relaxed),
                    editor: pl.has_editor(),
                    mix: pl.mix(),
                })
                .collect();
            ua::band(&p, Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 24.0)), "CHAÎNE", &if plugs.is_empty() { String::new() } else { plugs.len().to_string() }, false);
            let top = y;
            y += 24.0 + 8.0;
            let shown = if plugs.len() <= l.rows { plugs.len() } else { l.rows - 1 };
            for i in 0..l.rows {
                let sr = Rect::from_min_size(pos2(x0, y), vec2(w, 26.0));
                if i < shown {
                    self.ua_slot(ui, k, i, &plugs[i], sr, on, actions);
                } else if i == shown && plugs.len() > shown {
                    let rest = plugs.len() - shown;
                    let resp = ui.interact(sr, egui::Id::unique(("ua_more", id)), Sense::click());
                    p.text(sr.center(), Align2::CENTER_CENTER, format!("+ {rest} AUTRE{}", if rest > 1 { "S" } else { "" }), caps(12.0), if resp.hovered() { ua::INK_S } else { ua::INK_S2 });
                    if resp.hint("Voir toute la chaîne : ouvre ce rack").clicked() {
                        actions.push(Action::SelectRack(k));
                    }
                } else {
                    let resp = ui.interact(sr, egui::Id::unique(("ua_empty", id, i)), Sense::click());
                    ua::well(&p, sr, true);
                    p.text(sr.center(), Align2::CENTER_CENTER, "+", FontId::new(15.0, strong()), if resp.hovered() { ua::LCD } else { hex(0x5C6066) });
                    if resp.hint("Ajouter un plugin : ouvre ce rack avec la bibliothèque").clicked() {
                        actions.push(Action::SelectRack(k));
                    }
                }
                y += 30.0;
            }
            y = top + chain_h(l.rows);
        }

        // 3. Départs : un bouton par sortie.
        if l.show[2] {
            ua::band(&p, Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 24.0)), "DÉPARTS", "", false);
            let top = y;
            y += 24.0 + 9.0;
            for (j, o) in cfg.outs.iter().enumerate() {
                let label = self.out_name(o);
                let db = cfg.out_db(o);
                let kr = Rect::from_min_size(pos2(x0, y), vec2(36.0, 36.0));
                let mut t = 1.0 - ua::fader_pos(db);
                let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("ua_send", id, j)), &mut t, 0.0, if on { ua::MAGENTA } else { hex(0x7D8187) }, false, 0.01);
                if ch {
                    self.rack.set_out_level(k, *o, (ua::fader_db(1.0 - t) * 2.0).round() / 2.0);
                }
                if kresp.double_clicked() {
                    self.rack.set_out_level(k, *o, 0.0);
                }
                kresp.hint(format!("Niveau envoyé vers {label} : glisse vers le haut ou le bas · double-clic : 0 dB"));
                let tx = kr.right() + 6.0;
                let nr = Rect::from_min_max(pos2(tx, y - 1.0), pos2(x1, y + 14.0));
                let nresp = ui.interact(nr, egui::Id::unique(("ua_sendname", id, j)), Sense::click());
                let f = caps(12.0);
                p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &label.to_uppercase(), &f, nr.width()), f, ua::INK_S);
                let o2 = *o;
                let nresp = nresp.hint(format!("{label} · clic droit : retirer cette sortie"));
                nresp.context_menu(|ui| {
                    if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                        let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                        actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                        ui.close();
                    }
                });
                ua::lcd(&p, Rect::from_min_max(pos2(tx, y + 16.0), pos2(x1, y + 36.0)), &ua::db_text(db), ua::LCD, 12.0, true);
                y += 44.0;
            }
            y = top + departs_h(l.sends);
        }
        let _ = y;

        // 4. Pied : sortie, Solo / Muet, fader et vumètre, volume ; puis l'étiquette.
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - LABEL_H), r.max);
        let mut fy = label_r.top() - 10.0;
        if l.show[3] {
            let vol_r = Rect::from_min_size(pos2(x1 - 2.0 - 76.0, fy - 24.0), vec2(76.0, 24.0));
            let fz_bottom = vol_r.top() - 9.0;
            let fz_top = fz_bottom - l.fh;
            let mw = ua::meter_width(7.0);
            let gx = r.center().x - (ua::FADER_W + 4.0 + mw) / 2.0;
            let fr = Rect::from_min_size(pos2(gx, fz_top), vec2(ua::FADER_W, l.fh));
            let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique(("ua_fader", id)), &mut self.rack.session.racks[k].out_gain_db, false);
            changed |= ch;
            fresp.hint("Volume du rack : glisse, clic ou molette · double-clic : 0 dB");
            let mr = Rect::from_min_size(pos2(fr.right() + 4.0, fz_top), vec2(mw, l.fh));
            let st = self.rack_meters.entry(id).or_default();
            ua::meter(&p, mr, &st[2], &st[3], 7.0, true, true);
            let clip = st[2].clip || st[3].clip;
            let mresp = ui.interact(mr, egui::Id::unique(("ua_meter", id)), Sense::click());
            if mresp.hint(if clip { "Sortie du rack : saturation détectée · clic : effacer" } else { "Sortie du rack, gauche et droite · le chiffre : la crête" }).clicked() {
                if let Some(s) = self.rack_meters.get_mut(&id) {
                    s[2].clip = false;
                    s[3].clip = false;
                }
            }
            let vol = self.rack.session.racks[k].out_gain_db;
            ua::lcd(&p, vol_r, &ua::db_text(vol), if cfg.mute { ua::RED_INK } else { ua::LCD }, 14.0, true);
            fy = fz_top - 9.0;
        }
        let half = (w - 6.0) / 2.0;
        let sr = Rect::from_min_size(pos2(x0, fy - 28.0), vec2(half, 28.0));
        let mr = Rect::from_min_size(pos2(sr.right() + 6.0, sr.top()), vec2(half, 28.0));
        let sresp = ua::button(ui, sr, egui::Id::unique(("ua_solo", id)), Label::Text("S"), cfg.solo.then_some(ua::YELLOW), LIT_INK, false, 14.0).hint("Solo : seuls les racks en solo sonnent");
        if !self.learn_spot(&sresp, Target::RackSolo(id), actions) && sresp.clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }
        let mresp = ua::button(ui, mr, egui::Id::unique(("ua_mute", id)), Label::Text("M"), cfg.mute.then_some(ua::RED), Color32::WHITE, false, 14.0)
            .hint(if cfg.mute { "Muet : clic pour rétablir le son" } else { "Couper la sortie de ce rack" });
        if !self.learn_spot(&mresp, Target::RackMute(id), actions) && mresp.clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        fy = sr.top() - 9.0;
        self.ua_out_select(ui, k, &cfg, Rect::from_min_max(pos2(x0, fy - 26.0), pos2(x1, fy)), true, actions);

        // Étiquette de couleur avec le nom.
        p.rect_filled(label_r, 0.0, color);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, Color32::from_black_alpha(115)));
        p.line_segment([label_r.left_top() + vec2(0.0, 1.0), label_r.right_top() + vec2(0.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(90)));
        let nf = FontId::new(14.0, strong());
        let nresp = ui.interact(label_r, egui::Id::unique(("ua_name", id)), Sense::click());
        p.text(label_r.center(), Align2::CENTER_CENTER, fit(&p, &cfg.name, &nf, label_r.width() - 12.0), nf, label_ink(cfg.color));
        if nresp.hovered() {
            p.rect_stroke(label_r.shrink(1.0), 0.0, Stroke::new(1.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
        }
        let nresp = nresp.hint(format!("{} · clic : le choisir · double-clic : l'ouvrir en grand · clic droit : couleur, copie, MIDI, retirer", cfg.name));
        if nresp.double_clicked() {
            actions.push(Action::SelectRack(k));
        } else if nresp.clicked() {
            self.rack.set_current(k);
        }
        nresp.context_menu(|ui| self.rack_menu(ui, k, actions));

        // Rack éteint : toute la tranche s'assombrit.
        if !on {
            p.rect_filled(r, 0.0, Color32::from_black_alpha(52));
        }
        // Rack choisi (celui de COPIER et RETIRER) : cadre blanc, liseré sombre pour ressortir sur l'argent.
        if k == self.rack.cur() {
            p.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::from_black_alpha(150)), egui::StrokeKind::Inside);
            p.rect_stroke(r, 0.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
        }
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    /// Emplacement de plugin : LED, nom, BYP si contourné, trait cyan si dosé.
    fn ua_slot(&mut self, ui: &mut egui::Ui, k: usize, i: usize, pl: &Plug, sr: Rect, on: bool, actions: &mut Vec<Action>) {
        let resp = ui.interact(sr, egui::Id::unique(("ua_slot", pl.uid)), Sense::click());
        let p = ui.painter().clone();
        ua::well(&p, sr, true);
        if resp.hovered() {
            p.rect_stroke(sr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
        }
        let active = !pl.bypass && on && !pl.faulted;
        let lc = pos2(sr.left() + 10.5, sr.center().y);
        if pl.faulted {
            ua::led(&p, lc, 3.5, ua::RED, true);
        } else {
            ua::led(&p, lc, 3.5, ua::GREEN, active);
        }
        let mut name_w = sr.width() - 25.0 - 7.0;
        let right = if pl.faulted { "ERREUR" } else if pl.bypass { "BYP" } else { "" };
        if !right.is_empty() {
            let rr = p.text(sr.right_center() - vec2(7.0, 0.0), Align2::RIGHT_CENTER, right, caps(11.0), if pl.faulted { ua::RED_INK } else { hex(0x7D8187) });
            name_w -= rr.width() + 6.0;
        }
        let f = FontId::new(13.0, strong());
        p.text(pos2(sr.left() + 21.0, sr.center().y), Align2::LEFT_CENTER, fit(&p, &pl.name, &f, name_w), f, if active { hex(0xF2F3F4) } else { hex(0x7D8187) });
        if active && pl.mix < 0.995 {
            p.rect_filled(Rect::from_min_size(pos2(sr.left() + 3.0, sr.bottom() - 4.0), vec2((sr.width() - 6.0) * pl.mix, 2.0)), 1.0, ua::CYAN);
        }
        let name = &pl.name;
        let dosage = if pl.mix < 0.995 { format!(" · dosé à {} %", (pl.mix * 100.0).round() as i32) } else { String::new() };
        let hint = if pl.faulted {
            format!("{name} : en erreur · clic : réessayer")
        } else if pl.bypass {
            format!("{name} : contourné · clic : rallumer · double-clic : interface · clic droit : menu (retirer, monter…)")
        } else {
            format!("{name}{dosage} · clic : contourner · double-clic : interface · clic droit : dosage, retirer, monter…")
        };
        let resp = resp.hint(hint);
        if self.learn_spot(&resp, Target::Bypass(pl.uid), actions) {
        } else if resp.double_clicked() {
            // Le premier clic n'a encore rien changé : il attendait de savoir s'il y en aurait un second.
            if self.slot_click.take().is_some() && pl.editor {
                actions.push(Action::Editor(k, i));
            }
        } else if resp.clicked() {
            if pl.faulted {
                actions.push(Action::ResetFault(k, i));
            } else if pl.editor {
                self.slot_click = Some((self.rack.chains[k].id, pl.uid, ui.input(|x| x.time)));
            } else {
                actions.push(Action::Bypass(k, i, !pl.bypass));
            }
        }
        let (uid, bypass, editor, mix) = (pl.uid, pl.bypass, pl.editor, pl.mix);
        let (rid, n) = (self.rack.chains[k].id, self.rack.chains[k].plugins.len());
        resp.context_menu(|ui| {
            if editor && ui.button("Ouvrir l'interface").clicked() {
                actions.push(Action::Editor(k, i));
                ui.close();
            }
            if ui.button(if bypass { "Rallumer" } else { "Contourner" }).clicked() {
                actions.push(Action::Bypass(k, i, !bypass));
                ui.close();
            }
            ui.menu_button("Dosage", |ui| {
                for v in [1.0, 0.75, 0.5, 0.25] {
                    if ui.selectable_label((mix - v).abs() < 0.005, format!("{} %", (v * 100.0) as i32)).clicked() {
                        self.rack.set_plugin_mix(uid, v);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui.add_enabled(i > 0, egui::Button::new("Monter")).clicked() {
                actions.push(Action::Move(k, i, i - 1));
                ui.close();
            }
            if ui.add_enabled(i + 1 < n, egui::Button::new("Descendre")).clicked() {
                actions.push(Action::Move(k, i, i + 1));
                ui.close();
            }
            if ui.button("Voir dans le rack").clicked() {
                actions.push(Action::SelectRack(k));
                ui.close();
            }
            ui.separator();
            if ui.button(egui::RichText::new("Retirer du rack…").color(ua::RED_INK)).clicked() {
                self.confirm_remove = Some((rid, uid));
                ui.close();
            }
        });
    }

    /// Choix des sorties, juste au-dessus de Solo / Muet : on coche une ou plusieurs sorties.
    /// Sur la Console (argent), le puits porte le mot « SORTIE » ; sur la page Rack, il est à côté.
    pub(super) fn ua_out_select(&mut self, ui: &mut egui::Ui, k: usize, cfg: &crate::session::RackConfig, r: Rect, on_silver: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let resp = ui.interact(r, egui::Id::unique(("ua_outsel", cfg.id)), Sense::click());
        ua::well(&p, r, on_silver);
        if resp.hovered() {
            p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
        }
        let lr = if on_silver {
            p.text(r.left_center() + vec2(7.0, 0.0), Align2::LEFT_CENTER, "SORTIE", caps(10.0), hex(0x8C9096))
        } else {
            Rect::from_min_size(r.left_center() + vec2(4.0, 0.0), vec2(0.0, 0.0))
        };
        let (val, col) = if cfg.outs.is_empty() && cfg.is_unused() {
            ("—".to_string(), hex(0x8C9096))
        } else if cfg.outs.is_empty() {
            ("AUCUNE".to_string(), ua::RED_INK)
        } else {
            (cfg.outs.iter().map(|o| self.out_short(o)).collect::<Vec<_>>().join(" · "), ua::MAGENTA_INK)
        };
        let vx = lr.right() + 6.0;
        let f = caps(13.0);
        // Trop long pour la tranche : le numéro seul suffit à dire « mono ».
        let val = if p.layout_no_wrap(val.clone(), f.clone(), col).size().x > r.right() - 20.0 - vx { val.replace(" mono", "") } else { val };
        p.text(pos2(vx, r.center().y), Align2::LEFT_CENTER, fit(&p, &val, &f, r.right() - 20.0 - vx), f, col);
        ua::caret(&p, r.right_center() - vec2(10.0, 0.0), hex(0x8C9096));
        let resp = resp.hint(if cfg.outs.is_empty() && cfg.is_unused() {
            "Rack vide : il n'envoie rien · clic : choisir les sorties".to_string()
        } else if cfg.outs.is_empty() { "Aucune sortie : rien ne s'entend · clic : choisir les sorties".to_string() } else { format!("Sorties de {} · clic : en choisir une ou plusieurs, en stéréo ou en mono", cfg.name) });
        let title = format!("{} VA VERS", cfg.name.to_uppercase());
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            // Au plus huit sorties par rack ; remplacer 5-6 par la 5 en mono reste possible.
            let full = |o: &OutPair| toggle_out(&cfg.outs, *o).len() > engine::MAX_OUTS;
            let clicked = self.out_picker(
                ui,
                &title,
                &cfg.outs,
                true,
                &|o| (cfg.outs.contains(o), full(o).then_some("Huit sorties au plus par rack : débranches-en une d'abord")),
                &|o, on| {
                    let to = if o.micro_place().is_some() { format!("{} ({})", self.out_name(o), self.out_desc(o)) } else { self.out_name(o) };
                    match (on, o.is_mono()) {
                        (true, _) => format!("{} sort par {to} · clic : débrancher", cfg.name),
                        (false, true) => format!("Clic : {} sort par {to} seule, en mono (gauche et droite mélangées)", cfg.name),
                        (false, false) => format!("Clic : {} sort aussi par {to}, en stéréo", cfg.name),
                    }
                },
            );
            if let Some(o) = clicked {
                actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), toggle_out(&cfg.outs, o)));
            }
            ui.separator();
            if ui.add(egui::Button::new(RichText::new("Ouvrir le routing complet ›").font(FontId::new(13.0, strong())).color(hex(0xC9CBCF))).frame(false)).clicked() {
                self.rack.set_current(k);
                self.view = View::Routing;
                ui.close();
            }
        });
    }

    /// Colonne « + Rack » entre les racks et les sorties.
    fn ua_add_col(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let resp = ui.interact(r, egui::Id::unique("ua_addcol"), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 0.0, if resp.hovered() { hex(0x232427) } else { hex(0x1A1B1D) });
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let col = if resp.hovered() { ua::LCD } else { hex(0x7C8086) };
        let g = p.layout_no_wrap("+ RACK".to_string(), caps(12.0), col);
        let pos = pos2(r.center().x - g.size().y / 2.0, r.center().y + g.size().x / 2.0);
        p.add(egui::epaint::TextShape::new(pos, g, col).with_angle(-std::f32::consts::FRAC_PI_2));
        if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
            actions.push(Action::AddRack);
        }
    }

    // -----------------------------------------------------------------------
    // Tranche de sortie
    // -----------------------------------------------------------------------
    fn ua_out_strip(&mut self, ui: &mut egui::Ui, o: OutPair, r: Rect, l: &Layout, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::anthracite(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, hex(0x5A5D62));
        let key = (o.l, o.r);
        let x0 = r.left() + 8.0;
        let x1 = r.right() - 8.0;
        let w = x1 - x0;
        let mut y = r.top() + COLOR_H;
        ua::band(&p, Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 24.0)), "SORTIE", if o.is_mono() { "MONO" } else { "" }, true);
        y += 24.0 + 9.0;
        let name = self.out_name(&o);
        let desc = self.out_desc(&o);
        let sub = Rect::from_min_size(pos2(x0, y), vec2(w, 26.0));
        ua::well(&p, sub, false);
        let f = FontId::new(12.0, strong());
        p.text(sub.left_center() + vec2(7.0, 0.0), Align2::LEFT_CENTER, fit(&p, &desc, &f, w - 14.0), f, ua::INK_D2);
        ui.interact(sub, egui::Id::unique(("ua_outdesc", key)), Sense::hover()).hint(format!("{name} : {desc}"));
        y += 26.0 + 8.0;
        let aligned = self.rack.session.align_outputs;
        if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(w, 26.0)), egui::Id::unique(("ua_align", key)), Label::Text("ALIGNÉE"), aligned.then_some(LIT), LIT_INK, true, 12.0)
            .hint(if aligned {
                "Sorties alignées : chaque rack est retardé pour arriver en même temps que le plus lent · clic : ne plus aligner"
            } else {
                "Sorties non alignées · clic : retarder les racks pour qu'ils arrivent en même temps"
            })
            .clicked()
        {
            actions.push(Action::SetAlign(!aligned));
        }

        let level = o.level(&self.rack.session.outputs).copied();
        let (db, muted) = level.map(|x| (x.db, x.mute)).unwrap_or((0.0, false));
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - LABEL_H), r.max);
        let mut fy = label_r.top() - 10.0;
        if l.show[3] {
            let vol_r = Rect::from_min_size(pos2(x1 - 2.0 - 76.0, fy - 24.0), vec2(76.0, 24.0));
            let fz_bottom = vol_r.top() - 9.0;
            let fz_top = fz_bottom - l.fh;
            let mw = ua::meter_width(7.0);
            let gx = r.center().x - (ua::FADER_W + 4.0 + mw) / 2.0;
            let fr = Rect::from_min_size(pos2(gx, fz_top), vec2(ua::FADER_W, l.fh));
            let mut v = db;
            let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique(("ua_outfader", key)), &mut v, true);
            if ch {
                self.rack.set_output_db(o, v);
            }
            fresp.hint(format!("Volume de {name}, pour tous les racks qui y vont · double-clic : 0 dB"));
            let st = self.out_meters.entry(key).or_default();
            let mr = Rect::from_min_size(pos2(fr.right() + 4.0, fz_top), vec2(mw, l.fh));
            if o.is_mono() {
                ua::meter_mono(&p, mr, &st[0], 7.0, false, true);
            } else {
                ua::meter(&p, mr, &st[0], &st[1], 7.0, false, true);
            }
            let clip = st[0].clip || st[1].clip;
            let mresp = ui.interact(mr, egui::Id::unique(("ua_outmeter", key)), Sense::click());
            if mresp.hint(if clip { "Saturation détectée sur cette sortie · clic : effacer" } else if o.is_mono() { "Niveau de la sortie, en mono" } else { "Niveau de la sortie, gauche et droite" }).clicked() {
                if let Some(s) = self.out_meters.get_mut(&key) {
                    s[0].clip = false;
                    s[1].clip = false;
                }
            }
            ua::lcd(&p, vol_r, &ua::db_text(db), if muted { ua::RED_INK } else { ua::LCD }, 14.0, false);
            fy = fz_top - 9.0;
        }
        let mb = Rect::from_min_max(pos2(x0, fy - 28.0), pos2(x1, fy));
        if ua::button(ui, mb, egui::Id::unique(("ua_outmute", key)), Label::Text("M"), muted.then_some(ua::RED), Color32::WHITE, true, 14.0)
            .hint(if muted { format!("{name} coupée · clic : rétablir") } else { format!("Couper {name}") })
            .clicked()
        {
            self.rack.set_output_mute(o, !muted);
        }
        ua::vgrad(&p, label_r, &[(0.0, hex(0x4B4E53)), (1.0, hex(0x3A3D41))]);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, hex(0x111111)));
        let f = caps(13.0);
        p.text(label_r.center(), Align2::CENTER_CENTER, fit(&p, &name.to_uppercase(), &f, label_r.width() - 10.0), f, hex(0xF1F2F3));
    }

    // -----------------------------------------------------------------------
    // Maître
    // -----------------------------------------------------------------------
    fn ua_master(&mut self, ui: &mut egui::Ui, r: Rect, l: &Layout, with_scene: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, Color32::WHITE);
        ua::band(&p, Rect::from_min_size(pos2(r.left(), r.top() + COLOR_H), vec2(r.width(), 24.0)), "MAÎTRE", "", true);
        let x0 = r.left() + 14.0;
        let x1 = r.right() - 14.0;
        let w = x1 - x0;
        let mut y = r.top() + COLOR_H + 24.0 + 12.0;
        let ctl = self.rack.engine.controls.clone();

        // Mono et Atténuer.
        let half = (w - 6.0) / 2.0;
        let mono = ctl.mono.load(Ordering::Relaxed);
        let dim = ctl.dim.load(Ordering::Relaxed);
        if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(half, 30.0)), egui::Id::unique("ua_mono"), Label::Text("MONO"), mono.then_some(LIT), LIT_INK, true, 12.0)
            .hint(if mono { "Mono : chaque sortie joue gauche + droite des deux côtés · clic : revenir en stéréo" } else { "Écouter en mono (gauche + droite) sur toutes les sorties" })
            .clicked()
        {
            ctl.mono.store(!mono, Ordering::Relaxed);
        }
        if ua::button(ui, Rect::from_min_size(pos2(x0 + half + 6.0, y), vec2(half, 30.0)), egui::Id::unique("ua_dim"), Label::Text("ATTÉNUER"), dim.then_some(LIT), LIT_INK, true, 12.0)
            .hint(if dim { "Atténué de 20 dB · clic : revenir au niveau" } else { "Baisser tout de 20 dB, le temps de parler" })
            .clicked()
        {
            ctl.dim.store(!dim, Ordering::Relaxed);
        }
        y += 30.0 + 12.0;

        // Couper tout.
        let cr = Rect::from_min_size(pos2(x0, y), vec2(w, 52.0));
        let muted = ctl.mute.load(Ordering::Relaxed);
        let cresp = ui.interact(cr, egui::Id::unique("ua_cut"), Sense::click());
        if muted {
            p.rect_filled(cr, 6.0, ua::RED);
            p.text(cr.center(), Align2::CENTER_CENTER, "SORTIE COUPÉE", caps(16.0), Color32::WHITE);
        } else {
            p.rect_filled(cr, 6.0, ua::RED.gamma_multiply(if cresp.hovered() { 0.16 } else { 0.08 }));
            p.rect_stroke(cr, 6.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
            p.text(cr.center(), Align2::CENTER_CENTER, "COUPER TOUT", caps(16.0), ua::RED_INK);
        }
        let cresp = cresp.hint(if muted { "Sortie coupée : clic pour rétablir le son" } else { "Coupe immédiatement tout le son de sortie" });
        if !self.learn_spot(&cresp, Target::Mute, actions) && cresp.clicked() {
            // Même chemin que la pédale : écrit aussi « Sortie coupée / rétablie » au journal.
            actions.push(Action::Run(Target::Mute));
        }
        y += 52.0 + 12.0;

        // Scène en cours et GO.
        if with_scene {
            let n = self.rack.session.snapshots.len();
            let active = self.rack.session.active_snapshot.filter(|a| *a < n);
            let next = control::next_scene(active, n);
            let sr = Rect::from_min_size(pos2(x0, y), vec2(w, 83.0));
            let sresp = ui.interact(sr, egui::Id::unique("ua_scene"), Sense::click());
            ua::well(&p, sr, false);
            if sresp.hovered() {
                p.rect_stroke(sr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
            }
            let top = match active {
                Some(a) => format!("SCÈNE {} / {n}", a + 1),
                None if n == 0 => "SCÈNES".to_string(),
                None => format!("{n} SCÈNE{}", if n > 1 { "S" } else { "" }),
            };
            p.text(pos2(sr.left() + 12.0, sr.top() + 17.0), Align2::LEFT_CENTER, top, caps(12.0), ua::YELLOW);
            let cur = active.map(|a| self.rack.session.snapshots[a].name.clone()).unwrap_or_else(|| if n == 0 { "aucune".into() } else { "aucune rappelée".into() });
            let nf = FontId::new(22.0, strong());
            p.text(pos2(sr.left() + 12.0, sr.top() + 42.0), Align2::LEFT_CENTER, fit(&p, &cur, &nf, w - 24.0), nf, hex(0xF4F5F6));
            if let (Some(_), Some((_, t0))) = (active, self.scene_since) {
                p.text(pos2(sr.left() + 12.0, sr.top() + 67.0), Align2::LEFT_CENTER, format!("depuis {}", duration_text(t0.elapsed())), FontId::new(12.0, egui::FontFamily::Proportional), ua::INK_D2);
            }
            if sresp.hint("Scène en cours · clic : page Scènes (F3)").clicked() {
                self.view = View::Show;
            }
            y += 83.0 + 12.0;

            let gr = Rect::from_min_size(pos2(x0, y), vec2(w, 84.0));
            let gresp = ui.interact(gr, egui::Id::unique("ua_go"), if next.is_some() || self.learn_all { Sense::click() } else { Sense::hover() });
            match next {
                Some(nk) => {
                    let lift = if gresp.hovered() { 1.0 } else { 0.94 };
                    p.rect_filled(gr.expand(3.0), 10.0, ua::GREEN.gamma_multiply(0.16));
                    p.rect_filled(gr, 8.0, hex(0x1FB84E));
                    ua::vgrad(&p, gr.shrink2(vec2(3.0, 1.0)), &[(0.0, hex(0x3BE771).gamma_multiply(lift)), (1.0, hex(0x1FB84E))]);
                    p.rect_stroke(gr, 8.0, Stroke::new(1.0, hex(0x0B4A1E)), egui::StrokeKind::Inside);
                    let ink = hex(0x04140A);
                    p.text(pos2(gr.left() + 16.0, gr.center().y - 12.0), Align2::LEFT_CENTER, "SUIVANTE", caps(12.0), ink);
                    let nf = FontId::new(18.0, strong());
                    p.text(pos2(gr.left() + 16.0, gr.center().y + 10.0), Align2::LEFT_CENTER, fit(&p, &self.rack.session.snapshots[nk].name, &nf, w - 110.0), nf, ink);
                    p.text(gr.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "GO", FontId::new(38.0, strong()), ink);
                }
                None => {
                    p.rect_filled(gr, 8.0, hex(0x26282B));
                    p.rect_stroke(gr, 8.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
                    let t = if n == 0 { "PAS ENCORE DE SCÈNE" } else { "DERNIÈRE SCÈNE" };
                    p.text(pos2(gr.left() + 16.0, gr.center().y), Align2::LEFT_CENTER, t, caps(12.0), hex(0x7C8086));
                    p.text(gr.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "GO", FontId::new(38.0, strong()), hex(0x4A4D52));
                }
            }
            let go_hint = match next {
                Some(nk) => format!("Rappelle la scène {} « {} » (Espace ou Page suivante)", nk + 1, self.rack.session.snapshots[nk].name),
                None if n == 0 => "Pas encore de scène : crée-les dans la page Scènes".to_string(),
                None => "Dernière scène atteinte".to_string(),
            };
            let gresp = gresp.hint(go_hint);
            if !self.learn_spot(&gresp, Target::Next, actions) && gresp.clicked() {
                actions.push(Action::Run(Target::Next));
            }
            y += 84.0 + 12.0;
        }

        // Charge et coupures.
        let m = &self.rack.engine.meters;
        let running = self.rack.engine.running.is_some();
        let cpu = if running { engine::cpu_load(m).clamp(0.0, 1.0) } else { 0.0 };
        let drops = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
        p.text(pos2(x0, y + 8.0), Align2::LEFT_CENTER, "CHARGE", caps(12.0), ua::INK_D2);
        let br = Rect::from_min_max(pos2(x0 + 76.0, y + 5.0), pos2(x1 - 42.0, y + 11.0));
        p.rect_filled(br, 3.0, ua::WELL_BG);
        let mut fr = br;
        fr.set_width(br.width() * cpu.max(0.01));
        p.rect_filled(fr, 3.0, if cpu > 0.8 { ua::RED } else if cpu > 0.5 { ua::AMBER } else { ua::GREEN });
        p.text(pos2(x1, y + 8.0), Align2::RIGHT_CENTER, format!("{} %", (cpu * 100.0).round() as i32), FontId::new(12.0, strong()), ua::INK_D);
        ui.interact(Rect::from_min_max(pos2(x0, y), pos2(x1, y + 16.0)), egui::Id::unique("ua_load"), Sense::hover())
            .hint("Charge du traitement : part du temps disponible à chaque tampon");
        y += 22.0;
        p.text(pos2(x0, y + 8.0), Align2::LEFT_CENTER, "COUPURES", caps(12.0), ua::INK_D2);
        p.text(pos2(x1, y + 8.0), Align2::RIGHT_CENTER, drops.to_string(), FontId::new(12.0, strong()), if drops > 0 { ua::RED_INK } else { ua::INK_D });
        ui.interact(Rect::from_min_max(pos2(x0, y), pos2(x1, y + 16.0)), egui::Id::unique("ua_drops"), Sense::hover())
            .hint(if drops > 0 { "Coupures du son depuis le démarrage : monte la taille du tampon si elles augmentent" } else { "Aucune coupure du son depuis le démarrage" });
        y += 16.0;

        // Fader du maître, aligné sur ceux des tranches.
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - LABEL_H), r.max);
        let fz_bottom = label_r.top() - 10.0 - 24.0 - 9.0;
        let room = fz_bottom - (y + 14.0);
        let fh = if l.show[3] { l.fh.min(room) } else { room.min(320.0) }.max(80.0);
        let fz_top = fz_bottom - fh;
        let mw = ua::meter_width(10.0);
        let gx = r.center().x - (ua::FADER_W + 10.0 + mw) / 2.0;
        let fr = Rect::from_min_size(pos2(gx, fz_top), vec2(ua::FADER_W, fh));
        let mut v = self.rack.session.master_db;
        let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique("ua_master_fader"), &mut v, true);
        if ch {
            self.rack.set_master_db(v);
        }
        fresp.hint("Volume général, sur toutes les sorties · double-clic : 0 dB");
        let mr = Rect::from_min_size(pos2(fr.right() + 10.0, fz_top), vec2(mw, fh));
        ua::meter(&p, mr, &self.master_meters[0], &self.master_meters[1], 10.0, false, true);
        let clip = self.master_meters[0].clip || self.master_meters[1].clip;
        let mresp = ui.interact(mr, egui::Id::unique("ua_master_meter"), Sense::click());
        if mresp.hint(if clip { "Saturation détectée sur une sortie · clic : effacer" } else { "La plus forte des sorties, gauche et droite" }).clicked() {
            self.master_meters[0].clip = false;
            self.master_meters[1].clip = false;
        }
        let lcd_r = Rect::from_center_size(pos2(r.center().x, label_r.top() - 10.0 - 13.0), vec2(110.0, 26.0));
        ua::lcd(&p, lcd_r, &ua::db_text(self.rack.session.master_db), ua::LCD, 15.0, false);
        ua::vgrad(&p, label_r, &[(0.0, hex(0xF4F5F6)), (1.0, hex(0xC9CBCF))]);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, Color32::BLACK));
        p.text(label_r.center(), Align2::CENTER_CENTER, "MAÎTRE", caps(14.0), hex(0x101113));
    }
}

/// Un plugin de la chaîne, lu une fois par image.
struct Plug {
    uid: u64,
    name: String,
    bypass: bool,
    faulted: bool,
    editor: bool,
    mix: f32,
}

/// Case de la bande d'état : deux lignes (nom, valeur) et une alerte éventuelle.
fn state_cell(p: &Painter, r: Rect, lines: &[(&str, String)], alert: Option<(&str, Color32)>, dim: bool) {
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, hex(0x1E1F22)));
    let x0 = r.left() + 10.0;
    let x1 = r.right() - 10.0;
    let mut y = r.top() + 6.0 + 8.0;
    for (k, v) in lines {
        p.text(pos2(x0, y), Align2::LEFT_CENTER, *k, caps(11.0), hex(0x6F737A));
        p.text(pos2(x1, y), Align2::RIGHT_CENTER, v, FontId::new(13.0, strong()), if dim { hex(0x6F737A) } else { hex(0xD9DADD) });
        y += 19.0;
    }
    if let Some((t, c)) = alert {
        let g = p.layout_no_wrap(t.to_string(), caps(11.0), hex(0x101113));
        let tr = Rect::from_min_size(pos2(x0, y - 7.0), vec2(g.size().x + 12.0, 16.0));
        p.rect_filled(tr, 3.0, c);
        p.galley(pos2(tr.left() + 6.0, tr.center().y - g.size().y / 2.0), g, hex(0x101113));
    }
}

/// Texte de l'afficheur d'entrée d'un rack.
pub(super) fn input_text(cfg: &crate::session::RackConfig) -> String {
    if cfg.has_input() { format!("ENTRÉE {}", pair_label(cfg.in_l, cfg.in_r)) } else { "ENTRÉE —".to_string() }
}

pub(super) fn input_hint(cfg: &crate::session::RackConfig) -> String {
    if !cfg.has_input() {
        "Ce rack ne reçoit aucune entrée · clic : en choisir une".to_string()
    } else {
        format!("Entrée de la carte qui alimente ce rack ({}) · clic : changer", if cfg.in_l == cfg.in_r { "mono" } else { "stéréo" })
    }
}

/// Liste des entrées d'un rack, avec « Aucune entrée » à la fin.
pub(super) fn input_menu(ui: &mut egui::Ui, k: usize, cfg: &crate::session::RackConfig, choices: &[(usize, usize)], actions: &mut Vec<Action>) {
    for &(a, b) in choices {
        let label = format!("Entrée {} · {}", pair_label(a, b), if a == b { "mono" } else { "stéréo" });
        if ui.selectable_label(cfg.in_l == a && cfg.in_r == b, label).clicked() {
            actions.push(Action::SetRoute(k, (a, b), cfg.outs.clone()));
        }
    }
    ui.separator();
    let none = crate::session::NO_INPUT;
    if ui.selectable_label(!cfg.has_input(), "Aucune entrée").clicked() {
        actions.push(Action::SetRoute(k, (none, none), cfg.outs.clone()));
    }
}
