//! Page MIDI (style UA). À gauche les appareils (pédalier, clavier maître, clavier de l'ordi),
//! au centre le mode MIDI « Apprendre partout », les réglages de l'appareil choisi et ce qui
//! arrive en ce moment ; à droite les assignations, et la fenêtre pour en modifier une.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, UiBuilder};

use super::apprendre::{ago, KEYBOARD};
use super::baie::{dark_button, regular, section, SEC_INK};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::routage::{menu_row, para};
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::control::{self, Target, Trigger, ANY_DEVICE};
use crate::ui::theme::strong;
use crate::ui::widgets::Hint;

const GAP: f32 = 12.0;
const SOFT: Color32 = hex(0xC9CBCF);
const DIM: Color32 = hex(0x7C8086);
const AM_TITLE: Color32 = hex(0xFFD27A);
const AM_SOFT: Color32 = hex(0xC9A55A);
const AM_INK: Color32 = hex(0x1B1200);

/// Ce qu'une assignation commande (sans sa cible).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Go,
    Previous,
    Scene,
    MuteAll,
    RackOn,
    RackMute,
    RackSolo,
    Bypass,
}

const KINDS: [(Kind, &str); 8] = [
    (Kind::Go, "GO"),
    (Kind::Previous, "PRÉCÉDENTE"),
    (Kind::Scene, "UNE SCÈNE"),
    (Kind::MuteAll, "COUPER TOUT"),
    (Kind::RackOn, "MARCHE D'UN RACK"),
    (Kind::RackMute, "MUET D'UN RACK"),
    (Kind::RackSolo, "SOLO D'UN RACK"),
    (Kind::Bypass, "BYPASS D'UN PLUGIN"),
];

/// Assignation en cours de modification.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    /// Assignation d'origine (`None` : nouvelle).
    pub orig: Option<control::Binding>,
    pub trigger: Option<Trigger>,
    /// Appareil d'où vient le déclencheur.
    pub dev: u64,
    pub kind: Kind,
    pub scene: usize,
    pub rack: usize,
    pub plugin: Option<u64>,
}

impl Draft {
    pub fn new() -> Self {
        Draft { orig: None, trigger: None, dev: ANY_DEVICE, kind: Kind::Go, scene: 0, rack: 0, plugin: None }
    }
    /// Vise une scène (par sa place), avant ou après modification.
    pub fn is_scene(&self) -> bool {
        self.kind == Kind::Scene || self.orig.as_ref().is_some_and(|b| matches!(b.target, Target::Scene(_)))
    }
}

fn kind_of(t: Target) -> Kind {
    match t {
        Target::Next => Kind::Go,
        Target::Previous => Kind::Previous,
        Target::Scene(_) => Kind::Scene,
        Target::Mute => Kind::MuteAll,
        Target::RackOn(_) => Kind::RackOn,
        Target::RackMute(_) => Kind::RackMute,
        Target::RackSolo(_) => Kind::RackSolo,
        Target::Bypass(_) => Kind::Bypass,
    }
}

/// Couleur de famille : jeu en vert, scène en jaune, rack en magenta, plugin en cyan.
fn family(t: Target) -> Color32 {
    match t {
        Target::Next | Target::Previous | Target::Mute => ua::GREEN,
        Target::Scene(_) => ua::YELLOW,
        Target::RackOn(_) | Target::RackMute(_) | Target::RackSolo(_) => ua::MAGENTA,
        Target::Bypass(_) => ua::CYAN,
    }
}

/// Une carte d'appareil : témoin, nom, interrupteur ; en dessous le type et l'état.
/// Rend (carte cliquée, interrupteur cliqué, réponse de la carte).
#[allow(clippy::too_many_arguments)]
fn device_card(ui: &mut egui::Ui, w: f32, salt: &str, name: &str, kind: &str, on: bool, active: bool, sel: bool, sub: &str, sub_col: Color32) -> (bool, bool, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 76.0), Sense::click());
    let p = ui.painter().clone();
    if sel {
        ua::vgrad_rounded(&p, r, hex(0x3A3D42), hex(0x2E3034));
        p.rect_stroke(r, 5.0, Stroke::new(2.0, LIT), egui::StrokeKind::Inside);
    } else {
        p.rect_filled(r, 5.0, if resp.hovered() { hex(0x2A2C30) } else { hex(0x232528) });
        p.rect_stroke(r, 5.0, Stroke::new(1.0, hex(0x2E3034)), egui::StrokeKind::Inside);
    }
    let y1 = r.top() + 24.0;
    ua::led(&p, pos2(r.left() + 19.0, y1), 5.0, if active { ua::AMBER } else { hex(0x3A3D41) }, active);
    let sw = Rect::from_min_size(pos2(r.right() - 14.0 - 46.0, y1 - 12.0), vec2(46.0, 24.0));
    let nf = FontId::new(16.0, strong());
    let x = r.left() + 34.0;
    p.text(pos2(x, y1), Align2::LEFT_CENTER, fit(&p, name, &nf, sw.left() - 10.0 - x), nf, if on { LIT } else { SEC_INK });
    let swr = ua::switch(ui, sw, egui::Id::unique(("midi_sw", salt)), on);
    let y2 = r.bottom() - 22.0;
    let cf = caps(11.0);
    let g = p.layout_no_wrap(kind.to_string(), cf.clone(), SOFT);
    let cr = Rect::from_min_size(pos2(r.left() + 14.0, y2 - 10.0), vec2(g.size().x + 12.0, 20.0));
    p.rect_filled(cr, 3.0, hex(0x1B1C1E));
    p.text(cr.center(), Align2::CENTER_CENTER, kind, cf, SOFT);
    let sf = regular(12.0);
    p.text(pos2(cr.right() + 8.0, y2), Align2::LEFT_CENTER, fit(&p, sub, &sf, r.right() - 14.0 - cr.right() - 8.0), sf, sub_col);
    (resp.clicked() && !swr.clicked(), swr.clicked(), resp)
}

