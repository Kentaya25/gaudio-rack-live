//! Page MIDI (style UA). À gauche les appareils (pédalier, clavier maître, clavier de l'ordi) et
//! les réglages de celui qu'on a choisi ; au centre MIDI Learn et la liste
//! des assignations ; à droite ce qui arrive en ce moment. Et la fenêtre pour en modifier une.

use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, UiBuilder};

use super::apprendre::{ago, ear, Ear, KEYBOARD};
use super::baie::{dark_button, dashed, draw_look, look_w, panel_title, regular, Look, HEAD, SEC_INK};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::routage::{menu_row, para, SOFT};
use super::scenes::REMOVE_INK;
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::control::{self, Target, Trigger, ANY_DEVICE};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::Hint;

const AM_TITLE: Color32 = hex(0xFFD27A);
const AM_SOFT: Color32 = hex(0xC9A55A);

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
    (Kind::MuteAll, "MUTE ALL"),
    (Kind::RackOn, "BYPASS D'UN RACK"),
    (Kind::RackMute, "MUTE D'UN RACK"),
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

/// Ce que pilote une assignation, en un mot.
fn family(t: Target) -> &'static str {
    match t {
        Target::Next | Target::Previous | Target::Mute => "JEU",
        Target::Scene(_) => "SCÈNE",
        Target::RackOn(_) | Target::RackMute(_) | Target::RackSolo(_) => "RACK",
        Target::Bypass(_) => "PLUGIN",
    }
}

const UNPLUGGED: Look = ("DÉBRANCHÉ", ua::RAISED, Some(ua::SCALE_INK), ua::TITLE);
const REFUSED: Look = ("NE S'OUVRE PAS", ua::RED, None, ua::INK);

/// Hauteurs fixes de la page : carte d'appareil, ligne d'assignation, ligne reçue, et leur écart.
const CARD: f32 = 60.0;
const ROW: f32 = 50.0;
const LOG: f32 = 46.0;
const LINE_GAP: f32 = 6.0;
/// Les cinq panneaux de la page, à droite du menu.
#[derive(Clone, Copy, Debug)]
struct Panels {
    devices: Rect,
    settings: Rect,
    learn: Rect,
    binds: Rect,
    log: Rect,
}

impl Panels {
    fn of(rest: Rect) -> Self {
        let small = rest.width() < 1282.0 || rest.height() < 730.0;
        let (pad, gap) = if small { (10.0, 8.0) } else { (14.0, 12.0) };
        let r = rest.shrink(pad);
        let w = rest.width();
        // Écran plus étroit que la plus petite fenêtre (1024 de large) : les côtés cèdent au milieu.
        let k = ((1082.0 - w) / 176.0).clamp(0.0, 1.0);
        let left = (w * 0.21).clamp(272.0 - 32.0 * k, 360.0);
        let right = (w * (0.23 - 0.01 * k)).clamp(264.0 - 64.0 * k, 420.0);
        let settings = Rect::from_min_max(pos2(r.left(), r.bottom() - 138.0), pos2(r.left() + left, r.bottom()));
        let devices = Rect::from_min_max(r.min, pos2(settings.right(), settings.top() - gap));
        let log = Rect::from_min_max(pos2(r.right() - right, r.top()), r.max);
        let (x0, x1) = (devices.right() + gap, log.left() - gap);
        let learn = Rect::from_min_max(pos2(x0, r.top()), pos2(x1, r.top() + if small { 64.0 } else { 76.0 }));
        let binds = Rect::from_min_max(pos2(x0, learn.bottom() + gap), pos2(x1, r.bottom()));
        Panels { devices, settings, learn, binds, log }
    }
}

/// Une ligne d'assignation large de `w` : la commande, son écart avec le nom, le bouton RETIRER.
fn bind_cols(w: f32) -> (f32, f32, f32) {
    if w < 480.0 { (116.0, 10.0, 70.0) } else { (134.0, 14.0, 84.0) }
}

/// Ce que contient un panneau à liste, sous son titre.
fn list_of(panel: Rect) -> Rect {
    Rect::from_min_max(pos2(panel.left() + 10.0, panel.top() + HEAD), panel.max - vec2(10.0, 10.0))
}

/// Une carte d'appareil : témoin, nom, interrupteur ; en dessous ce qu'on sait de lui.
struct Card<'a> {
    name: &'a str,
    sub: &'a str,
    tag: Option<Look>,
    on: bool,
    active: bool,
    sel: bool,
}

/// Rend (carte cliquée, interrupteur cliqué, réponse de la carte).
fn device_card(ui: &mut egui::Ui, w: f32, c: &Card) -> (bool, bool, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, CARD), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, c.sel, c.name));
    let p = ui.painter().clone();
    if c.sel {
        ua::vgrad_rounded(&p, r, ua::INK_S2, ua::EDGE);
        p.rect_stroke(r, 5.0, Stroke::new(2.0, LIT), egui::StrokeKind::Inside);
    } else {
        p.rect_filled(r, 5.0, if resp.hovered() { ua::RULE_HI } else { ua::INK_S });
        p.rect_stroke(r, 5.0, Stroke::new(1.0, if resp.hovered() { ua::EDGE_HOT } else { ua::EDGE }), egui::StrokeKind::Inside);
    }
    let y1 = r.top() + 20.0;
    if c.active {
        ua::led(&p, pos2(r.left() + 16.0, y1), 4.5, ua::AMBER, true);
    } else {
        ua::led_off(&p, pos2(r.left() + 16.0, y1), 4.5);
    }
    let sw = Rect::from_center_size(pos2(r.right() - 10.0 - 26.0, r.center().y), vec2(52.0, 28.0));
    let x = r.left() + 30.0;
    let nf = FontId::new(16.0, strong());
    p.text(pos2(x, y1), Align2::LEFT_CENTER, fit(&p, c.name, &nf, sw.left() - 8.0 - x), nf, if c.on { LIT } else { ua::SOFT });
    let y2 = r.bottom() - 18.0;
    match c.tag {
        Some(l) => draw_look(&p, Rect::from_min_size(pos2(x, y2 - 10.0), vec2(look_w(&p, l, 13.0, 6.0), 20.0)), l, 13.0),
        None => {
            let f = regular(13.0);
            p.text(pos2(x, y2), Align2::LEFT_CENTER, fit(&p, c.sub, &f, sw.left() - 8.0 - x), f, if c.sel { ua::PALE } else { ua::SOFT });
        }
    }
    let swr = ua::switch(ui, sw, egui::Id::unique(("midi_sw", c.name)), c.on);
    swr.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, c.on, format!("Écouter {}", c.name)));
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
        let z = Panels::of(Rect::from_min_max(pos2(nav.right(), area.top()), area.max));
        self.midi_devices_panel(ui, z.devices);
        self.device_settings(ui, z.settings);
        self.learn_card(ui, z.learn);
        self.midi_binds(ui, z.binds);
        self.midi_monitor(ui, z.log);
        let ctx = ui.ctx().clone();
        self.assign_dialog(&ctx);
    }

    // -----------------------------------------------------------------------
    // Appareils
    // -----------------------------------------------------------------------
    fn midi_devices_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let devs = self.midi_devices();
        panel_title(&p, r, "APPAREILS", &(devs.len() + 1).to_string());
        let btn = Rect::from_min_size(pos2(r.right() - 10.0 - 104.0, r.top() + 9.0), vec2(104.0, 28.0));
        if dark_button(ui, btn, egui::Id::unique("midi_refresh"), "ACTUALISER", true, 13.0)
            .hint("Relire les appareils MIDI branchés (Rack Live le fait aussi toutes les deux secondes)")
            .clicked()
        {
            self.midi_sync(true);
        }
        let list = list_of(r);
        let mut toggle: Option<(String, bool)> = None;
        let mut select: Option<Option<String>> = None;
        let mut keys_toggle = false;
        let binds = &self.rack.session.midi_bindings;
        let out = ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("midi_devs").auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = LINE_GAP;
                let w = ui.available_width();
                for d in &devs {
                    let id = control::device_id(&d.cfg.name);
                    let n = binds.iter().filter(|b| b.dev == id).count();
                    let chans = match d.cfg.channel {
                        None => "tous les canaux".to_string(),
                        Some(c) => format!("canal {}", c + 1),
                    };
                    let sub = if n > 0 { format!("{} · {chans}", plural(n, "assignation")) } else { chans };
                    let failed = d.cfg.on && d.present && !d.listening && self.midi_failed.contains(&d.cfg.name);
                    let tag = if !d.present { Some(UNPLUGGED) } else { failed.then_some(REFUSED) };
                    let sel = self.midi_sel.as_deref() == Some(d.cfg.name.as_str());
                    let (clicked, sw, resp) = device_card(ui, w, &Card { name: &d.cfg.name, sub: &sub, tag, on: d.cfg.on, active: self.midi_active(id, 350), sel });
                    let _ = resp.hint(if failed {
                        "Un autre logiciel l'utilise sans doute : ferme-le, puis ACTUALISER"
                    } else if d.cfg.on {
                        "Écouté par Rack Live · l'interrupteur l'éteint (il redevient libre pour les autres logiciels)"
                    } else {
                        "Éteint : Rack Live ne l'écoute pas · l'interrupteur l'allume"
                    });
                    if clicked {
                        select = Some(Some(d.cfg.name.clone()));
                    }
                    if sw {
                        toggle = Some((d.cfg.name.clone(), !d.cfg.on));
                        select = Some(Some(d.cfg.name.clone()));
                    }
                }
                let nk = binds.iter().filter(|b| matches!(b.trigger, Trigger::Key(_))).count();
                let sub = if nk > 0 { plural(nk, "touche assignée").replace("touche assignées", "touches assignées") } else { "lettres A à Z".into() };
                let card = Card { name: "Clavier de l'ordi", sub: &sub, tag: None, on: self.rack.session.keys_on, active: self.midi_active(KEYBOARD, 350), sel: self.midi_sel.is_none() };
                let (clicked, sw, resp) = device_card(ui, w, &card);
                let _ = resp.hint("Les lettres A à Z peuvent piloter une commande, quand Rack Live est au premier plan");
                if clicked {
                    select = Some(None);
                }
                if sw {
                    keys_toggle = true;
                    select = Some(None);
                }
                // Invitation à brancher.
                let g = para(ui.painter(), "Branche un appareil : il apparaît ici tout seul", 13.0, ua::SOFT, w - 24.0);
                // Liste déjà pleine : l'invitation n'est pas à moitié coupée en bas, elle s'efface.
                let h = g.size().y + 18.0;
                if ui.min_rect().height() + LINE_GAP + h <= list.height() {
                    let (hr, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    let p = ui.painter();
                    dashed(p, hr.shrink(0.5), ua::EDGE_HOT);
                    p.galley(pos2(hr.left() + 12.0, hr.center().y - g.size().y / 2.0), g, ua::SOFT);
                }
            })
        });
        self.midi_scroll_mark(ui, r, list, &out.inner);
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

    /// Repère de défilement au bord droit d'un panneau.
    fn midi_scroll_mark(&self, ui: &egui::Ui, panel: Rect, list: Rect, out: &egui::scroll_area::ScrollAreaOutput<()>) {
        let track = Rect::from_min_max(pos2(panel.right() - 7.0, list.top()), pos2(panel.right() - 3.0, list.bottom()));
        ua::scroll_mark(ui.painter(), track, out.state.clamped_offset().y, out.inner_rect.height(), out.content_size.y);
    }

    /// Réglages de l'appareil choisi.
    fn device_settings(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let inner = r.shrink2(vec2(14.0, 12.0));
        let y1 = inner.top() + 10.0;
        let title = |name: &str| {
            let f = FontId::new(17.0, strong());
            p.text(pos2(inner.left(), y1), Align2::LEFT_CENTER, fit(&p, name, &f, inner.width()), f, ua::INK_D);
        };
        let dev = self.midi_sel.clone().and_then(|n| self.midi_devices().into_iter().find(|d| d.cfg.name == n));
        let Some(d) = dev else {
            // Le clavier de l'ordi : rien à régler, seulement à savoir.
            title("Clavier de l'ordi");
            let mut y = y1 + 18.0;
            for (k, v) in [("À toi", "Lettres A à Z, quand Rack Live est au premier plan"), ("Déjà pris", "Espace : GO · 1 à 9 : scènes · F9 : MUTE ALL")] {
                p.text(pos2(inner.left(), y), Align2::LEFT_TOP, k, FontId::new(13.0, strong()), ua::INK_D);
                let g = p.layout(v.into(), regular(13.0), SOFT, inner.width() - 72.0);
                let h = g.size().y;
                p.galley(pos2(inner.left() + 72.0, y), g, SOFT);
                y += h + 6.0;
            }
            return;
        };
        title(&d.cfg.name);
        let name = d.cfg.name.clone();
        // Canaux écoutés.
        let (y2, y3) = (y1 + 40.0, y1 + 80.0);
        let label = |y: f32, t: &str| p.text(pos2(inner.left(), y), Align2::LEFT_CENTER, t, regular(14.0), ua::PALE);
        let lr = label(y2, "Canaux écoutés");
        let dr = Rect::from_min_max(pos2(lr.right() + 12.0, y2 - 16.0), pos2(inner.right(), y2 + 16.0));
        let resp = ui.interact(dr, egui::Id::unique(("midi_chan", &name)), Sense::click());
        let cur = match d.cfg.channel {
            None => "Tous".to_string(),
            Some(c) => format!("Canal {}", c + 1),
        };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Canaux écoutés : {cur}")));
        ua::well(&p, dr, false);
        if resp.hovered() {
            p.rect_stroke(dr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
        }
        p.text(pos2(dr.left() + 10.0, dr.center().y), Align2::LEFT_CENTER, &cur, FontId::new(14.0, strong()), ua::LCD);
        ua::caret(&p, pos2(dr.right() - 14.0, dr.center().y), ua::SOFT);
        let resp = resp.hint("Les messages des autres canaux sont ignorés (ils restent visibles à droite)");
        let mut pick: Option<Option<u8>> = None;
        egui::Popup::menu(&resp).width(dr.width().max(190.0)).show(|ui| {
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
        label(y3, if inner.width() < 270.0 { "Program change" } else { "Program change (PC 0 › scène 1)" });
        let sw = Rect::from_min_size(pos2(inner.right() - 52.0, y3 - 14.0), vec2(52.0, 28.0));
        let resp = ua::switch(ui, sw, egui::Id::unique(("midi_pc", &name)), d.cfg.program_change);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, d.cfg.program_change, "Program change (PC 0 › scène 1)"));
        if resp.hint("Pour les pédaliers qui envoient des numéros de programme : PC 0 rappelle la scène 1, PC 1 la scène 2…").clicked() {
            let m = self.midi_device_mut(&name);
            m.program_change = !m.program_change;
        }
    }

    // -----------------------------------------------------------------------
    // MIDI Learn et assignations
    // -----------------------------------------------------------------------
    /// Bandeau de MIDI Learn.
    fn learn_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        let on = self.learn_all;
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 6.0, Color32::from_black_alpha(110));
        ua::vgrad_rounded(&p, r, hex(0x3A2A0A), hex(0x251B07));
        p.rect_stroke(r, 6.0, Stroke::new(1.0, ua::AMBER), egui::StrokeKind::Inside);
        let br = Rect::from_min_size(pos2(r.right() - 14.0 - 116.0, r.center().y - 19.0), vec2(116.0, 38.0));
        let x = r.left() + 14.0;
        let room = br.left() - 14.0 - x;
        let sentence = ["Clique un bouton n'importe où dans l'appli, touche ta pédale ou une lettre : c'est assigné.", "Clique un bouton de l'appli, puis touche ta pédale ou une lettre.", "Clique un bouton, puis touche ta pédale ou une lettre."]
            .into_iter()
            .map(|t| p.layout(t.into(), regular(13.0), AM_SOFT, room))
            .find(|g| g.rows.len() == 1)
            .unwrap_or_else(|| p.layout("Clique un bouton, puis touche ta pédale ou une lettre.".into(), regular(13.0), AM_SOFT, room));
        let top = r.center().y - (20.0 + 3.0 + sentence.size().y) / 2.0;
        p.text(pos2(x, top + 10.0), Align2::LEFT_CENTER, "MIDI LEARN", caps(17.0), AM_TITLE);
        p.galley(pos2(x, top + 23.0), sentence, AM_SOFT);
        let label = if on { "TERMINÉ" } else { "LANCER" };
        let hint = if on { "Quitter MIDI Learn (Échap)" } else { "Toute l'appli passe en ambre : chaque bouton qui se pilote est cerclé" };
        if ua::button(ui, br, egui::Id::unique("midi_learn_all"), Label::Text(label), Some(ua::AMBER), ua::AMBER_INK, true, 14.0).hint(hint).clicked() {
            self.set_learn_all(!on);
        }
    }

    /// Les assignations, dans l'ordre du concert : le jeu, les scènes, les racks, les plugins.
    fn bindings_sorted(&self) -> Vec<control::Binding> {
        let mut binds = self.rack.session.midi_bindings.clone();
        let rack = |id: u64| self.rack.rack_index(id).unwrap_or(usize::MAX);
        binds.sort_by_key(|b| match b.target {
            Target::Next => (0, 0, 0),
            Target::Previous => (0, 1, 0),
            Target::Mute => (0, 2, 0),
            Target::Scene(k) => (1, k, 0),
            Target::RackOn(id) => (2, rack(id), 0),
            Target::RackMute(id) => (2, rack(id), 1),
            Target::RackSolo(id) => (2, rack(id), 2),
            Target::Bypass(uid) => self.rack.locate(uid).map_or((3, usize::MAX, 0), |(k, i)| (3, k, i)),
        });
        binds
    }

    fn midi_binds(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let binds = self.bindings_sorted();
        panel_title(&p, r, "ASSIGNATIONS", &binds.len().to_string());
        let br = Rect::from_min_size(pos2(r.right() - 10.0 - 208.0, r.top() + 8.0), vec2(208.0, 30.0));
        if dark_button(ui, br, egui::Id::unique("midi_new"), "+ NOUVELLE ASSIGNATION", true, 13.0).hint("Choisir le déclencheur, l'action et sa cible").clicked() {
            self.midi_draft = Some(Draft::new());
            // Elle écoute dès l'ouverture : « touche ta pédale » veut dire tout de suite.
            self.midi_learn_draft = true;
        }
        let list = list_of(r);
        if binds.is_empty() {
            let c = list.center() - vec2(0.0, 14.0);
            p.text(c, Align2::CENTER_CENTER, "Aucune assignation", FontId::new(18.0, strong()), ua::INK_D);
            p.text(c + vec2(0.0, 26.0), Align2::CENTER_CENTER, "Le plus simple : LANCER MIDI Learn, juste au-dessus.", regular(14.0), SOFT);
            return;
        }
        let mut edit = None;
        let mut remove = None;
        let mut hear = None;
        let devs = self.midi_devices();
        let keys_on = self.rack.session.keys_on;
        let out = ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("midi_binds").auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = LINE_GAP;
                let w = ui.available_width();
                for b in &binds {
                    let e = ear(b, &devs, keys_on);
                    let (clicked, gone, on) = self.bind_row(ui, w, b, &e);
                    if gone {
                        remove = Some(*b);
                    } else if on {
                        hear = Some(e);
                    } else if clicked {
                        edit = Some(*b);
                    }
                }
            })
        });
        self.midi_scroll_mark(ui, r, list, &out.inner);
        if let Some(e) = hear {
            self.midi_hear(&e);
        }
        if let Some(b) = remove {
            self.drop_binding(b);
        } else if let Some(b) = edit {
            self.edit_binding(b);
        }
    }

    /// RETIRER : sans question, Ctrl+Z la remet.
    fn drop_binding(&mut self, b: control::Binding) {
        let mut all = self.rack.session.midi_bindings.clone();
        all.retain(|x| *x != b);
        let label = format!("Assignation de « {} » retirée", self.target_label(b.target));
        self.rack.info(label.clone());
        self.rack.set_bindings(&label, all);
        self.rack.say_undo();
    }

    /// Une assignation : son déclencheur, ce qu'elle pilote et d'où elle vient, RETIRER.
    /// Une commande que rien n'écoute s'éteint, dit pourquoi, et ALLUMER la réveille.
    /// Rend (ligne cliquée, RETIRER cliqué, ALLUMER cliqué).
    fn bind_row(&self, ui: &mut egui::Ui, w: f32, b: &control::Binding, e: &Ear) -> (bool, bool, bool) {
        let (r, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
        let label = self.target_label(b.target);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Modifier : {label}")));
        let p = ui.painter().clone();
        p.rect_filled(r, 5.0, if resp.hovered() { ua::RULE_HI } else { ua::INK_S });
        // Elle vient de jouer : on la repère d'un coup d'œil.
        let hit = self.midi_hit.is_some_and(|(t, target, at)| t == b.trigger && target == b.target && at.elapsed().as_secs_f32() < 1.5);
        let edge = if hit { Stroke::new(2.0, ua::AMBER) } else { Stroke::new(1.0, if resp.hovered() { ua::EDGE_HOT } else { ua::EDGE }) };
        p.rect_stroke(r, 5.0, edge, egui::StrokeKind::Inside);
        let deaf = *e != Ear::Heard;
        let (tw, tgap, dw) = bind_cols(r.width());
        let tr = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 15.0), vec2(tw, 30.0));
        ua::well(&p, tr, false);
        let tf = FontId::new(14.0, strong());
        p.text(tr.center(), Align2::CENTER_CENTER, fit(&p, &b.trigger.tag(), &tf, tr.width() - 8.0), tf, if deaf { ua::SOFT } else { ua::AMBER });
        let xr = Rect::from_min_size(pos2(r.right() - 8.0 - dw, r.center().y - 15.0), vec2(dw, 30.0));
        let x = tr.right() + tgap;
        let or = Rect::from_min_size(xr.min - vec2(84.0 + 6.0, 0.0), vec2(84.0, 30.0));
        let room = if e.fixable() { or.left() } else { xr.left() } - 10.0 - x;
        // Ce qui est piloté ; le rack se reconnaît à sa couleur.
        let k = match b.target {
            Target::RackOn(id) | Target::RackMute(id) | Target::RackSolo(id) => self.rack.rack_index(id),
            Target::Bypass(uid) => self.rack.locate(uid).map(|x| x.0),
            _ => None,
        };
        let mut lx = x;
        if let Some(c) = k.and_then(|k| self.rack.session.racks.get(k)) {
            p.rect_filled(Rect::from_center_size(pos2(x + 5.0, r.top() + 16.0), vec2(10.0, 10.0)), 2.0, rack_color(c.color));
            lx += 17.0;
        }
        let lf = FontId::new(16.0, strong());
        p.text(pos2(lx, r.top() + 16.0), Align2::LEFT_CENTER, fit(&p, &label, &lf, x + room - lx), lf, if deaf { ua::SOFT } else { LIT });
        let from = match b.trigger {
            // Rien d'allumé : le remède est dans la colonne de gauche.
            _ if *e == Ear::Off(None) => "Allume-le, à gauche".to_string(),
            Trigger::Key(_) => "Clavier de l'ordi".to_string(),
            _ if b.dev == ANY_DEVICE => "Tous les appareils".to_string(),
            _ => self.dev_name(b.dev),
        };
        let sf = regular(13.0);
        if deaf {
            let tag: Look = (e.word(), ua::AMBER, None, ua::INK);
            let l = Rect::from_min_size(pos2(x, r.bottom() - 23.0), vec2(look_w(&p, tag, 13.0, 6.0), 18.0));
            draw_look(&p, l, tag, 13.0);
            p.text(pos2(l.right() + 8.0, l.center().y), Align2::LEFT_CENTER, fit(&p, &from, &sf, x + room - l.right() - 8.0), sf, ua::SOFT);
        } else {
            p.text(pos2(x, r.bottom() - 14.0), Align2::LEFT_CENTER, fit(&p, &format!("{} · {from}", family(b.target)), &sf, room), sf, ua::SOFT);
        }
        let on = e.fixable() && {
            let text = if matches!(e, Ear::Refused(_)) { "RÉESSAYER" } else { "ALLUMER" };
            ua::button(ui, or, egui::Id::unique(("midi_hear", b.trigger, b.dev)), Label::Text(text), Some(ua::AMBER), ua::AMBER_INK, true, 13.0).hint(format!("{} : clique pour l'écouter", e.why())).clicked()
        };
        let xresp = ua::button_ink(ui, xr, egui::Id::unique(("midi_del", b.trigger, b.dev)), "RETIRER", REMOVE_INK, 13.0);
        let gone = xresp.hint(format!("Retirer cette assignation : {label}")).clicked();
        let clicked = resp.clicked() && !gone && !on;
        let _ = resp.hint(if deaf { format!("Ne joue pas pour l'instant. {}", e.why()) } else { format!("{} › {label} · clic : modifier", b.trigger.label()) });
        (clicked, gone, on)
    }

    // -----------------------------------------------------------------------
    // Ce qui arrive
    // -----------------------------------------------------------------------
    /// Ce qui arrive en ce moment, le plus récent en haut.
    fn midi_monitor(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "MIDI IN", "");
        let well = list_of(r);
        p.rect_filled(well, 5.0, ua::WELL_BG);
        p.line_segment([well.left_top() + vec2(4.0, 0.5), well.right_top() + vec2(-4.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
        if self.midi_log.is_empty() {
            let c = well.center() - vec2(0.0, 24.0);
            p.text(c, Align2::CENTER_CENTER, "Rien reçu", FontId::new(18.0, strong()), ua::INK_D);
            let g = p.layout("Touche ta pédale, ton contrôleur ou une lettre.".into(), regular(14.0), ua::SOFT, well.width() - 40.0);
            p.galley(pos2(c.x - g.size().x / 2.0, c.y + 16.0), g, ua::SOFT);
            return;
        }
        let n = self.midi_log.len();
        // Des lignes entières : aucun message coupé en bas.
        let mut list = well.shrink2(vec2(6.0, 4.0));
        list.max.y = list.min.y + (list.height() / LOG).floor() * LOG;
        let out = ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("midi_log").auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden).show_rows(ui, LOG, n, |ui, rows| {
                for i in rows {
                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), LOG), Sense::hover());
                    self.midi_log_row(ui, i, rr);
                }
            })
        });
        self.midi_scroll_mark(ui, r, list, &out.inner);
    }

    /// Un message reçu : quoi, quand, et ce qu'il a fait.
    fn midi_log_row(&self, ui: &mut egui::Ui, i: usize, rr: Rect) {
        let p = ui.painter().clone();
        if let Some(l) = self.midi_log.get(i) {
            if i == 0 && l.at.elapsed().as_secs_f32() < 1.5 {
                p.rect_filled(rr, 4.0, Color32::from_rgba_unmultiplied(255, 176, 32, 36));
            } else if i > 0 {
                p.line_segment([rr.left_top(), rr.right_top()], Stroke::new(1.0, ua::RAISED));
            }
            let (x, end) = (rr.left() + 8.0, rr.right() - 8.0);
            let when = p.text(pos2(end, rr.top() + 14.0), Align2::RIGHT_CENTER, ago(l.at), regular(13.0), ua::SOFT);
            let mf = FontId::new(14.0, strong());
            p.text(pos2(x, rr.top() + 14.0), Align2::LEFT_CENTER, fit(&p, &l.msg, &mf, when.left() - 8.0 - x), mf, ua::AMBER);
            let rf = regular(13.0);
            // Une commande jouée ressort ; le reste s'efface.
            let ink = if l.result.contains('›') { ua::LCD } else { ua::SOFT };
            p.text(pos2(x, rr.bottom() - 13.0), Align2::LEFT_CENTER, fit(&p, &l.result, &rf, end - x), rf, ink);
            let _ = ui.interact(rr, egui::Id::unique(("midi_log", i)), Sense::hover()).hint(format!("Venu de : {}", self.dev_name(l.dev)));
        }
    }

    /// Fenêtre de création ou de modification d'une assignation.
    fn assign_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.midi_draft.clone() else { return };
        let cadre = Frame::NONE.fill(ua::TILE).stroke(Stroke::new(1.0, ua::EDGE)).corner_radius(8).inner_margin(Margin::same(22));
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
            // Listes de choix à la hauteur des boutons.
            ui.spacing_mut().interact_size.y = 34.0;
            ui.label(RichText::new(if d.orig.is_some() { "Modifier l'assignation" } else { "Nouvelle assignation" }).font(FontId::new(20.0, strong())).color(ua::INK_D));
            ui.add_space(4.0);
            ui.label(RichText::new("DÉCLENCHEUR").font(caps(13.0)).color(ua::SOFT));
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
                    (false, None) => ("Aucun : clique LEARN".to_string(), ua::SEC_FADE),
                };
                let f = FontId::new(14.0, strong());
                let tw = if !waiting && !dev_text.is_empty() { wr.width() * 0.6 } else { wr.width() - 24.0 };
                p.text(pos2(wr.left() + 12.0, wr.center().y), Align2::LEFT_CENTER, fit(p, &t, &f, tw), f, c);
                if !waiting && !dev_text.is_empty() {
                    let sf = regular(13.0);
                    p.text(pos2(wr.right() - 10.0, wr.center().y), Align2::RIGHT_CENTER, fit(p, &dev_text, &sf, wr.width() * 0.35), sf, SEC_INK);
                }
                let (br, _) = ui.allocate_exact_size(vec2(120.0, 40.0), Sense::hover());
                let label = if waiting { "ARRÊTER" } else { "LEARN" };
                if ua::button(ui, br, egui::Id::unique("assign_learn"), Label::Text(label), waiting.then_some(ua::AMBER), ua::AMBER_INK, true, 13.0).clicked() {
                    toggle_wait = true;
                }
            });
            if let Some(other) = &trig_clash {
                ui.label(RichText::new(format!("Ce déclencheur pilote déjà « {other} » : il sera remplacé.")).font(regular(13.0)).color(ua::AMBER));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("ACTION").font(caps(13.0)).color(ua::SOFT));
            for pair in KINDS.chunks(2) {
                ui.horizontal(|ui| {
                    for (k, label) in pair {
                        let (kr, _) = ui.allocate_exact_size(vec2(256.0, 34.0), Sense::hover());
                        if ua::button(ui, kr, egui::Id::unique(("assign_kind", *label)), Label::Text(label), (d.kind == *k).then_some(LIT), LIT_INK, true, 13.0).clicked() {
                            d.kind = *k;
                        }
                    }
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new("CIBLE").font(caps(13.0)).color(ua::SOFT));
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
                let (sr, _) = ui.allocate_exact_size(vec2(150.0, 38.0), Sense::hover());
                let resp = ua::button(ui, sr, egui::Id::unique("assign_save"), Label::Text("ENREGISTRER"), ok.then_some(LIT), LIT_INK, true, 14.0);
                if !ok {
                    ua::dim(ui, sr, &resp, "ENREGISTRER");
                    let t = if d.trigger.is_none() { "Touche d'abord ta pédale" } else { "Choisis ce qu'elle pilote" };
                    ui.label(RichText::new(t).font(regular(14.0)).color(ua::AMBER));
                }
                if ok && resp.clicked() {
                    save = true;
                }
                let (cr, _) = ui.allocate_exact_size(vec2(130.0, 38.0), Sense::hover());
                if dark_button(ui, cr, egui::Id::unique("assign_cancel"), "ANNULER", true, 14.0).clicked() {
                    close = true;
                }
                if d.orig.is_some() {
                    ui.add_space((ui.available_width() - 130.0).max(0.0));
                    let (xr, _) = ui.allocate_exact_size(vec2(130.0, 38.0), Sense::hover());
                    if ua::button_ink(ui, xr, egui::Id::unique("assign_delete"), "RETIRER", REMOVE_INK, 14.0).hint("Retirer cette assignation").clicked() {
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
                let mut all = self.rack.session.midi_bindings.clone();
                all.retain(|b| Some(*b) != d.orig);
                control::learn(&mut all, d.dev, trig, t);
                self.rack.set_bindings(&format!("Assignation de « {} »", self.target_label(t)), all);
                self.rack.info(format!("MIDI : {} › {}", trig.tag(), self.target_label(t)));
            }
            close = true;
        }
        if delete {
            if let Some(o) = d.orig {
                self.drop_binding(o);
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
    use super::{bind_cols, kind_of, list_of, plural, Kind, Panels, CARD, KINDS, LINE_GAP, LOG, ROW};
    use eframe::egui::{pos2, Rect};
    use crate::control::Target;

    #[test]
    fn the_log_reads_like_the_mockup() {
        assert_eq!(msg_text(&[0xB0, 21, 127]).as_deref(), Some("CC 21 = 127 · CH 1"));
        assert_eq!(msg_text(&[0x99, 36, 100]).as_deref(), Some("NOTE 36 · CH 10"));
        assert_eq!(msg_text(&[0x99, 36, 0]), None, "note relâchée : pas dans le journal");
        assert_eq!(msg_text(&[0x89, 36, 64]), None);
        assert_eq!(msg_text(&[0xC0, 3, 0]).as_deref(), Some("PC 3 · CH 1"));
        assert_eq!(plural(1, "assignation"), "1 assignation");
        assert_eq!(plural(12, "assignation"), "12 assignations");
    }

    /// Aux trois tailles, avec et sans bandeau de panne : les cinq panneaux tiennent, sans se
    /// chevaucher, et montrent assez de lignes.
    #[test]
    fn the_five_panels_fit() {
        let fits = |h: f32, line: f32| ((h + LINE_GAP) / (line + LINE_GAP)).floor() as usize;
        for (w, h) in [(1920.0, 1080.0), (1600.0, 1000.0), (1280.0, 720.0), (1200.0, 640.0)] {
            for banner in [0.0, 60.0] {
                let rest = Rect::from_min_max(pos2(118.0, 40.0 + banner), pos2(w, h - 30.0));
                let z = Panels::of(rest);
                let all = [z.devices, z.settings, z.learn, z.binds, z.log];
                for (i, a) in all.iter().enumerate() {
                    assert!(rest.contains_rect(*a), "{w}x{h} panneau {i} : {a:?}");
                    for b in &all[i + 1..] {
                        assert!(!a.intersects(*b), "{w}x{h} : {a:?} et {b:?}");
                    }
                }
                assert!(fits(list_of(z.devices).height(), CARD) >= 4, "{w}x{h} appareils : {z:?}");
                assert!(fits(list_of(z.binds).height(), ROW) >= 5, "{w}x{h} assignations : {z:?}");
                assert!((list_of(z.log).height() - 10.0) / LOG >= 8.0, "{w}x{h} reçus : {z:?}");
                assert!(list_of(z.binds).width() >= 480.0, "{w}x{h} assignations trop étroites : {z:?}");
                assert!(z.settings.height() >= 120.0 && z.devices.width() >= 250.0 && z.log.width() >= 240.0, "{w}x{h} : {z:?}");
            }
        }
    }

    /// Écran de 1024 de large : la liste garde la place de dire ce qui est piloté, même avec le
    /// bouton ALLUMER en plus.
    #[test]
    fn a_narrow_screen_still_names_what_is_driven() {
        for w in [1024.0, 1093.0, 1200.0] {
            let z = Panels::of(Rect::from_min_max(pos2(118.0, 40.0), pos2(w, 660.0)));
            assert!(z.devices.width() >= 240.0 && z.log.width() >= 200.0, "{w} : {z:?}");
            let line = list_of(z.binds).width();
            let (trigger, gap, del) = bind_cols(line);
            let room = line - 8.0 - trigger - gap - 10.0 - 8.0 - del;
            assert!(trigger >= 116.0 && del >= 70.0, "{w}");
            assert!(room - 90.0 >= 94.0, "{w} : {} pour le nom à côté d'ALLUMER", room - 90.0);
        }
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