/// « 12 assignations ».
fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n > 1 { "s" } else { "" })
}

impl App {
    /// La cible du brouillon, si elle est complète.
    fn draft_target(&self, d: &Draft) -> Option<Target> {
        let racks = &self.rack.session.racks;
        Some(match d.kind {
            Kind::Go => Target::Next,
            Kind::Previous => Target::Previous,
            Kind::MuteAll => Target::Mute,
            Kind::Scene => {
                if d.scene >= self.rack.session.snapshots.len() {
                    return None;
                }
                Target::Scene(d.scene)
            }
            Kind::RackOn => Target::RackOn(racks.get(d.rack)?.id),
            Kind::RackMute => Target::RackMute(racks.get(d.rack)?.id),
            Kind::RackSolo => Target::RackSolo(racks.get(d.rack)?.id),
            Kind::Bypass => Target::Bypass(d.plugin.filter(|u| self.rack.locate(*u).is_some())?),
        })
    }

    /// Ouvre une assignation existante dans la fenêtre de modification.
    pub(super) fn edit_binding(&mut self, b: control::Binding) {
        let mut d = Draft::new();
        d.orig = Some(b);
        d.trigger = Some(b.trigger);
        d.dev = b.dev;
        d.kind = kind_of(b.target);
        match b.target {
            Target::Scene(k) => d.scene = k,
            Target::RackOn(id) | Target::RackMute(id) | Target::RackSolo(id) => d.rack = self.rack.rack_index(id).unwrap_or(0),
            Target::Bypass(uid) => {
                d.plugin = Some(uid);
                d.rack = self.rack.locate(uid).map_or(0, |(k, _)| k);
            }
            _ => {}
        }
        self.midi_draft = Some(d);
        self.midi_learn_draft = false;
    }

    /// Nom de l'appareil d'une assignation ou d'une ligne du journal.
    fn dev_name(&self, dev: u64) -> String {
        if dev == KEYBOARD {
            return "Clavier de l'ordi".into();
        }
        if dev == ANY_DEVICE {
            return "tous les appareils".into();
        }
        self.rack
            .session
            .midi_devices
            .iter()
            .map(|d| d.name.clone())
            .chain(self.midi_ports.iter().cloned())
            .find(|n| control::device_id(n) == dev)
            .unwrap_or_else(|| "appareil inconnu".into())
    }

    pub(super) fn midi_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Pages);
        let rest = Rect::from_min_max(pos2(nav.right(), area.top()), area.max);
        let w = rest.width();
        let left_w = (w * 0.21).clamp(260.0, 340.0);
        let right_w = (w * 0.26).clamp(320.0, 420.0);
        let left = Rect::from_min_size(rest.min, vec2(left_w, rest.height()));
        let right = Rect::from_min_max(pos2(rest.right() - right_w, rest.top()), rest.max);
        let center = Rect::from_min_max(pos2(left.right(), rest.top()), pos2(right.left(), rest.bottom())).shrink(GAP);
        self.midi_left(ui, left);
        self.midi_center(ui, center);
        self.midi_right(ui, right);
        let ctx = ui.ctx().clone();
        self.assign_dialog(&ctx);
    }

    // -----------------------------------------------------------------------
    // Appareils
    // -----------------------------------------------------------------------
    fn midi_left(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, hex(0x1A1B1D));
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let inner = r.shrink(12.0);
        let devs = self.midi_devices();
        section(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 20.0)), "APPAREILS", &(devs.len() + 1).to_string());
        let btn = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 30.0), inner.max);
        if dark_button(ui, btn, egui::Id::unique("midi_refresh"), "ACTUALISER", true, 11.0)
            .hint("Relire les appareils MIDI branchés (Rack Live le fait aussi toutes les deux secondes)")
            .clicked()
        {
            self.midi_sync(true);
        }
        let list = Rect::from_min_max(pos2(inner.left(), inner.top() + 28.0), pos2(inner.right(), btn.top() - 10.0));
        let mut toggle: Option<(String, bool)> = None;
        let mut select: Option<Option<String>> = None;
        let mut keys_toggle = false;
        let binds = self.rack.session.midi_bindings.clone();
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("midi_devs").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let w = ui.available_width();
                for d in &devs {
                    let id = control::device_id(&d.cfg.name);
                    let n = binds.iter().filter(|b| b.dev == id || (b.dev == ANY_DEVICE && !matches!(b.trigger, Trigger::Key(_)))).count();
                    let chans = match d.cfg.channel {
                        None => "tous les canaux".to_string(),
                        Some(c) => format!("canal {}", c + 1),
                    };
                    let failed = d.cfg.on && d.present && !d.listening && self.midi_failed.contains(&d.cfg.name);
                    let (sub, col) = if !d.present {
                        (format!("débranché · {}", plural(n, "assignation")), DIM)
                    } else if failed {
                        ("ne s'ouvre pas : un autre logiciel l'utilise ?".to_string(), ua::RED_INK)
                    } else {
                        (format!("{} · {chans}", plural(n, "assignation")), SEC_INK)
                    };
                    let sel = self.midi_sel.as_deref() == Some(d.cfg.name.as_str());
                    let (clicked, sw, resp) = device_card(ui, w, &d.cfg.name, &d.cfg.name, "MIDI", d.cfg.on, self.midi_active(id, 350), sel, &sub, col);
                    let _ = resp.hint(if d.cfg.on { "Écouté par Rack Live · l'interrupteur l'éteint (il redevient libre pour les autres logiciels)" } else { "Éteint : Rack Live ne l'écoute pas · l'interrupteur l'allume" });
                    if clicked {
                        select = Some(Some(d.cfg.name.clone()));
                    }
                    if sw {
                        toggle = Some((d.cfg.name.clone(), !d.cfg.on));
                        select = Some(Some(d.cfg.name.clone()));
                    }
                }
                let nk = binds.iter().filter(|b| matches!(b.trigger, Trigger::Key(_))).count();
                let keys_on = self.rack.session.keys_on;
                let (clicked, sw, resp) = device_card(ui, w, "clavier", "Clavier de l'ordi", "INTÉGRÉ", keys_on, self.midi_active(KEYBOARD, 350), self.midi_sel.is_none(), &format!("{} · toujours là", plural(nk, "touche")), SEC_INK);
                let _ = resp.hint("Les lettres A à Z peuvent piloter une commande, quand Rack Live est au premier plan");
                if clicked {
                    select = Some(None);
                }
                if sw {
                    keys_toggle = true;
                    select = Some(None);
                }
                // Invitation à brancher : le texte passe à la ligne si la colonne est étroite.
                const INVITE: &str = "Branche un appareil : il apparaît ici tout seul";
                let mut g = para(ui.painter(), INVITE, 14.0, DIM, w - 40.0);
                if g.rows.len() > 1 {
                    let g13 = para(ui.painter(), INVITE, 13.0, DIM, w - 40.0);
                    if g13.rows.len() == 1 {
                        g = g13;
                    }
                }
                let (hr, _) = ui.allocate_exact_size(vec2(w, (g.size().y + 24.0).max(46.0)), Sense::hover());
                let p = ui.painter();
                let st = Stroke::new(1.0, hex(0x3A3D42));
                for (a, b) in [(hr.left_top(), hr.right_top()), (hr.right_top(), hr.right_bottom()), (hr.right_bottom(), hr.left_bottom()), (hr.left_bottom(), hr.left_top())] {
                    p.extend(egui::Shape::dashed_line(&[a, b], st, 5.0, 4.0));
                }
                ua::led(p, pos2(hr.left() + 19.0, hr.center().y), 5.0, hex(0x3A3D41), false);
                p.galley(pos2(hr.left() + 30.0, hr.center().y - g.size().y / 2.0), g, DIM);
            });
        });
        if let Some(s) = select {
            self.midi_sel = s;
        }
        if let Some((name, on)) = toggle {
            self.midi_device_mut(&name).on = on;
            self.midi_sync(true);
        }
        if keys_toggle {
            self.rack.session.keys_on = !self.rack.session.keys_on;
            self.rack.mark_dirty();
        }
    }

    // -----------------------------------------------------------------------
    // Centre : mode MIDI, réglages de l'appareil, ce qui arrive
    // -----------------------------------------------------------------------
    fn midi_center(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        let t = p.text(pos2(r.left() + 2.0, r.top() + 20.0), Align2::LEFT_CENTER, "MIDI", FontId::new(26.0, strong()), LIT);
        let f = regular(14.0);
        p.text(pos2(t.right() + 16.0, r.top() + 22.0), Align2::LEFT_CENTER, fit(&p, "Tes appareils, ce qu'ils envoient, et ce qu'ils pilotent", &f, r.right() - t.right() - 18.0), f, SEC_INK);
        let y = r.top() + 39.0 + GAP;
        let y = self.learn_card(ui, Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 0.0))) + GAP;
        let sr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 138.0));
        self.device_settings(ui, sr);
        self.midi_monitor(ui, Rect::from_min_max(pos2(r.left(), sr.bottom() + GAP), r.max));
    }

    /// Bandeau du mode MIDI ; rend son bas.
    fn learn_card(&mut self, ui: &mut egui::Ui, top: Rect) -> f32 {
        let p = ui.painter().clone();
        let on = self.learn_all;
        let label = if on { "TERMINÉ" } else { "LANCER" };
        let bf = caps(13.0);
        let bw = p.layout_no_wrap(label.into(), bf.clone(), AM_INK).size().x + 36.0;
        let tx = top.left() + 48.0;
        let text_w = top.right() - 18.0 - bw - 20.0 - tx;
        let sentence = para(&p, "Toute l'appli passe en ambre : clique un bouton, touche ta pédale ou une touche du clavier. C'est assigné.", 13.0, AM_SOFT, text_w);
        let h = (16.0 + 24.0 + 2.0 + sentence.size().y + 14.0).max(78.0);
        let r = Rect::from_min_size(top.min, vec2(top.width(), h));
        p.rect_filled(r.expand(4.0), 10.0, Color32::from_rgba_unmultiplied(255, 176, 32, 16));
        ua::vgrad_rounded(&p, r, hex(0x3A2A0A), hex(0x251B07));
        p.rect_stroke(r, 6.0, Stroke::new(1.0, ua::AMBER), egui::StrokeKind::Inside);
        ua::led(&p, pos2(r.left() + 25.0, r.center().y), 7.0, ua::AMBER, true);
        let tf = caps(18.0);
        let title = "MODE MIDI · APPRENDRE PARTOUT";
        let tsize = if p.layout_no_wrap(title.into(), tf.clone(), AM_TITLE).size().x > text_w { caps(15.0) } else { tf };
        let ty = r.top() + 16.0 + 11.0;
        p.text(pos2(tx, ty), Align2::LEFT_CENTER, title, tsize, AM_TITLE);
        p.galley(pos2(tx, ty + 13.0), sentence, AM_SOFT);
        let br = Rect::from_min_size(pos2(r.right() - 18.0 - bw, r.center().y - 20.0), vec2(bw, 40.0));
        let resp = ui.interact(br, egui::Id::unique("midi_learn_all"), Sense::click());
        p.rect_filled(br, 5.0, if resp.hovered() { hex(0xFFC24D) } else { ua::AMBER });
        p.text(br.center(), Align2::CENTER_CENTER, label, bf, AM_INK);
        let hint = if on { "Quitter le mode MIDI (Échap)" } else { "Toute l'appli passe en ambre : chaque bouton qui se pilote est cerclé" };
        if resp.hint(hint).clicked() {
            self.set_learn_all(!on);
        }
        r.bottom()
    }

    /// Réglages de l'appareil choisi.
    fn device_settings(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let inner = r.shrink(16.0);
        let label_w = (inner.width() * 0.36).min(230.0);
        let row = |i: usize| inner.top() + 30.0 + 12.0 + 16.0 + i as f32 * 44.0;
        let kf = regular(13.0);
        let title = |name: &str, sub: &str| {
            let nf = FontId::new(22.0, strong());
            let t = p.text(pos2(inner.left(), inner.top() + 14.0), Align2::LEFT_CENTER, fit(&p, name, &nf, inner.width() * 0.6), nf, LIT);
            p.text(pos2(t.right() + 12.0, inner.top() + 16.0), Align2::LEFT_CENTER, sub, regular(13.0), SEC_INK);
        };
        let dev = self.midi_sel.clone().and_then(|n| self.midi_devices().into_iter().find(|d| d.cfg.name == n));
        let Some(d) = dev else {
            // Le clavier de l'ordi.
            title("Clavier de l'ordi", "réglages de l'appareil");
            let vf = FontId::new(14.0, strong());
            let vx = inner.left() + label_w + 12.0;
            for (i, (k, v)) in [
                ("Touches assignables", "Lettres A à Z, quand Rack Live est au premier plan"),
                ("Touches fixes", "Espace : GO · 1 à 9 : scènes · flèches : précédente, suivante"),
            ]
            .into_iter()
            .enumerate()
            {
                p.text(pos2(inner.left(), row(i)), Align2::LEFT_CENTER, k, kf.clone(), SOFT);
                p.text(pos2(vx, row(i)), Align2::LEFT_CENTER, fit(&p, v, &vf, inner.right() - vx), vf.clone(), if i == 0 { ua::LCD } else { SOFT });
            }
            return;
        };
        title(&d.cfg.name, if d.present { "réglages de l'appareil" } else { "débranché · réglages gardés" });
        let name = d.cfg.name.clone();
        // Canaux écoutés.
        p.text(pos2(inner.left(), row(0)), Align2::LEFT_CENTER, "Canaux écoutés", kf.clone(), SOFT);
        let dr = Rect::from_min_max(pos2(inner.left() + label_w + 12.0, row(0) - 16.0), pos2(inner.right(), row(0) + 16.0));
        let resp = ui.interact(dr, egui::Id::unique(("midi_chan", &name)), Sense::click());
        ua::well(&p, dr, false);
        if resp.hovered() {
            p.rect_stroke(dr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(50)), egui::StrokeKind::Inside);
        }
        let cur = match d.cfg.channel {
            None => "Tous".to_string(),
            Some(c) => format!("Canal {}", c + 1),
        };
        p.text(pos2(dr.left() + 10.0, dr.center().y), Align2::LEFT_CENTER, cur, FontId::new(14.0, strong()), ua::LCD);
        ua::caret(&p, pos2(dr.right() - 14.0, dr.center().y), SEC_INK);
        let resp = resp.hint("Les messages des autres canaux sont ignorés (ils restent visibles ci-dessous)");
        let mut pick: Option<Option<u8>> = None;
        egui::Popup::menu(&resp).width(dr.width()).show(|ui| {
            egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                if menu_row(ui, "Tous", "les 16 canaux") {
                    pick = Some(None);
                }
                for c in 0..16u8 {
                    if menu_row(ui, &format!("Canal {}", c + 1), "") {
                        pick = Some(Some(c));
                    }
                }
            });
        });
        if let Some(c) = pick {
            self.midi_device_mut(&name).channel = c;
        }
        // Program change.
        p.text(pos2(inner.left(), row(1)), Align2::LEFT_CENTER, "Program change N › scène N", kf, SOFT);
        let sw = Rect::from_min_size(pos2(inner.left() + label_w + 12.0, row(1) - 12.0), vec2(46.0, 24.0));
        if ua::switch(ui, sw, egui::Id::unique(("midi_pc", &name)), d.cfg.program_change).hint("Program change 0 : scène 1, 1 : scène 2…").clicked() {
            let m = self.midi_device_mut(&name);
            m.program_change = !m.program_change;
        }
        let g = para(&p, "pour les pédaliers qui envoient des numéros de programme", 12.0, SEC_INK, inner.right() - sw.right() - 12.0);
        p.galley(pos2(sw.right() + 12.0, row(1) - g.size().y / 2.0), g, SEC_INK);
    }

    /// Ce qui arrive en ce moment, le plus récent en haut.
    fn midi_monitor(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let inner = r.shrink(16.0);
        section(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 20.0)), "CE QUI ARRIVE EN CE MOMENT", "");
        let well = Rect::from_min_max(pos2(inner.left(), inner.top() + 28.0), inner.max);
        p.rect_filled(well, 6.0, ua::WELL_BG);
        p.line_segment([well.left_top() + vec2(4.0, 0.5), well.right_top() + vec2(-4.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
        if self.midi_log.is_empty() {
            let f = regular(14.0);
            p.text(well.center(), Align2::CENTER_CENTER, fit(&p, "Rien reçu pour l'instant : touche ta pédale ou ton contrôleur", &f, well.width() - 20.0), f, DIM);
            return;
        }
        let msg_w = if well.width() > 560.0 { 200.0 } else { 170.0 };
        let mut y = well.top() + 8.0;
        let rows: Vec<(std::time::Instant, u64, String, String)> = self.midi_log.iter().map(|l| (l.at, l.dev, l.msg.clone(), l.result.clone())).collect();
        for (i, (at, dev, msg, result)) in rows.into_iter().enumerate() {
            if y + 32.0 > well.bottom() - 6.0 {
                break;
            }
            let rr = Rect::from_min_size(pos2(well.left() + 8.0, y), vec2(well.width() - 16.0, 32.0));
            if i == 0 && at.elapsed().as_secs_f32() < 1.5 {
                p.rect_filled(rr, 4.0, Color32::from_rgba_unmultiplied(255, 176, 32, 20));
            }
            let x = rr.left() + 10.0;
            p.text(pos2(x, rr.center().y), Align2::LEFT_CENTER, ago(at), regular(12.0), DIM);
            let mf = FontId::new(13.0, strong());
            p.text(pos2(x + 72.0, rr.center().y), Align2::LEFT_CENTER, fit(&p, &msg, &mf, msg_w - 8.0), mf, ua::AMBER);
            let rf = regular(13.0);
            let rx = x + 72.0 + msg_w;
            p.text(pos2(rx, rr.center().y), Align2::LEFT_CENTER, fit(&p, &result, &rf, rr.right() - rx - 8.0), rf, SOFT);
            let _ = ui.interact(rr, egui::Id::unique(("midi_log", i)), Sense::hover()).hint(format!("Venu de : {}", self.dev_name(dev)));
            y += 34.0;
        }
    }

    // -----------------------------------------------------------------------
    // Assignations
    // -----------------------------------------------------------------------
    fn midi_right(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let inner = r.shrink(14.0);
        let binds = self.rack.session.midi_bindings.clone();
        section(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 20.0)), "ASSIGNATIONS", &binds.len().to_string());
        let help = para(&p, "Clique une ligne pour la modifier (déclencheur, action, cible). Le plus simple reste le mode MIDI.", 12.0, SEC_INK, inner.width());
        let help_top = inner.bottom() - help.size().y;
        p.galley(pos2(inner.left(), help_top), help, SEC_INK);
        let br = Rect::from_min_max(pos2(inner.left(), help_top - 10.0 - 36.0), pos2(inner.right(), help_top - 10.0));
        if dark_button(ui, br, egui::Id::unique("midi_new"), "+ NOUVELLE ASSIGNATION", true, 12.0).hint("Choisir le déclencheur, l'action et sa cible").clicked() {
            self.midi_draft = Some(Draft::new());
            self.midi_learn_draft = false;
        }
        let list = Rect::from_min_max(pos2(inner.left(), inner.top() + 28.0), pos2(inner.right(), br.top() - 12.0));
        if binds.is_empty() {
            let g = para(&p, "Aucune assignation : lance le mode MIDI, ou crée-en une ici.", 13.0, SEC_INK, list.width());
            p.galley(list.min + vec2(2.0, 4.0), g, SEC_INK);
            return;
        }
        let many = self.rack.session.midi_devices.len() > 1;
        let mut edit = None;
        let mut remove = None;
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("midi_binds").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let w = ui.available_width();
                for (i, b) in binds.iter().enumerate() {
                    let (rr, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
                    let p = ui.painter().clone();
                    p.rect_filled(rr, 4.0, if resp.hovered() { hex(0x2C2E32) } else { hex(0x232528) });
                    let tw = 130.0f32.min(w * 0.38);
                    let tr = Rect::from_min_size(pos2(rr.left() + 10.0, rr.center().y - 13.0), vec2(tw, 26.0));
                    ua::well(&p, tr, false);
                    let tf = FontId::new(12.0, strong());
                    p.text(tr.center(), Align2::CENTER_CENTER, fit(&p, &b.trigger.tag(), &tf, tw - 8.0), tf, ua::AMBER);
                    let sq = Rect::from_center_size(pos2(tr.right() + 14.0, rr.center().y), vec2(8.0, 8.0));
                    p.rect_filled(sq, 2.0, family(b.target));
                    let xr = Rect::from_center_size(pos2(rr.right() - 13.0, rr.center().y), vec2(20.0, 24.0));
                    let label = self.target_label(b.target);
                    let lf = FontId::new(14.0, strong());
                    p.text(pos2(sq.right() + 10.0, rr.center().y), Align2::LEFT_CENTER, fit(&p, &label, &lf, xr.left() - sq.right() - 14.0), lf, LIT);
                    let xresp = ui.interact(xr, egui::Id::unique(("midi_del", i)), Sense::click());
                    p.text(xr.center(), Align2::CENTER_CENTER, "×", FontId::new(17.0, strong()), if xresp.hovered() { ua::RED_INK } else { hex(0x6C7076) });
                    if xresp.hint("Retirer cette assignation").clicked() {
                        remove = Some(*b);
                    } else if resp.clicked() {
                        edit = Some(*b);
                    }
                    let from = if many && !matches!(b.trigger, Trigger::Key(_)) { format!("{} · ", self.dev_name(b.dev)) } else { String::new() };
                    let _ = resp.hint(format!("{from}{} › {label} · clic : modifier", b.trigger.label()));
                }
            });
        });
        if let Some(b) = remove {
            self.rack.session.midi_bindings.retain(|x| *x != b);
            self.rack.mark_dirty();
            self.rack.info(format!("Assignation retirée : {}", self.target_label(b.target)));
        } else if let Some(b) = edit {
            self.edit_binding(b);
        }
    }

    /// Fenêtre de création ou de modification d'une assignation.
    fn assign_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.midi_draft.clone() else { return };
        let cadre = Frame::NONE.fill(hex(0x232528)).stroke(Stroke::new(1.0, hex(0x3A3D42))).corner_radius(8).inner_margin(Margin::same(22));
        let (mut save, mut delete, mut close) = (false, false, false);
        let waiting = self.midi_learn_draft;
        let mut toggle_wait = false;
        let racks: Vec<String> = self.rack.session.racks.iter().map(|r| r.name.clone()).collect();
        let scenes: Vec<String> = self.rack.session.snapshots.iter().enumerate().map(|(i, s)| format!("{} · {}", i + 1, s.name)).collect();
        let target = self.draft_target(&d);
        let trig_clash = d.trigger.and_then(|t| {
            self.rack
                .session
                .midi_bindings
                .iter()
                .find(|b| b.trigger == t && (b.dev == d.dev || b.dev == ANY_DEVICE || d.dev == ANY_DEVICE) && Some(**b) != d.orig)
                .map(|b| self.target_label(b.target))
        });
        let target_clash = target.and_then(|t| self.rack.session.midi_bindings.iter().find(|b| b.target == t && Some(**b) != d.orig).map(|b| b.trigger.tag()));
        let dev_text = match d.trigger {
            Some(Trigger::Key(_)) => "clavier de l'ordi".to_string(),
            Some(_) => self.dev_name(d.dev),
            None => String::new(),
        };
        let plugs: Vec<(u64, String)> =
            self.rack.chains.get(d.rack).map(|c| c.plugins.iter().enumerate().map(|(i, p)| (p.uid, format!("{} · {}", i + 1, p.entry.name))).collect()).unwrap_or_default();
        let rep = egui::Modal::new(egui::Id::unique("midi_assign")).frame(cadre).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(if d.orig.is_some() { "Modifier l'assignation" } else { "Nouvelle assignation" }).font(FontId::new(20.0, strong())).color(ua::INK_D));
            ui.add_space(4.0);
            ui.label(RichText::new("DÉCLENCHEUR").font(caps(11.0)).color(SEC_INK));
            ui.horizontal(|ui| {
                let (wr, _) = ui.allocate_exact_size(vec2(520.0 - 130.0, 40.0), Sense::hover());
                let p = ui.painter();
                ua::well(p, wr, false);
                if waiting {
                    p.rect_stroke(wr, 3.0, Stroke::new(1.5, ua::AMBER), egui::StrokeKind::Inside);
                }
                let (t, c) = match (waiting, d.trigger) {
                    (true, _) => ("Touche ta pédale, ton contrôleur ou une touche…".to_string(), ua::AMBER),
                    (false, Some(t)) => (t.tag(), ua::AMBER),
                    (false, None) => ("Aucun : clique Apprendre".to_string(), DIM),
                };
                let f = FontId::new(14.0, strong());
                let tw = if !waiting && !dev_text.is_empty() { wr.width() * 0.6 } else { wr.width() - 24.0 };
                p.text(pos2(wr.left() + 12.0, wr.center().y), Align2::LEFT_CENTER, fit(p, &t, &f, tw), f, c);
                if !waiting && !dev_text.is_empty() {
                    let sf = regular(12.0);
                    p.text(pos2(wr.right() - 10.0, wr.center().y), Align2::RIGHT_CENTER, fit(p, &dev_text, &sf, wr.width() * 0.35), sf, SEC_INK);
                }
                let (br, _) = ui.allocate_exact_size(vec2(120.0, 40.0), Sense::hover());
                let label = if waiting { "ANNULER" } else { "APPRENDRE" };
                if ua::button(ui, br, egui::Id::unique("assign_learn"), Label::Text(label), waiting.then_some(ua::AMBER), AM_INK, true, 12.0).clicked() {
                    toggle_wait = true;
                }
            });
            if let Some(other) = &trig_clash {
                ui.label(RichText::new(format!("Ce déclencheur pilote déjà « {other} » : il sera remplacé.")).font(regular(13.0)).color(ua::AMBER));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("ACTION").font(caps(11.0)).color(SEC_INK));
            for pair in KINDS.chunks(2) {
                ui.horizontal(|ui| {
                    for (k, label) in pair {
                        let (kr, _) = ui.allocate_exact_size(vec2(256.0, 34.0), Sense::hover());
                        if ua::button(ui, kr, egui::Id::unique(("assign_kind", *label)), Label::Text(label), (d.kind == *k).then_some(LIT), LIT_INK, true, 12.0).clicked() {
                            d.kind = *k;
                        }
                    }
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new("CIBLE").font(caps(11.0)).color(SEC_INK));
            match d.kind {
                Kind::Go | Kind::Previous | Kind::MuteAll => {
                    ui.label(RichText::new("Pas de cible à choisir : ça vaut pour tout le show.").font(regular(14.0)).color(SOFT));
                }
                Kind::Scene => {
                    if scenes.is_empty() {
                        ui.label(RichText::new("Aucune scène : crée-les dans la page Scènes.").font(regular(14.0)).color(ua::AMBER));
                    } else {
                        egui::ComboBox::from_id_salt("assign_scene").width(520.0).selected_text(scenes.get(d.scene).cloned().unwrap_or_else(|| "Choisir…".into())).show_ui(ui, |ui| {
                            for (i, n) in scenes.iter().enumerate() {
                                ui.selectable_value(&mut d.scene, i, n);
                            }
                        });
                    }
                }
                Kind::RackOn | Kind::RackMute | Kind::RackSolo | Kind::Bypass => {
                    let before = d.rack;
                    egui::ComboBox::from_id_salt("assign_rack").width(520.0).selected_text(racks.get(d.rack).cloned().unwrap_or_else(|| "Choisir un rack…".into())).show_ui(ui, |ui| {
                        for (i, n) in racks.iter().enumerate() {
                            ui.selectable_value(&mut d.rack, i, n);
                        }
                    });
                    if d.rack != before {
                        d.plugin = None;
                    }
                    if d.kind == Kind::Bypass && d.rack == before {
                        if plugs.is_empty() {
                            ui.label(RichText::new("Ce rack n'a aucun plugin.").font(regular(14.0)).color(ua::AMBER));
                        } else {
                            let cur = plugs.iter().find(|(u, _)| Some(*u) == d.plugin).map(|x| x.1.clone());
                            egui::ComboBox::from_id_salt("assign_plugin").width(520.0).selected_text(cur.unwrap_or_else(|| "Choisir un plugin…".into())).show_ui(ui, |ui| {
                                for (u, n) in &plugs {
                                    ui.selectable_value(&mut d.plugin, Some(*u), n);
                                }
                            });
                        }
                    }
                }
            }
            if let Some(t) = &target_clash {
                ui.label(RichText::new(format!("Déjà pilotée par {t} : ce sera remplacé.")).font(regular(13.0)).color(ua::AMBER));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = d.trigger.is_some() && target.is_some();
                let (sr, _) = ui.allocate_exact_size(vec2(150.0, 34.0), Sense::hover());
                let resp = ua::button(ui, sr, egui::Id::unique("assign_save"), Label::Text("ENREGISTRER"), ok.then_some(ua::GREEN), hex(0x04140A), true, 12.0);
                if !ok {
                    ui.painter().rect_filled(sr, 4.0, Color32::from_black_alpha(130));
                }
                if ok && resp.clicked() {
                    save = true;
                }
                let (cr, _) = ui.allocate_exact_size(vec2(130.0, 34.0), Sense::hover());
                if dark_button(ui, cr, egui::Id::unique("assign_cancel"), "ANNULER", true, 12.0).clicked() {
                    close = true;
                }
                if d.orig.is_some() {
                    ui.add_space((ui.available_width() - 130.0).max(0.0));
                    let (xr, _) = ui.allocate_exact_size(vec2(130.0, 34.0), Sense::hover());
                    if ua::button(ui, xr, egui::Id::unique("assign_delete"), Label::Text("SUPPRIMER"), None, LIT_INK, true, 12.0).hint("Retirer cette assignation").clicked() {
                        delete = true;
                    }
                }
            });
        });
        if toggle_wait {
            self.midi_learn_draft = !waiting;
        }
        // Le déclencheur a pu être appris pendant cette image (pédale, touche).
        if let Some(cur) = &self.midi_draft {
            if cur.trigger != d.trigger && cur.trigger.is_some() {
                d.trigger = cur.trigger;
                d.dev = cur.dev;
            }
        }
        if save {
            if let (Some(trig), Some(t)) = (d.trigger, self.draft_target(&d)) {
                if let Some(o) = d.orig {
                    self.rack.session.midi_bindings.retain(|b| *b != o);
                }
                control::learn(&mut self.rack.session.midi_bindings, d.dev, trig, t);
                self.rack.mark_dirty();
                self.rack.info(format!("MIDI : {} › {}", trig.tag(), self.target_label(t)));
            }
            close = true;
        }
        if delete {
            if let Some(o) = d.orig {
                self.rack.session.midi_bindings.retain(|b| *b != o);
                self.rack.mark_dirty();
            }
            close = true;
        }
        if close || (rep.should_close() && !waiting) {
            self.midi_draft = None;
            self.midi_learn_draft = false;
            return;
        }
        self.midi_draft = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::super::apprendre::msg_text;
    use super::{kind_of, plural, Kind, KINDS};
    use crate::control::Target;

    #[test]
    fn the_log_reads_like_the_mockup() {
        assert_eq!(msg_text(&[0xB0, 21, 127]).as_deref(), Some("CC 21 = 127 · CAN. 1"));
        assert_eq!(msg_text(&[0x99, 36, 100]).as_deref(), Some("NOTE 36 · CAN. 10"));
        assert_eq!(msg_text(&[0x99, 36, 0]), None, "note relâchée : pas dans le journal");
        assert_eq!(msg_text(&[0x89, 36, 64]), None);
        assert_eq!(msg_text(&[0xC0, 3, 0]).as_deref(), Some("PROGRAM 3 · CAN. 1"));
        assert_eq!(plural(1, "assignation"), "1 assignation");
        assert_eq!(plural(12, "assignation"), "12 assignations");
    }

    #[test]
    fn every_target_has_a_kind() {
        assert_eq!(kind_of(Target::Next), Kind::Go);
        assert_eq!(kind_of(Target::Scene(2)), Kind::Scene);
        assert_eq!(kind_of(Target::Bypass(7)), Kind::Bypass);
        assert_eq!(kind_of(Target::RackSolo(1)), Kind::RackSolo);
        assert!(KINDS.iter().all(|(_, l)| l.chars().all(|c| !c.is_lowercase())));
    }
}
