//! Page Console façon Universal Audio (revue le 28/12) : une tranche en argent par rack (entrée,
//! chaîne, départs, sortie, fader), une tranche anthracite par sortie utilisée avec son grand
//! vumètre, le maître en noir avec la scène en cours et GO. En haut, au choix dans Réglages : le
//! conducteur des scènes (A), la bande d'état (C, par défaut) ou rien (B). En bas : la carte son et
//! l'aide de l'élément survolé. Quand la fenêtre est basse, des parties se replient (`fold`) :
//! le nom, le fader, S, M, l'entrée et la marche restent toujours visibles.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Painter, Rect, RichText, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::ua::{self, caps, hex, Label, METER_BIG, METER_MASTER, METER_STRIP};
use super::{Action, App, View};
use crate::control::Target;
use crate::diag::Problem;
use crate::engine;
use crate::rack::{pair_label, AudioOff};
use crate::session::{toggle_out, ConsoleTop, OutPair};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{Hint, MeterState};

pub(super) const NAV_W: f32 = 118.0;
/// Une tranche de rack : jamais plus étroite, jamais plus large.
const STRIP_MIN: f32 = 134.0;
const STRIP_MAX: f32 = 160.0;
const ADD_W: f32 = 44.0;
const OUT_W: f32 = 100.0;
const MASTER_W: f32 = 288.0;
const TITLE_H: f32 = 40.0;
const FAULT_H: f32 = 60.0;
const BAND_H: f32 = 66.0;
pub(super) const INFO_H: f32 = 30.0;
const COLOR_H: f32 = 5.0;
/// Bandeaux « CHAÎNE », « DÉPARTS », « SORTIE », « MAÎTRE ».
const SECT_H: f32 = 26.0;
/// Entrée et sortie d'un rack ; rangée du trim ; un départ ; écart entre deux lignes de la chaîne.
const SEL_H: f32 = 26.0;
const TRIM_H: f32 = 58.0;
const SEND_H: f32 = 38.0;
const SLOT_GAP: f32 = 4.0;
/// Afficheur du volume, sous les faders.
const VOL_H: f32 = 24.0;
/// Marge des tranches.
const PAD: f32 = 6.0;
/// En dessous, on replie plutôt que de réduire encore le fader ; plancher des fenêtres très basses.
const GOOD_FADER: f32 = 150.0;
const MIN_FADER: f32 = 130.0;
/// Hauteur de la ligne de défilement des racks, sous les tranches.
const SB_H: f32 = 20.0;
/// Racks par banque (menu de gauche de la Console).
const BANK: usize = 8;
/// Éclairage neutre (page affichée).
pub(super) const LIT: Color32 = hex(0xF4F5F6);
pub(super) const LIT_INK: Color32 = ua::INK;
/// Fond derrière les tranches.
const FLOOR: Color32 = hex(0x141517);

/// Texte courant à 13 px, sans graisse : les libellés à côté d'une valeur en gras.
fn plain(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Proportional)
}

pub(super) fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

pub(super) fn ms_text(samples: u32, rate: u32) -> String {
    if samples == 0 {
        "0 ms".into()
    } else {
        format!("+{:.1} ms", samples as f32 * 1000.0 / rate.max(1) as f32).replace('.', ",")
    }
}

/// Parties des tranches, dans l'ordre du menu « Afficher » (et de `Session::console_show`).
const TRIM: usize = 0;
const CHAIN: usize = 1;
const SENDS: usize = 2;
const FADER: usize = 3;

/// Hauteurs des parties des tranches, communes à toutes pour que les faders s'alignent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    trim: bool,
    /// Lignes de la chaîne ; 0 : repliée (son bandeau reste).
    rows: usize,
    sends: bool,
    fader: bool,
    /// Fenêtre basse : écarts resserrés.
    compact: bool,
    /// Départs du rack qui en a le plus.
    most: usize,
    /// Hauteur du fader.
    fh: f32,
}

impl Layout {
    fn gap(&self) -> f32 {
        if self.compact { 7.0 } else { 8.0 }
    }
    fn slot_h(&self) -> f32 {
        if self.compact { 25.0 } else { 26.0 }
    }
    /// Solo et Muet.
    fn sm_h(&self) -> f32 {
        if self.compact { 28.0 } else { 30.0 }
    }
    fn label_h(&self) -> f32 {
        if self.compact { 34.0 } else { 36.0 }
    }
    fn chain_pad(&self) -> (f32, f32) {
        if self.compact { (5.0, 4.0) } else { (8.0, 10.0) }
    }
    fn entry_h(&self) -> f32 {
        if self.compact { 40.0 } else { 43.0 }
    }
    fn chain_h(&self) -> f32 {
        let (a, b) = self.chain_pad();
        SECT_H + if self.rows == 0 { 0.0 } else { a + b + self.rows as f32 * self.slot_h() + (self.rows - 1) as f32 * SLOT_GAP }
    }
    fn sends_h(&self) -> f32 {
        SECT_H + if self.sends { 20.0 + self.most as f32 * SEND_H + (self.most.max(1) - 1) as f32 * 8.0 } else { 0.0 }
    }
    /// Du bas du fader au bas de la tranche : l'afficheur, puis le nom.
    fn below_fader(&self) -> f32 {
        self.gap() + VOL_H + self.gap() + 1.0 + self.label_h()
    }
    /// Du haut de « Sortie » au haut du fader.
    fn above_fader(&self) -> f32 {
        self.gap() + SEL_H + self.gap() + self.sm_h() + self.gap()
    }
    /// Tout, sauf le fader.
    fn fixed(&self) -> f32 {
        let foot = if self.fader { self.above_fader() + self.below_fader() } else { self.above_fader() + 1.0 + self.label_h() };
        COLOR_H + self.entry_h() + if self.trim { TRIM_H } else { 0.0 } + self.chain_h() + self.sends_h() + foot
    }
    fn shown(&self) -> [bool; 4] {
        [self.trim, self.rows > 0, self.sends, self.fader]
    }
}

/// Ce qui tient dans `h` pixels. `show` : ce que l'utilisateur veut voir ; `first` : la dernière
/// partie qu'il a ouverte, sacrifiée en dernier. D'habitude les départs se replient d'abord, puis
/// des lignes de la chaîne, puis le trim.
fn fold(h: f32, show: [bool; 4], first: Option<usize>, most: usize) -> Layout {
    // (trim, lignes, départs, resserré), du plus complet au plus court.
    const USUAL: &[(bool, usize, bool, bool)] = &[
        (true, 6, true, false),
        (true, 5, true, false),
        (true, 6, false, false),
        (true, 5, false, false),
        (true, 4, false, false),
        (false, 4, false, false),
        (false, 3, false, false),
        (false, 3, false, true),
        (false, 0, false, true),
    ];
    const SENDS_FIRST: &[(bool, usize, bool, bool)] = &[
        (true, 6, true, false),
        (true, 5, true, false),
        (true, 4, true, false),
        (false, 4, true, false),
        (false, 3, true, false),
        (true, 0, true, false),
        (false, 0, true, false),
        (false, 0, true, true),
        (false, 3, false, true),
        (false, 0, false, true),
    ];
    const TRIM_FIRST: &[(bool, usize, bool, bool)] = &[
        (true, 6, true, false),
        (true, 5, true, false),
        (true, 6, false, false),
        (true, 5, false, false),
        (true, 4, false, false),
        (true, 3, false, false),
        (true, 0, false, false),
        (true, 0, false, true),
        (false, 3, false, true),
        (false, 0, false, true),
    ];
    let list = match first {
        Some(SENDS) => SENDS_FIRST,
        Some(TRIM) => TRIM_FIRST,
        _ => USUAL,
    };
    let make = |&(trim, rows, sends, compact): &(bool, usize, bool, bool)| Layout {
        trim: trim && show[TRIM],
        rows: if show[CHAIN] { rows } else { 0 },
        sends: sends && show[SENDS],
        fader: show[FADER],
        compact,
        most: most.max(1),
        fh: 0.0,
    };
    let fits = |l: &Layout| h - l.fixed() >= if !l.fader { 0.0 } else if l.compact { MIN_FADER } else { GOOD_FADER };
    let mut l = list.iter().map(make).find(fits).unwrap_or_else(|| make(&USUAL[USUAL.len() - 1]));
    if l.fader {
        l.fh = (h - l.fixed()).max(MIN_FADER).floor();
    } else if l.rows > 0 {
        // Sans fader, la chaîne prend la place.
        l.rows += ((h - l.fixed()).max(0.0) / (l.slot_h() + SLOT_GAP)) as usize;
    }
    l
}

/// Largeur des tranches : des racks entiers seulement, le reste va au maître.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    w: f32,
    /// Racks visibles à la fois.
    seen: usize,
    /// Tous les racks tiennent, avec la colonne « + RACK ».
    all: bool,
}

fn fit_strips(av: f32, count: usize) -> Fit {
    let n = count.max(1) as f32;
    if n * STRIP_MIN + ADD_W <= av {
        return Fit { w: ((av - ADD_W) / n).min(STRIP_MAX).floor(), seen: count.max(1), all: true };
    }
    let seen = ((av / STRIP_MIN).floor() as usize).max(1);
    Fit { w: (av / seen as f32).min(STRIP_MAX).floor().max(STRIP_MIN.min(av)), seen, all: false }
}

/// Partage du maître : la scène, GO, et le fader au pied.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MasterFit {
    compact: bool,
    scene_h: f32,
    go_h: f32,
    fh: f32,
}

impl MasterFit {
    fn head(&self) -> f32 {
        COLOR_H + if self.compact { 0.0 } else { SECT_H }
    }
    fn gap(&self) -> f32 {
        if self.compact { 7.0 } else { 12.0 }
    }
    fn row_h(&self) -> f32 {
        if self.compact { 28.0 } else { 32.0 }
    }
    fn cut_h(&self) -> f32 {
        if self.compact { 38.0 } else { 52.0 }
    }
}

fn fit_master(h: f32, l: &Layout, with_scene: bool) -> MasterFit {
    const SCENE: f32 = 60.0;
    const GO: f32 = 82.0;
    let make = |compact: bool| MasterFit { compact, scene_h: 0.0, go_h: 0.0, fh: 0.0 };
    // Place entre le haut du maître et son fader, tout compris.
    let rest = |m: &MasterFit| h - m.head() - (3.0 * m.gap() + m.row_h() + m.cut_h()) - m.gap() - l.below_fader();
    let scene = |m: &MasterFit| if with_scene { SCENE + GO + 2.0 * m.gap() } else { 0.0 };
    let want = if l.fader { l.fh } else { GOOD_FADER };
    let mut m = make(l.compact);
    if !m.compact && rest(&m) - want < scene(&m) {
        m = make(true);
    }
    m.fh = want.min(rest(&m) - scene(&m)).max(80.0).floor();
    if with_scene {
        let room = (rest(&m) - m.fh - 2.0 * m.gap()).max(SCENE + 56.0);
        m.scene_h = if !m.compact && room >= 224.0 { 124.0 } else { (room * 0.4).clamp(SCENE, 92.0).floor() };
        m.go_h = (room - m.scene_h).min(172.0).floor();
    }
    m
}

/// Ce qu'il faut savoir d'un rack, au-dessus de sa tranche. Rien : il joue normalement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tag {
    Clip,
    Muted,
    /// Un autre rack est en solo.
    BySolo,
    /// Rack éteint : le son passe, sans les plugins.
    Bypass,
    Solo,
}

pub(super) fn rack_tag(on: bool, mute: bool, solo: bool, any_solo: bool, clip: bool) -> Option<Tag> {
    if clip {
        Some(Tag::Clip)
    } else if mute {
        Some(Tag::Muted)
    } else if any_solo && !solo {
        Some(Tag::BySolo)
    } else if !on {
        Some(Tag::Bypass)
    } else if solo {
        Some(Tag::Solo)
    } else {
        None
    }
}

impl Tag {
    /// Texte, fond, contour, encre. Aplat : fait par ce rack. Cerclé : la conséquence d'autre chose,
    /// ou un simple rappel.
    pub(super) fn look(self) -> (&'static str, Color32, Option<Color32>, Color32) {
        match self {
            Tag::Clip => ("SATURE", ua::RED, None, ua::INK),
            Tag::Muted => ("MUET", ua::RED, None, ua::INK),
            Tag::BySolo => ("MUET PAR SOLO", hex(0x2A1413), Some(ua::RED), hex(0xFF9A93)),
            Tag::Bypass => ("BYPASS", hex(0x26282B), Some(ua::SCALE_INK), hex(0xF1F2F3)),
            Tag::Solo => ("SOLO", ua::YELLOW, None, ua::INK),
        }
    }
    pub(super) fn hint(self) -> &'static str {
        match self {
            Tag::Clip => "Saturation détectée à la sortie de ce rack · clic : effacer",
            Tag::Muted => "Ce rack est coupé par son bouton M",
            Tag::BySolo => "Un autre rack est en solo : celui-ci ne s'entend pas",
            Tag::Bypass => "Rack éteint : le son passe, sans les plugins",
            Tag::Solo => "En solo : seuls les racks en solo s'entendent",
        }
    }
}

/// Ce que montre le menu de gauche au-dessus des pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Menu {
    /// Les pages seulement.
    Pages,
    /// Parties des tranches à afficher, boutons du rack choisi, banques.
    Console,
    /// Colonnes à afficher, boutons du rack choisi.
    Rack,
    /// « Au GO, ça change » et les racks à afficher.
    Scenes,
    /// Grille ou câbles, et tous les canaux de la carte.
    Routing,
    /// Carte son, affichage, plugins, diagnostic.
    Settings,
}

impl Menu {
    /// Vues d'une page, une à la fois : le titre, puis chaque nom et son aide.
    fn views(self) -> (&'static str, &'static [(&'static str, &'static str)]) {
        match self {
            Menu::Routing => (
                "Vue",
                &[
                    ("GRILLE", "Routing en grille : une ligne par rack, une case par entrée et par sortie"),
                    ("CÂBLES", "Routing en câbles : les mêmes branchements, à tirer d'un point à un autre"),
                ],
            ),
            Menu::Settings => (
                "Régler",
                &[
                    ("CARTE SON", "Pilote, entrée, sortie, tampon, et le signal de chaque canal"),
                    ("AFFICHAGE", "Le haut de la Console et le nombre de racks"),
                    ("PLUGINS", "Les dossiers où Rack Live cherche les plugins VST3"),
                    ("DIAGNOSTIC", "Le texte à envoyer en cas de souci, et le journal"),
                ],
            ),
            _ => ("", &[]),
        }
    }

    /// Interrupteurs « Afficher » : nom, et ce qu'ils montrent.
    fn parts(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Menu::Pages | Menu::Settings => &[],
            Menu::Console => &[
                ("ENTRÉE", "le trim et la phase dans toutes les tranches"),
                ("CHAÎNE", "la chaîne de plugins dans toutes les tranches"),
                ("DÉPARTS", "les départs vers les sorties dans toutes les tranches"),
                ("FADER", "le fader et le vumètre dans toutes les tranches"),
            ],
            Menu::Rack => &[("RACKS", "la liste des racks"), ("BIBLIO", "la bibliothèque de plugins"), ("UNITÉ", "les réglages du plugin choisi")],
            Menu::Scenes => &[("AU GO", "ce que GO va changer"), ("RACKS", "les racks en accès direct")],
            Menu::Routing => &[("TOUT", "toutes les entrées et sorties de la carte, même celles qui ne servent pas")],
        }
    }
}

/// Mesures du menu de gauche, de la plus aérée à la plus serrée.
#[derive(Clone, Copy)]
struct NavFit {
    tog: f32,
    gap: f32,
    page: f32,
    head: f32,
    pad: f32,
    grp: f32,
    name: f32,
}
const NAV_FITS: [NavFit; 4] = [
    NavFit { tog: 32.0, gap: 6.0, page: 34.0, head: 24.0, pad: 10.0, grp: 12.0, name: 34.0 },
    NavFit { tog: 26.0, gap: 3.0, page: 28.0, head: 20.0, pad: 6.0, grp: 6.0, name: 24.0 },
    NavFit { tog: 24.0, gap: 2.0, page: 26.0, head: 18.0, pad: 4.0, grp: 4.0, name: 20.0 },
    NavFit { tog: 24.0, gap: 2.0, page: 26.0, head: 0.0, pad: 4.0, grp: 4.0, name: 20.0 },
];
/// Pages du menu, sans JOUER.
const PAGES: usize = 7;

impl NavFit {
    /// Rangées de deux banques.
    fn bank_rows(racks: usize) -> usize {
        if racks > BANK { racks.div_ceil(BANK).div_ceil(2) } else { 0 }
    }
    fn column(n: usize, h: f32, gap: f32) -> f32 {
        n as f32 * h + n.saturating_sub(1) as f32 * gap
    }
    fn need(&self, menu: Menu, racks: usize) -> f32 {
        let rows = if menu == Menu::Console { Self::bank_rows(racks) } else { 0 };
        let list = |n: usize| if n == 0 { 0.0 } else { self.head + Self::column(n, self.tog, self.gap) + self.grp };
        let shown = list(menu.parts().len());
        let top = if !matches!(menu, Menu::Console | Menu::Rack) {
            list(menu.views().1.len()) + shown
        } else {
            let banks = if rows > 0 { self.grp + self.head + Self::column(rows, self.tog, self.gap) } else { 0.0 };
            shown + 3.0 * (self.tog + self.gap) + self.name + banks + self.grp
        };
        self.pad + top + self.head + Self::column(PAGES, self.page, self.gap) + self.grp + 1.0 + self.grp + self.page + self.pad
    }
}

/// Bandeau rouge, sous la barre de titre de toutes les pages.
pub(super) struct Fault {
    pub(super) title: &'static str,
    pub(super) text: &'static str,
    /// L'explication longue, derrière « Pourquoi ? » ; sinon le bouton démarre l'audio.
    pub(super) why: Option<String>,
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
        let most = self.rack.session.racks.iter().map(|r| r.outs.len()).max().unwrap_or(0).max(2);
        fold(h, self.rack.session.console_show, self.ua_open, most)
    }

    /// Ouvre ou replie une partie sur toutes les tranches (menu « Afficher », bandeaux des sections).
    /// Quand la place manque, ouvrir l'une replie l'autre.
    fn toggle_part(&mut self, i: usize) {
        let h = self.ua_strips_h;
        if self.layout(h).shown()[i] {
            let forced = self.ua_open == Some(i);
            if forced {
                self.ua_open = None;
            }
            // Déjà repliée d'elle-même : elle reviendra dès que la fenêtre le permet.
            if !forced || self.layout(h).shown()[i] {
                self.rack.session.console_show[i] = false;
            }
        } else {
            self.rack.session.console_show[i] = true;
            if i != FADER {
                self.ua_open = Some(i);
            }
            if !self.layout(h).shown()[i] {
                self.rack.status("Pas la place dans cette fenêtre : agrandis-la, ou replie une autre partie");
            }
        }
        self.rack.mark_dirty();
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

    pub(super) fn card_rate(&self) -> u32 {
        self.rack.engine.running.as_ref().map(|n| n.sample_rate).unwrap_or(self.rack.session.audio.sample_rate).max(1)
    }

    /// Scène suivie à chaque image : la durée du concert part du premier rappel de scène.
    pub(super) fn track_show(&mut self) {
        let active = self.rack.current_scene();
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
    /// Pages au style UA (Console, Rack, Scènes, Routing, MIDI) : barre de titre, bandeau de panne,
    /// barre d'infos, puis la page.
    pub(super) fn ua_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::top("ua_title")
            .exact_size(TITLE_H)
            .frame(Frame::NONE.fill(ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| if self.learn_all { self.learn_band(ui) } else { self.ua_title(ui, actions) });
        if let Some(f) = self.fault() {
            // « Pourquoi ? » : l'explication s'ajoute sous le bandeau.
            let long = f.why.as_ref().filter(|_| self.banner_details).map(|t| {
                let w = ui.max_rect().width() - 36.0;
                ui.painter().layout(t.clone(), FontId::new(15.0, strong()), ua::INK, w)
            });
            let h = FAULT_H + long.as_ref().map_or(0.0, |g| g.size().y + 14.0);
            egui::Panel::top("ua_fault")
                .exact_size(h)
                .frame(Frame::NONE.fill(ua::RED))
                .show_separator_line(false)
                .show(ui, |ui| {
                    if let Some(g) = long {
                        ui.painter().galley(pos2(ui.max_rect().left() + 18.0, ui.max_rect().top() + FAULT_H), g, ua::INK);
                    }
                    self.ua_fault(ui, &f, actions);
                });
        }
        egui::Panel::bottom("ua_info")
            .exact_size(INFO_H)
            .frame(Frame::NONE.fill(ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| self.ua_info(ui));
        egui::CentralPanel::default().frame(Frame::NONE.fill(FLOOR)).show(ui, |ui| match self.view {
            View::Rack => self.baie_body(ui, actions),
            View::Show => self.scenes_body(ui, actions),
            View::Routing => self.routing(ui, actions),
            View::Midi => self.midi_page(ui, actions),
            View::Projects => self.projets_page(ui, actions),
            View::Settings => self.settings_page(ui, actions),
            _ => self.ua_body(ui, actions),
        });
    }

    /// Panne à montrer sur toutes les pages, Jouer compris : rien ne sort, ou rien n'entre.
    pub(super) fn fault(&self) -> Option<Fault> {
        if let Some(why) = self.rack.audio_off() {
            let text = match why {
                AudioOff::Retrying => "La carte son ne répond plus. Rack Live réessaie tout seul.",
                AudioOff::ByUser => "Tu l'as arrêté. Rien ne sort.",
                AudioOff::NotStarted => "Il n'est pas démarré. Rien ne sort.",
            };
            return Some(Fault { title: "AUDIO ARRÊTÉ", text, why: None });
        }
        match self.diag.problem(&self.rack) {
            Some(p @ Problem::NoInputData) => {
                Some(Fault { title: "AUCUN SON D'ENTRÉE", text: "Le pilote n'envoie aucun son d'entrée.", why: Some(p.message(&self.rack)) })
            }
            _ => None,
        }
    }

    fn ua_fault(&mut self, ui: &mut egui::Ui, f: &Fault, actions: &mut Vec<Action>) {
        let r = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), FAULT_H));
        let p = ui.painter().clone();
        let bf = caps(16.0);
        let button = |ui: &mut egui::Ui, right: f32, id: &str, t: &str, main: bool| {
            let w = p.layout_no_wrap(t.to_string(), bf.clone(), ua::INK).size().x + if main { 36.0 } else { 32.0 };
            let br = Rect::from_min_size(pos2(right - w, r.center().y - 20.0), vec2(w, 40.0));
            let resp = ui.interact(br, egui::Id::unique(("ua_fault", id)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), t));
            let (hot, down) = (resp.hovered(), resp.is_pointer_button_down_on());
            if main {
                p.rect_filled(br, 5.0, if down { Color32::BLACK } else if hot { hex(0x2B2D31) } else { ua::INK });
            } else {
                p.rect_filled(br, 5.0, Color32::from_black_alpha(if down { 70 } else if hot { 34 } else { 0 }));
                p.rect_stroke(br, 5.0, Stroke::new(2.0, ua::INK), egui::StrokeKind::Inside);
            }
            p.text(br.center(), Align2::CENTER_CENTER, t, bf.clone(), if main { Color32::WHITE } else { ua::INK });
            (resp, br.left())
        };
        let (resp, left) = button(ui, r.right() - 14.0, "settings", "Réglages audio", false);
        if resp.hint("Ouvrir les réglages de la carte son").clicked() {
            self.open_audio_settings();
        }
        let main = match (&f.why, self.banner_details) {
            (None, _) => "Démarrer l'audio",
            (Some(_), false) => "Pourquoi ?",
            (Some(_), true) => "Masquer",
        };
        let (resp, left) = button(ui, left - 10.0, "main", main, true);
        if resp.hint(if f.why.is_none() { "Rouvrir la carte son maintenant" } else { "Ce qui peut bloquer l'entrée, et quoi faire" }).clicked() {
            if f.why.is_none() {
                self.rack.session.audio.autostart = true;
                actions.push(Action::StartAudio);
            } else {
                self.banner_details = !self.banner_details;
            }
        }
        let t = p.text(pos2(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, f.title, caps(24.0), ua::INK);
        let tf = FontId::new(17.0, strong());
        let x = t.right() + 24.0;
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, fit(&p, f.text, &tf, left - 14.0 - x), tf, ua::INK);
    }

    /// Barre de titre : la marque, puis l'état de l'audio (menu : réglages, diagnostic, marche).
    fn ua_title(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        ua::logo(&p, pos2(r.left() + 26.0, r.center().y), 1.0);
        let marque = p.text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, "Rack Live", FontId::new(15.0, strong()), ua::LCD);
        self.projet_barre(ui, (marque.right() + 14.0).max(r.left() + 114.0), actions);

        let running = self.rack.engine.running.is_some();
        let txt = if running { "AUDIO EN MARCHE" } else { "AUDIO ARRÊTÉ" };
        let f = caps(13.0);
        let tw = p.layout_no_wrap(txt.to_string(), f.clone(), ua::INK_D).size().x;
        let lead = if running { 26.0 } else { 11.0 };
        let ar = Rect::from_min_size(pos2(r.right() - 12.0 - lead - tw - 28.0, r.center().y - 14.0), vec2(lead + tw + 28.0, 28.0));
        let resp = ui.interact(ar, egui::Id::unique("ua_audio"), Sense::click());
        let hot = resp.hovered();
        let ink = if running {
            p.rect_filled(ar, 4.0, if hot { hex(0x2B2D31) } else { hex(0x1B1D1F) });
            p.rect_stroke(ar, 4.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
            ua::led(&p, pos2(ar.left() + 14.0, ar.center().y), 4.0, ua::GREEN, true);
            ua::INK_D
        } else {
            p.rect_filled(ar, 4.0, if hot { hex(0xFF5A50) } else { ua::RED });
            ua::INK
        };
        p.text(pos2(ar.left() + lead, ar.center().y), Align2::LEFT_CENTER, txt, f, ink);
        ua::caret(&p, pos2(ar.right() - 14.0, ar.center().y), if running { ua::SCALE_INK } else { ua::INK });
        let resp = resp.hint("Réglages et diagnostic, démarrer ou arrêter l'audio");
        egui::Popup::menu(&resp).show(|ui| {
            if ui.button("Réglages et diagnostic…").clicked() {
                self.open_settings();
            }
            ui.separator();
            // Pendant les essais automatiques aussi : « Arrêter » y met fin.
            let retrying = self.rack.audio_off() == Some(crate::rack::AudioOff::Retrying);
            if (running || retrying) && ui.button("Arrêter l'audio").clicked() {
                actions.push(Action::StopAudio);
            }
            if !running && ui.button("Démarrer l'audio").clicked() {
                self.rack.session.audio.autostart = true;
                actions.push(Action::StartAudio);
            }
        });
    }

    /// Coupures du son depuis le démarrage de l'audio.
    fn drops(&self) -> u64 {
        let m = &self.rack.engine.meters;
        m.underruns.load(Ordering::Relaxed) as u64 + m.xruns.load(Ordering::Relaxed) as u64
    }

    /// Barre du bas : carte, fréquence, tampon, latence, CPU, coupures ; à droite l'aide ou le dernier message.
    pub(super) fn ua_info(&mut self, ui: &mut egui::Ui) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, Color32::BLACK));
        const CPU_HINT: &str = "Charge du traitement : part du temps disponible à chaque tampon";
        let bold = hex(0xF1F2F3);
        let vf = FontId::new(13.0, strong());
        let drops = self.drops();
        let cuts = (
            "Coupures",
            drops.to_string(),
            if drops > 0 { ua::RED_SOFT } else { bold },
            if drops > 0 { "Coupures du son depuis le démarrage : monte la taille du tampon si elles augmentent" } else { "Aucune coupure du son depuis le démarrage" },
        );
        let items: Vec<(&str, String, Color32, &str)> = match &self.rack.engine.running {
            Some(n) => {
                let buf = match n.buffer {
                    cpal::BufferSize::Fixed(b) => Some(b),
                    cpal::BufferSize::Default => None,
                };
                let cpu = engine::cpu_load(&self.rack.engine.meters).clamp(0.0, 1.0);
                vec![
                    ("Carte", fit(&p, &format!("{} · {}", n.out_device, self.rack.session.audio.host), &vf, 280.0), bold, ""),
                    ("Fréquence", format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ","), bold, ""),
                    ("Tampon", buf.map(|b| b.to_string()).unwrap_or_else(|| "auto".into()), bold, ""),
                    ("Latence", buf.map(|b| format!("{:.1} ms", b as f32 * 1000.0 / n.sample_rate as f32).replace('.', ",")).unwrap_or_else(|| "—".into()), bold, ""),
                    ("CPU", format!("{} %", (cpu * 100.0).round() as i32), if cpu > 0.8 { ua::RED_SOFT } else { bold }, CPU_HINT),
                    cuts,
                ]
            }
            None => {
                let card = match self.rack.audio_off() {
                    Some(AudioOff::Retrying) => "ne répond plus",
                    _ => "audio arrêté",
                };
                vec![("Carte", card.into(), bold, ""), ("CPU", "—".into(), bold, CPU_HINT), cuts]
            }
        };
        let mut x = r.left() + 14.0;
        for (k, v, c, hint) in items {
            let kr = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, k, plain(13.0), ua::SOFT);
            let vr = p.text(pos2(kr.right() + 5.0, r.center().y), Align2::LEFT_CENTER, v, vf.clone(), c);
            if !hint.is_empty() {
                ui.interact(Rect::from_min_max(pos2(kr.left() - 4.0, r.top()), pos2(vr.right() + 4.0, r.bottom())), egui::Id::unique(("ua_info", k)), Sense::hover()).hint(hint);
            }
            x = vr.right() + 18.0;
        }
        let (txt, col) = match &self.hint {
            Some(h) => (h.clone(), ua::INK_D),
            None => match self.rack.log.last() {
                Some((t, m)) if t.elapsed() < Duration::from_secs(8) => (m.clone(), ua::INK_D),
                _ => ("Survole un réglage pour voir ce qu'il fait".to_string(), ua::SOFT),
            },
        };
        let avail = r.right() - 14.0 - x;
        if avail > 80.0 {
            let f = plain(13.0);
            p.text(pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, fit(&p, &txt, &f, avail), f, col);
        }
    }

    fn ua_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let full = ui.max_rect();
        // Les racks visibles sont toujours entiers : pas de fondu sur les bords qui défilent.
        ui.spacing_mut().scroll.fade.strength = 0.0;
        // Le menu part sous la barre de titre et descend jusqu'en bas.
        let nav_r = Rect::from_min_size(full.min, vec2(NAV_W, full.height()));
        self.ua_nav(ui, nav_r, actions, Menu::Console);
        let area = Rect::from_min_max(pos2(nav_r.right(), full.top()), full.max);
        let top = self.rack.session.console_top;
        let band_h = if top == ConsoleTop::Rien { 0.0 } else { BAND_H };
        // En A, la scène et GO passent en haut : le maître ne les montre plus.
        let with_scene = top != ConsoleTop::Scenes;
        let band = Rect::from_min_size(area.min, vec2(area.width(), band_h));
        let body = Rect::from_min_max(pos2(area.left(), band.bottom()), area.max);

        // Largeurs : les sorties et le maître restent fixes à droite, comme sur une console ; les
        // racks défilent à gauche, toujours entiers (au moins deux ; au-delà, les sorties défilent).
        let n = self.rack.chains.len();
        let outs = self.used_outputs();
        let mid_w = (body.width() - MASTER_W).max(0.0);
        let outs_all = outs.len() as f32 * OUT_W;
        let outs_w = outs_all.min((mid_w - 2.0 * STRIP_MIN).max(OUT_W).min(mid_w));
        let av = (mid_w - outs_w).max(0.0);
        let fs = fit_strips(av, n);
        let w = fs.w;
        self.ua_strip_w = w;
        self.ua_seen = fs.seen;
        // Les pixels qui ne font pas une tranche de plus vont au maître.
        let view_w = if fs.all { av } else { (w * fs.seen as f32).min(av) };
        let master_w = body.width() - view_w - outs_w;
        let racks_w = n as f32 * w + if fs.all { ADD_W } else { 0.0 };
        let sb = if fs.all { 0.0 } else { SB_H };

        // Hauteur : la page ne défile que si même les tranches repliées ne tiennent pas.
        let room = body.height() - sb;
        let l0 = self.layout(room);
        let m0 = fit_master(room, &l0, with_scene);
        let need_m = m0.head() + 4.0 * m0.gap() + m0.row_h() + m0.cut_h() + if with_scene { m0.scene_h + m0.go_h + 2.0 * m0.gap() } else { 0.0 } + m0.fh + l0.below_fader();
        let h = room.max(l0.fixed() + l0.fh).max(need_m).floor();
        let l = self.layout(h);
        self.ua_strips_h = h;

        let mut cols: Vec<(Col, f32, f32)> = (0..n).map(|k| (Col::Rack(k), k as f32 * w, w)).collect();
        if fs.all {
            cols.push((Col::Add, n as f32 * w, ADD_W));
        }
        let out_cols: Vec<(Col, f32, f32)> = outs.iter().enumerate().map(|(j, o)| (Col::Out(*o), j as f32 * OUT_W, OUT_W)).collect();
        let max_off = (racks_w - view_w).max(0.0);
        let want = self.ua_scroll_to.take().map(|x| x.clamp(0.0, max_off));

        let mut x_off = 0.0;
        let mut o_off = 0.0;
        let strips = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - sb));
        ui.scope_builder(UiBuilder::new().max_rect(strips), |ui| {
            egui::ScrollArea::vertical().id_salt("ua_v").auto_shrink([false, false]).show(ui, |ui| {
                let (full, _) = ui.allocate_exact_size(vec2(body.width(), h), Sense::hover());
                let master_r = Rect::from_min_max(pos2(full.right() - master_w, full.top()), pos2(full.right(), full.top() + h));
                let view = Rect::from_min_size(full.min, vec2(view_w, h));
                let outs_r = Rect::from_min_max(pos2(view.right(), full.top()), pos2(master_r.left(), full.top() + h));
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
                            let (cr, _) = ui.allocate_exact_size(vec2(racks_w.max(view.width()), h), Sense::hover());
                            for (col, x, w) in &cols {
                                let r = Rect::from_min_size(pos2(cr.left() + x, cr.top()), vec2(*w, h));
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
                                    let (cr, _) = ui.allocate_exact_size(vec2(outs_all.max(outs_r.width()), h), Sense::hover());
                                    for (col, x, w) in &out_cols {
                                        if let Col::Out(o) = *col {
                                            self.ua_out_strip(ui, o, Rect::from_min_size(pos2(cr.left() + x, cr.top()), vec2(*w, h)), &l);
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
        // Sous les tranches : la ligne de défilement des racks.
        if sb > 0.0 {
            let row = Rect::from_min_size(pos2(body.left(), strips.bottom()), vec2(view_w, sb));
            if let Some(x) = self.ua_scrollbar(ui, row, x_off, racks_w, view_w) {
                self.ua_scroll_to = Some(x);
            } else if want.is_none() && x_off == self.ua_x_off && !ui.input(|i| i.pointer.any_down()) {
                // Le défilement s'est arrêté au milieu d'un rack : il se cale sur le plus proche.
                let near = ((x_off / w).round() * w).min(max_off);
                if (near - x_off).abs() > 0.5 {
                    self.ua_scroll_to = Some(near);
                }
            }
        }
        self.ua_x_off = x_off;
        if top == ConsoleTop::Scenes {
            self.ua_cues(ui, band, actions);
        } else if band_h > 0.0 {
            self.ua_band(ui, band, x_off, &cols, view_w, o_off, &out_cols, master_w);
        }
    }

    /// Ligne de défilement des racks, sous les tranches : rend le décalage voulu si on la touche.
    fn ua_scrollbar(&mut self, ui: &mut egui::Ui, row: Rect, off: f32, content: f32, view: f32) -> Option<f32> {
        let p = ui.painter().clone();
        let n = self.rack.chains.len();
        let w = self.ua_strip_w;
        let first = ((off / w).round() as usize + 1).min(n.max(1));
        let last = (((off + view) / w).round() as usize).clamp(first, n.max(first));
        let t = p.text(row.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, format!("Racks {first} à {last} sur {n}"), plain(13.0), hex(0xC3C5C9));
        let bar = Rect::from_min_max(row.min, pos2(t.left() - 4.0, row.bottom()));
        let track = Rect::from_min_max(pos2(bar.left() + 8.0, bar.center().y - 4.0), pos2(bar.right() - 8.0, bar.center().y + 4.0));
        p.rect_filled(track, 4.0, hex(0x0A0B0C));
        let max_off = (content - view).max(1.0);
        let hw = (track.width() * view / content).max(48.0).min(track.width());
        let space = (track.width() - hw).max(1.0);
        let hx = track.left() + space * (off / max_off).clamp(0.0, 1.0);
        let handle = Rect::from_min_size(pos2(hx, track.top()), vec2(hw, track.height()));
        let resp = ui.interact(bar, egui::Id::unique("ua_hbar"), Sense::click_and_drag());
        let on_handle = resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|q| handle.expand2(vec2(0.0, 6.0)).contains(q));
        let lit = resp.dragged() || (resp.hovered() && on_handle);
        p.rect_filled(handle, 4.0, if lit { hex(0x9A9DA3) } else { hex(0x6B6E73) });
        let resp = resp.hint(format!("Racks {first} à {last} sur {n} · glisse pour voir les autres{}", if n > BANK { ", ou choisis une banque à gauche" } else { "" }));
        if resp.dragged() {
            let dx = resp.drag_delta().x;
            if dx != 0.0 {
                return Some((off + dx * max_off / space).clamp(0.0, max_off));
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
        let n = self.rack.session.snapshots.len();
        let active = self.rack.current_scene();
        let next = self.rack.next_scene();
        let prev = self.rack.previous_scene();

        // GO, puis Précédente, à droite.
        let gr = Rect::from_min_size(pos2(band.right() - 10.0 - 190.0, cy - 25.0), vec2(190.0, 50.0));
        let pr = Rect::from_min_size(pos2(gr.left() - 8.0 - 130.0, cy - 25.0), vec2(130.0, 50.0));
        let presp = ua::button(ui, pr, egui::Id::unique("ua_cue_prev"), Label::Text("‹ PRÉCÉDENTE"), None, LIT_INK, true, 13.0);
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
                p.text(pos2(gr.left() + 14.0, cy), Align2::LEFT_CENTER, t, caps(13.0), ua::SOFT);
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
        let x0 = band.left() + 10.0;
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
                (hex(0x8C9096), "PASSÉE".to_string(), hex(0x8C9096))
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
                p.text(pos2(tx, cy + 11.0), Align2::LEFT_CENTER, fit(&p, &sub, &caps(13.0), tw), caps(13.0), sub_c);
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
    /// Au-dessus de chaque rack : une étiquette s'il y a quelque chose à savoir, sa charge et son
    /// retard. Au-dessus du maître : l'heure et la durée du concert.
    #[allow(clippy::too_many_arguments)]
    fn ua_band(&mut self, ui: &mut egui::Ui, band: Rect, x_off: f32, cols: &[(Col, f32, f32)], view_w: f32, o_off: f32, out_cols: &[(Col, f32, f32)], master_w: f32) {
        let p = ui.painter().clone();
        p.rect_filled(band, 0.0, ua::BAR_BG);
        p.line_segment([band.left_bottom(), band.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let racks_r = Rect::from_min_size(band.min, vec2(view_w, band.height()));
        let mc = Rect::from_min_max(pos2(band.right() - master_w, band.top()), band.max);
        let outs_r = Rect::from_min_max(pos2(racks_r.right(), band.top()), pos2(mc.left(), band.bottom()));
        let rate = self.card_rate();
        let running = self.rack.engine.running.is_some();
        let any_solo = self.rack.session.racks.iter().any(|r| r.solo);
        let placed = cols.iter().map(|c| (c, racks_r, x_off)).chain(out_cols.iter().map(|c| (c, outs_r, o_off)));
        for ((col, x, w), midr, off) in placed {
            let pc = p.with_clip_rect(midr);
            let cr = Rect::from_min_size(pos2(midr.left() + x - off, band.top()), vec2(*w, band.height()));
            if !cr.intersects(midr) {
                continue;
            }
            pc.line_segment([cr.right_top(), cr.right_bottom()], Stroke::new(1.0, hex(0x26282B)));
            // Audio arrêté : rien ne joue, rien à dire de chaque rack.
            let (Col::Rack(k), true) = (*col, running) else { continue };
            let cfg = &self.rack.session.racks[k];
            let ch = &self.rack.chains[k];
            let id = ch.id;
            let st = self.rack_meters.get(&id);
            let clip = st.is_some_and(|s| s[2].clip || s[3].clip);
            let cpu = if cfg.on { engine::rack_cpu(&ch.controls) } else { 0.0 };
            let late = if cfg.on { ch.latency } else { 0 };
            let tag = rack_tag(cfg.on, cfg.mute, cfg.solo, any_solo, clip);
            state_cell(&pc, cr, tag, &format!("{} %", (cpu * 100.0).round() as i32), &ms_text(late, rate));
            let resp = ui.interact(cr.intersect(midr), egui::Id::unique(("ua_state", id)), if clip { Sense::click() } else { Sense::hover() });
            let resp = resp.hint(tag.map_or("Charge du rack et retard ajouté par ses plugins", Tag::hint));
            if clip && resp.clicked() {
                if let Some(s) = self.rack_meters.get_mut(&id) {
                    s[2].clip = false;
                    s[3].clip = false;
                }
            }
        }
        let clock = crate::journal::now().1.chars().take(5).collect::<String>();
        let since = self.show_start.map(|t| duration_text(t.elapsed())).unwrap_or_else(|| "—".into());
        let big = FontId::new(26.0, strong());
        let x = mc.left() + 14.0;
        let (y1, y2) = (mc.center().y - 15.0, mc.center().y + 8.0);
        p.text(pos2(x, y1), Align2::LEFT_CENTER, "Heure", plain(13.0), ua::SOFT);
        let cw = p.text(pos2(x, y2), Align2::LEFT_CENTER, clock, big.clone(), hex(0xF4F5F6)).width().max(64.0);
        let x2 = x + cw + 24.0;
        p.text(pos2(x2, y1), Align2::LEFT_CENTER, "Depuis le début", plain(13.0), ua::SOFT);
        p.text(pos2(x2, y2), Align2::LEFT_CENTER, since, big, ua::YELLOW);
        ui.interact(mc, egui::Id::unique("ua_clock"), Sense::hover()).hint("Heure, et temps écoulé depuis la première scène rappelée");
    }

    // -----------------------------------------------------------------------
    // Menu de gauche
    // -----------------------------------------------------------------------
    /// Menu de gauche : sur la Console et la page Rack, ce qu'on affiche et le rack choisi ; partout, les pages en bas.
    pub(super) fn ua_nav(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>, menu: Menu) {
        let racks = self.rack.chains.len();
        if let Some(z) = NAV_FITS.iter().find(|z| z.need(menu, racks) <= r.height() + 0.5) {
            self.ua_nav_in(ui, r, *z, actions, menu);
            return;
        }
        // Fenêtre trop basse, même resserré (beaucoup de banques) : le menu défile.
        let z = NAV_FITS[NAV_FITS.len() - 1];
        let need = z.need(menu, racks);
        ui.painter().rect_filled(r, 0.0, hex(0x222326));
        let out = ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("ua_nav_v", menu))
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    let (rr, _) = ui.allocate_exact_size(vec2(r.width(), need), Sense::hover());
                    self.ua_nav_in(ui, rr, z, actions, menu);
                })
        });
        // Repère toujours visible à droite : on voit tout de suite que le menu continue.
        let (off, view_h) = (out.inner.state.clamped_offset().y, out.inner.inner_rect.height());
        let track = Rect::from_min_max(pos2(r.right() - 6.0, r.top() + 3.0), pos2(r.right() - 3.0, r.bottom() - 3.0));
        ua::scroll_mark(ui.painter(), track, off, view_h, need);
    }

    fn ua_nav_in(&mut self, ui: &mut egui::Ui, r: Rect, z: NavFit, actions: &mut Vec<Action>, menu: Menu) {
        let p = ui.painter().clone();
        ua::hgrad(&p, r, &[(0.0, hex(0x1E1F22)), (1.0, hex(0x26282B))]);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let x0 = r.left() + 9.0;
        let w = r.width() - 18.0;
        let head = |y: &mut f32, t: &str| {
            if z.head > 0.0 {
                p.text(pos2(x0 + 3.0, *y + z.head / 2.0), Align2::LEFT_CENTER, t, plain(13.0), ua::SOFT);
            }
            *y += z.head;
        };
        let mut top = r.top() + z.pad;
        let (title, views) = menu.views();
        if !views.is_empty() {
            let mut y = top;
            head(&mut y, title);
            let now = if menu == Menu::Settings { self.settings_part } else { usize::from(self.rack.session.routing_cables) };
            for (i, &(t, hint)) in views.iter().enumerate() {
                let rr = Rect::from_min_size(pos2(x0, y), vec2(w, z.tog));
                if ua::button(ui, rr, egui::Id::unique(("ua_view", menu, i)), Label::Text(t), (i == now).then_some(LIT), LIT_INK, true, 13.0).hint(hint).clicked() && i != now {
                    if menu == Menu::Settings {
                        self.settings_part = i;
                    } else {
                        self.routing_view(i);
                    }
                }
                y += z.tog + z.gap;
            }
            top = y + z.grp - z.gap;
        }
        if !menu.parts().is_empty() {
            let mut y = top;
            head(&mut y, "Afficher");
            let shown = match menu {
                Menu::Console => self.layout(self.ua_strips_h).shown().to_vec(),
                Menu::Scenes => self.rack.session.scenes_show.to_vec(),
                Menu::Routing => vec![self.route_all],
                _ => self.baie_shown().to_vec(),
            };
            for (i, &(t, what)) in menu.parts().iter().enumerate() {
                let rr = Rect::from_min_size(pos2(x0, y), vec2(w, z.tog));
                let on = shown[i];
                let resp = ui.interact(rr, egui::Id::unique(("ua_show", i)), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, t));
                p.rect_filled(rr, 4.0, Color32::from_white_alpha(if resp.is_pointer_button_down_on() { 6 } else if resp.hovered() { 28 } else { 15 }));
                p.text(rr.left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, t, caps(13.0), if on { hex(0xF1F2F3) } else { ua::SOFT });
                // Blanc : l'ambre est gardé au MIDI, le vert à ce qui tourne.
                let lc = rr.right_center() - vec2(13.5, 0.0);
                if on {
                    ua::led(&p, lc, 4.5, hex(0xF4F5F6), true);
                } else {
                    ua::led_off(&p, lc, 4.5);
                }
                if resp.hint(format!("{} {what}", if on { "Cacher" } else { "Afficher" })).clicked() {
                    match menu {
                        Menu::Console => self.toggle_part(i),
                        Menu::Scenes => self.scenes_toggle(i),
                        Menu::Routing => self.route_all ^= true,
                        _ => self.baie_toggle(i),
                    }
                }
                y += z.tog + z.gap;
            }
            top = y + z.grp - z.gap;
        }
        if matches!(menu, Menu::Console | Menu::Rack) {
            let mut y = top;
            if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(w, z.tog)), egui::Id::unique("ua_addrack"), Label::Text("+ RACK"), None, LIT_INK, true, 13.0)
                .hint("Ajouter un rack vide (première entrée libre)")
                .clicked()
            {
                actions.push(Action::AddRack);
            }
            y += z.tog + z.gap;
            // Le rack visé par les deux boutons suivants : sa couleur et son nom.
            let n = self.rack.chains.len();
            let cur = self.rack.cur().min(n.saturating_sub(1));
            let (name, color) = self.rack.session.racks.get(cur).map(|c| (c.name.clone(), rack_color(c.color))).unwrap_or_default();
            let cy = y + z.name - 12.0;
            p.rect_filled(Rect::from_center_size(pos2(x0 + 8.0, cy), vec2(10.0, 10.0)), 2.0, color);
            let nf = FontId::new(13.0, strong());
            p.text(pos2(x0 + 19.0, cy), Align2::LEFT_CENTER, fit(&p, &name, &nf, w - 19.0), nf, ua::INK_D);
            y += z.name + z.gap;
            if ua::button(ui, Rect::from_min_size(pos2(x0, y), vec2(w, z.tog)), egui::Id::unique("ua_copyrack"), Label::Text("COPIER"), None, LIT_INK, true, 13.0)
                .hint(format!("Dupliquer « {name} » avec ses plugins et réglages"))
                .clicked()
                && n > 0
            {
                actions.push(Action::DuplicateRack(cur));
            }
            y += z.tog + z.gap;
            // Retirer le rack choisi : texte rouge, et une confirmation avec son nom.
            let br = Rect::from_min_size(pos2(x0, y), vec2(w, z.tog));
            let resp = ua::button_ink(ui, br, egui::Id::unique("ua_delrack"), "RETIRER", hex(0xFFA9A3), 13.0);
            if n <= 1 {
                ui.painter().rect_filled(br, 4.0, Color32::from_black_alpha(130));
            }
            let hint = if n > 1 { format!("Retirer « {name} », le rack choisi (une confirmation est demandée)") } else { "Il faut garder au moins un rack".to_string() };
            if resp.hint(hint).clicked() && n > 1 {
                self.confirm_remove_rack = Some(cur);
            }
            y += z.tog + z.grp;
            // Banques de 8 racks : un clic les amène à gauche de la Console.
            if n > BANK && menu == Menu::Console {
                head(&mut y, "Banques");
                let bw = (w - 6.0) / 2.0;
                // Défilé jusqu'au bout : la dernière banque est à l'écran, même si elle est courte.
                let first = (self.ua_x_off / self.ua_strip_w).round() as usize;
                let lit = if first > 0 && first + self.ua_seen >= n { (n - 1) / BANK } else { first / BANK };
                for b in 0..n.div_ceil(BANK) {
                    let br = Rect::from_min_size(pos2(x0 + (b % 2) as f32 * (bw + 6.0), y + (b / 2) as f32 * (z.tog + z.gap)), vec2(bw, z.tog));
                    let (a, e) = (b * BANK + 1, ((b + 1) * BANK).min(n));
                    let on = lit == b;
                    if ua::button(ui, br, egui::Id::unique(("ua_bank", b)), Label::Text(&format!("{a}-{e}")), on.then_some(LIT), LIT_INK, true, 13.0)
                        .hint(format!("Montrer les racks {a} à {e}"))
                        .clicked()
                    {
                        self.ua_scroll_to = Some((b * BANK) as f32 * self.ua_strip_w);
                    }
                }
            }
        }

        // Pages, en bas ; JOUER à part, sous un trait : il quitte les réglages pour le concert.
        let pages: [(View, &str, &str); PAGES] = [
            (View::Overview, "CONSOLE", "Tous les racks en tranches (F1)"),
            (View::Rack, "RACK", "Le rack choisi en détail, et la bibliothèque de plugins (F2)"),
            (View::Show, "SCÈNES", "Conducteur des scènes, GO, ce qui change (F3)"),
            (View::Routing, "ROUTING", "Qui entre où, qui sort où, sortie Windows, alignement (F4)"),
            (View::Midi, "MIDI", "Assignations : pédalier, GO, scènes, racks, plugins (F5)"),
            (View::Projects, "PROJETS", "Le projet ouvert, tes autres projets : nouveau, ouvrir, exporter"),
            (View::Settings, "RÉGLAGES", "Carte son, affichage, plugins, diagnostic"),
        ];
        let jr = Rect::from_min_size(pos2(x0, r.bottom() - z.pad - z.page), vec2(w, z.page));
        if ua::button(ui, jr, egui::Id::unique(("ua_page", "JOUER")), Label::Text("JOUER"), None, LIT_INK, true, 13.0).hint("Plein écran pour le concert, verrouillable (F11)").clicked() {
            let ctx = ui.ctx().clone();
            self.set_stage(&ctx, true);
        }
        let line = jr.top() - z.grp - 0.5;
        p.line_segment([pos2(x0, line), pos2(x0 + w, line)], Stroke::new(1.0, hex(0x3A3D42)));
        let mut y = line - 0.5 - z.grp - NavFit::column(PAGES, z.page, z.gap) - z.head;
        head(&mut y, "Pages");
        for (v, label, hint) in pages {
            let br = Rect::from_min_size(pos2(x0, y), vec2(w, z.page));
            let active = v == self.view;
            if ua::button(ui, br, egui::Id::unique(("ua_page", label)), Label::Text(label), active.then_some(LIT), LIT_INK, true, 13.0).hint(hint).clicked() {
                if v == View::Settings {
                    self.open_settings();
                } else {
                    self.view = v;
                }
            }
            y += z.page + z.gap;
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
        let running = self.rack.engine.running.is_some();
        let p = ui.painter().clone();
        ua::silver(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, color);
        let x0 = r.left() + PAD;
        let x1 = r.right() - PAD;
        let w = x1 - x0;
        let mut y = r.top() + COLOR_H;
        let mut changed = false;

        // 1. Entrée : canal et marche, toujours visibles ; trim et phase.
        let ey = y + if l.compact { 7.0 } else { 9.0 };
        let pw = Rect::from_min_size(pos2(x1 - 28.0, ey), vec2(28.0, SEL_H));
        let sel = Rect::from_min_max(pos2(x0, ey), pos2(pw.left() - 4.0, ey + SEL_H));
        let iresp = ui.interact(sel, egui::Id::unique(("ua_in", id)), Sense::click());
        select_well(&p, sel, &iresp);
        let kr = p.text(sel.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, "Entrée", plain(13.0), ua::SOFT);
        let f = caps(13.0);
        let val = if cfg.has_input() { pair_label(cfg.in_l, cfg.in_r) } else { "—".to_string() };
        p.text(pos2(kr.right() + 4.0, sel.center().y), Align2::LEFT_CENTER, fit(&p, &val, &f, sel.right() - 19.0 - kr.right() - 4.0), f, if cfg.has_input() { ua::LCD } else { ua::SOFT });
        let iresp = iresp.hint(input_hint(&cfg));
        let choices = self.input_choices();
        egui::Popup::menu(&iresp).show(|ui| input_menu(ui, k, &cfg, &choices, actions));
        // Allumé mais sans courant (audio arrêté) : vert sombre.
        let lit = on.then_some(if running { ua::GREEN } else { ua::GREEN_DIM });
        let presp = ua::button(ui, pw, egui::Id::unique(("ua_on", id)), Label::Power, lit, if running { hex(0x06130A) } else { Color32::WHITE }, false, 13.0)
            .hint(if on { "Allumé : la chaîne traite le son · clic : éteindre (le son passe sans traitement)" } else { "Éteint : le son passe sans traitement · clic : rallumer" });
        if !self.learn_spot(&presp, Target::RackOn(id), actions) && presp.clicked() {
            actions.push(Action::RackOn(k, !on));
        }
        y += l.entry_h();
        if l.trim {
            let kr = Rect::from_min_size(pos2(r.left() + 3.0, y), vec2(50.0, 50.0));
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
            let tx = kr.right() + 3.0;
            let phr = Rect::from_min_size(pos2(x1 - 28.0, y), vec2(28.0, 24.0));
            p.text(pos2(tx, phr.center().y), Align2::LEFT_CENTER, "TRIM", caps(13.0), hex(0x2A2C2F));
            if ua::button(ui, phr, egui::Id::unique(("ua_phase", id)), Label::Text("Ø"), cfg.invert.then_some(ua::CYAN), LIT_INK, false, 15.0)
                .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
                .clicked()
            {
                self.rack.set_rack_invert(k, !cfg.invert);
            }
            let gain = self.rack.session.racks[k].in_gain_db;
            ua::lcd(&p, Rect::from_min_max(pos2(tx, y + 27.0), pos2(x1, y + 49.0)), &ua::db_text(gain), ua::LCD, 13.0, true);
            y += TRIM_H;
        }

        // 2. Chaîne : un emplacement par plugin.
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
        let band = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), SECT_H));
        if ua::band_fold(ui, band, egui::Id::unique(("ua_fold_chain", id)), "CHAÎNE", &plugs.len().to_string(), l.rows > 0)
            .hint(if l.rows > 0 { "Replier la chaîne sur toutes les tranches" } else { "Ouvrir la chaîne sur toutes les tranches" })
            .clicked()
        {
            self.toggle_part(CHAIN);
        }
        let mut sy = band.bottom() + l.chain_pad().0;
        let shown = if plugs.len() <= l.rows { plugs.len() } else { l.rows.saturating_sub(1) };
        for i in 0..l.rows {
            let sr = Rect::from_min_size(pos2(x0, sy), vec2(w, l.slot_h()));
            if i < shown {
                self.ua_slot(ui, k, i, &plugs[i], sr, on, running, actions);
            } else if i == shown && plugs.len() > shown {
                let rest = plugs.len() - shown;
                let resp = ui.interact(sr, egui::Id::unique(("ua_more", id)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(sr, 3.0, Color32::from_white_alpha(70));
                }
                p.rect_stroke(sr, 3.0, Stroke::new(1.0, hex(0x6B6E73)), egui::StrokeKind::Inside);
                p.text(sr.center(), Align2::CENTER_CENTER, format!("+ {rest} autre{}", if rest > 1 { "s" } else { "" }), caps(13.0), hex(0x2A2C2F));
                if resp.hint("Voir toute la chaîne : ouvre ce rack").clicked() {
                    actions.push(Action::SelectRack(k));
                }
            } else {
                let resp = ui.interact(sr, egui::Id::unique(("ua_empty", id, i)), Sense::click());
                ua::well(&p, sr, true);
                p.text(sr.center(), Align2::CENTER_CENTER, "+", FontId::new(16.0, strong()), if resp.hovered() { ua::LCD } else { ua::INK_D3 });
                if resp.hint("Ajouter un plugin : ouvre ce rack avec la bibliothèque").clicked() {
                    actions.push(Action::SelectRack(k));
                }
            }
            sy += l.slot_h() + SLOT_GAP;
        }
        y += l.chain_h();

        // 3. Départs : un bouton par sortie.
        let band = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), SECT_H));
        if ua::band_fold(ui, band, egui::Id::unique(("ua_fold_sends", id)), "DÉPARTS", &cfg.outs.len().to_string(), l.sends)
            .hint(if l.sends { "Replier les départs sur toutes les tranches" } else { "Ouvrir les départs sur toutes les tranches" })
            .clicked()
        {
            self.toggle_part(SENDS);
        }
        if l.sends {
            let mut sy = band.bottom() + 10.0;
            for (j, o) in cfg.outs.iter().enumerate() {
                let label = self.out_name(o);
                let db = cfg.out_db(o);
                let kr = Rect::from_min_size(pos2(r.left() + 4.0, sy + 1.0), vec2(36.0, 36.0));
                let mut t = 1.0 - ua::fader_pos(db);
                let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("ua_send", id, j)), &mut t, 0.0, if on { ua::MAGENTA } else { hex(0x7D8187) }, false, 0.01);
                if ch {
                    self.rack.set_out_level(k, *o, (ua::fader_db(1.0 - t) * 2.0).round() / 2.0);
                }
                if kresp.double_clicked() {
                    self.rack.set_out_level(k, *o, 0.0);
                }
                kresp.hint(format!("Niveau envoyé vers {label} : glisse vers le haut ou le bas · double-clic : 0 dB"));
                let tx = kr.right() + 3.0;
                let nr = Rect::from_min_max(pos2(tx, sy), pos2(x1, sy + 16.0));
                let nresp = ui.interact(nr, egui::Id::unique(("ua_sendname", id, j)), Sense::click());
                let f = caps(13.0);
                p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &label.replace("Sortie Windows", "Windows").to_uppercase(), &f, nr.width()), f, ua::INK_S);
                let o2 = *o;
                let nresp = nresp.hint(format!("{label} · clic droit : retirer cette sortie"));
                nresp.context_menu(|ui| {
                    if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                        let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                        actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                        ui.close();
                    }
                });
                ua::lcd(&p, Rect::from_min_max(pos2(tx, sy + 17.0), pos2(x1, sy + SEND_H)), &ua::db_text(db), ua::LCD, 13.0, true);
                sy += SEND_H + 8.0;
            }
        }

        // 4. Pied, depuis le bas : le nom, l'afficheur, le fader et son vumètre, Solo / Muet, la sortie.
        let g = l.gap();
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - l.label_h()), r.max);
        let mut fy = label_r.top() - g - 1.0;
        if l.fader {
            let vol_r = Rect::from_min_size(pos2(x1 - 78.0, fy - VOL_H), vec2(78.0, VOL_H));
            let fz_top = vol_r.top() - g - l.fh;
            let mw = METER_STRIP.width();
            let gx = (r.center().x - (ua::FADER_W + 4.0 + mw) / 2.0).round();
            let fr = Rect::from_min_size(pos2(gx, fz_top), vec2(ua::FADER_W, l.fh));
            let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique(("ua_fader", id)), &mut self.rack.session.racks[k].out_gain_db, false);
            changed |= ch;
            fresp.hint("Volume du rack : glisse, clic ou molette · double-clic : 0 dB");
            let mr = Rect::from_min_size(pos2(fr.right() + 4.0, fz_top), vec2(mw, l.fh));
            let st = self.rack_meters.entry(id).or_default();
            ua::meter(&p, mr, &[&st[2], &st[3]], METER_STRIP, true, running);
            let clip = st[2].clip || st[3].clip;
            let mresp = ui.interact(mr, egui::Id::unique(("ua_meter", id)), Sense::click());
            if mresp.hint(if clip { "Sortie du rack : saturation détectée · clic : effacer" } else { "Sortie du rack, gauche et droite · le chiffre : la crête" }).clicked() {
                if let Some(s) = self.rack_meters.get_mut(&id) {
                    s[2].clip = false;
                    s[3].clip = false;
                }
            }
            let vol = self.rack.session.racks[k].out_gain_db;
            ua::lcd(&p, vol_r, &ua::db_text(vol), if cfg.mute { ua::RED_SOFT } else { ua::LCD }, 14.0, true);
            fy = fz_top - g;
        }
        let half = (w - 6.0) / 2.0;
        let sr = Rect::from_min_size(pos2(x0, fy - l.sm_h()), vec2(half, l.sm_h()));
        let mr = Rect::from_min_size(pos2(sr.right() + 6.0, sr.top()), vec2(half, l.sm_h()));
        let sresp = ua::button(ui, sr, egui::Id::unique(("ua_solo", id)), Label::Text("S"), cfg.solo.then_some(ua::YELLOW), LIT_INK, false, 15.0).hint("Solo : seuls les racks en solo sonnent");
        if !self.learn_spot(&sresp, Target::RackSolo(id), actions) && sresp.clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }
        // Coupé par le solo d'un autre : M n'est pas enfoncé, il est seulement cerclé de rouge.
        let by_solo = !cfg.mute && !cfg.solo && self.rack.session.racks.iter().any(|c| c.solo);
        let mresp = ua::button(ui, mr, egui::Id::unique(("ua_mute", id)), Label::Text(if by_solo { "" } else { "M" }), cfg.mute.then_some(ua::RED), LIT_INK, false, 15.0);
        if by_solo {
            mresp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), false, "M"));
            p.rect_stroke(mr, 4.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
            p.text(mr.center(), Align2::CENTER_CENTER, "M", caps(15.0), hex(0xA30F07));
        }
        let mresp = mresp.hint(if cfg.mute {
            "Muet : clic pour rétablir le son"
        } else if by_solo {
            "Silencieux : un autre rack est en solo · clic : couper aussi la sortie de celui-ci"
        } else {
            "Couper la sortie de ce rack"
        });
        if !self.learn_spot(&mresp, Target::RackMute(id), actions) && mresp.clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        fy = sr.top() - g;
        self.ua_out_select(ui, k, &cfg, Rect::from_min_max(pos2(x0, fy - SEL_H), pos2(x1, fy)), true, actions);

        // Étiquette de couleur avec le nom.
        p.rect_filled(label_r, 0.0, color);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, Color32::from_black_alpha(115)));
        p.line_segment([label_r.left_top() + vec2(0.0, 1.0), label_r.right_top() + vec2(0.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(90)));
        let nf = FontId::new(16.0, strong());
        let nresp = ui.interact(label_r, egui::Id::unique(("ua_name", id)), Sense::click());
        p.text(label_r.center(), Align2::CENTER_CENTER, fit(&p, &cfg.name, &nf, label_r.width() - 12.0), nf, ua::INK);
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

        // Rack choisi (celui de COPIER et RETIRER) : cadre blanc, liseré sombre pour ressortir sur l'argent.
        if k == self.rack.cur() {
            p.rect_stroke(r, 0.0, Stroke::new(4.0, Color32::from_black_alpha(120)), egui::StrokeKind::Inside);
            p.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::WHITE), egui::StrokeKind::Inside);
        }
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    /// Emplacement de plugin : LED, nom, BYP si contourné, trait cyan si dosé.
    #[allow(clippy::too_many_arguments)]
    fn ua_slot(&mut self, ui: &mut egui::Ui, k: usize, i: usize, pl: &Plug, sr: Rect, on: bool, running: bool, actions: &mut Vec<Action>) {
        let resp = ui.interact(sr, egui::Id::unique(("ua_slot", pl.uid)), Sense::click());
        let p = ui.painter().clone();
        ua::well(&p, sr, true);
        // Le clic attend un instant de savoir s'il est double : l'emplacement répond tout de suite.
        let held = resp.is_pointer_button_down_on() || self.slot_click.is_some_and(|c| c.1 == pl.uid);
        if held {
            p.rect_filled(sr, 3.0, hex(0x2B2D31));
            p.rect_stroke(sr, 3.0, Stroke::new(2.0, Color32::from_white_alpha(150)), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_stroke(sr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
        }
        let active = !pl.bypass && on && !pl.faulted;
        let lc = pos2(sr.left() + 10.5, sr.center().y);
        if pl.faulted {
            ua::led(&p, lc, 3.5, ua::RED, true);
        } else if !active {
            ua::led_off(&p, lc, 3.5);
        } else if running {
            ua::led(&p, lc, 3.5, ua::GREEN, true);
        } else {
            p.circle_filled(lc, 3.5, ua::GREEN_DIM);
        }
        let mut name_w = sr.width() - 21.0 - 7.0;
        let right = if pl.faulted { "ERREUR" } else if pl.bypass { "BYP" } else { "" };
        if !right.is_empty() {
            let rr = p.text(sr.right_center() - vec2(7.0, 0.0), Align2::RIGHT_CENTER, right, caps(13.0), if pl.faulted { ua::RED_SOFT } else { ua::SCALE_INK });
            name_w -= rr.width() + 6.0;
        }
        let f = FontId::new(13.0, strong());
        let ink = if active { hex(0xF2F3F4) } else { ua::SOFT };
        let nr = p.text(pos2(sr.left() + 21.0, sr.center().y), Align2::LEFT_CENTER, fit(&p, &pl.name, &f, name_w), f, ink);
        if !on {
            // Rack éteint : aucun plugin ne travaille, quel que soit son propre état.
            p.line_segment([pos2(nr.left() - 1.0, nr.center().y + 1.0), pos2(nr.right() + 1.0, nr.center().y + 1.0)], Stroke::new(1.0, ink));
        }
        if active && pl.mix < 0.995 {
            p.rect_filled(Rect::from_min_size(pos2(sr.left() + 3.0, sr.bottom() - 4.0), vec2((sr.width() - 6.0) * pl.mix, 2.0)), 1.0, ua::CYAN);
        }
        let name = &pl.name;
        let dosage = if pl.mix < 0.995 { format!(" · dosé à {} %", (pl.mix * 100.0).round() as i32) } else { String::new() };
        let hint = if pl.faulted {
            format!("{name} : en erreur · clic : réessayer")
        } else if pl.bypass {
            format!("{name} : bypass · clic : rallumer · double-clic : interface · clic droit : menu (retirer, monter…)")
        } else {
            format!("{name}{dosage} · clic : bypass · double-clic : interface · clic droit : dosage, retirer, monter…")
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
            if ui.button(if bypass { "Rallumer" } else { "Bypass" }).clicked() {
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
    /// Sur la Console (argent), le puits porte le mot « Sortie » ; sur la page Rack, il est à côté.
    pub(super) fn ua_out_select(&mut self, ui: &mut egui::Ui, k: usize, cfg: &crate::session::RackConfig, r: Rect, on_silver: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let resp = ui.interact(r, egui::Id::unique(("ua_outsel", cfg.id)), Sense::click());
        if on_silver {
            select_well(&p, r, &resp);
        } else {
            ua::well(&p, r, false);
            if resp.hovered() {
                p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
            }
            ua::caret(&p, r.right_center() - vec2(10.0, 0.0), hex(0x8C9096));
        }
        let lr = if on_silver {
            p.text(r.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, "Sortie", plain(13.0), ua::SOFT)
        } else {
            Rect::from_min_size(r.left_center() + vec2(4.0, 0.0), vec2(0.0, 0.0))
        };
        let (val, col) = if cfg.outs.is_empty() && cfg.is_unused() {
            ("—".to_string(), hex(0x8C9096))
        } else if cfg.outs.is_empty() {
            ("AUCUNE".to_string(), if on_silver { ua::RED_SOFT } else { ua::RED_INK })
        } else {
            (cfg.outs.iter().map(|o| self.out_short(o)).collect::<Vec<_>>().join(" · "), ua::MAGENTA_INK)
        };
        let vx = lr.right() + 6.0;
        let f = caps(13.0);
        // Trop long pour la tranche : le numéro seul suffit à dire « mono ».
        let val = if p.layout_no_wrap(val.clone(), f.clone(), col).size().x > r.right() - 20.0 - vx { val.replace(" mono", "") } else { val };
        p.text(pos2(vx, r.center().y), Align2::LEFT_CENTER, fit(&p, &val, &f, r.right() - 20.0 - vx), f, col);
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
        p.rect_filled(r, 0.0, if resp.is_pointer_button_down_on() { hex(0x121315) } else if resp.hovered() { hex(0x26282B) } else { hex(0x1A1B1D) });
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let col = if resp.hovered() { ua::LCD } else { ua::SOFT };
        let g = p.layout_no_wrap("+ RACK".to_string(), caps(13.0), col);
        let pos = pos2(r.center().x - g.size().y / 2.0, r.center().y + g.size().x / 2.0);
        p.add(egui::epaint::TextShape::new(pos, g, col).with_angle(-std::f32::consts::FRAC_PI_2));
        if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
            actions.push(Action::AddRack);
        }
    }

    // -----------------------------------------------------------------------
    // Tranche de sortie
    // -----------------------------------------------------------------------
    /// Étroite, avec un grand vumètre lisible de loin dans tout le haut.
    fn ua_out_strip(&mut self, ui: &mut egui::Ui, o: OutPair, r: Rect, l: &Layout) {
        let p = ui.painter().clone();
        ua::anthracite(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, hex(0x5A5D62));
        let key = (o.l, o.r);
        let running = self.rack.engine.running.is_some();
        let x0 = r.left() + PAD;
        let x1 = r.right() - PAD;
        let g = l.gap();
        let name = self.out_name(&o);
        let desc = self.out_desc(&o);
        let mono = o.is_mono();
        let sect = Rect::from_min_size(pos2(r.left(), r.top() + COLOR_H), vec2(r.width(), SECT_H));
        ua::band(&p, sect, if mono && l.compact { "MONO" } else { "SORTIE" });
        let mut top = sect.bottom() + PAD;
        let mut help = sect;
        if !l.compact {
            let dr = Rect::from_min_size(sect.left_bottom(), vec2(r.width(), 28.0));
            let f = plain(13.0);
            let t = if mono { format!("Mono · {desc}") } else { desc.clone() };
            p.text(dr.center(), Align2::CENTER_CENTER, fit(&p, &t, &f, r.width() - 10.0), f, hex(0xC3C5C9));
            top = dr.bottom();
            help = help.union(dr);
        }
        ui.interact(help, egui::Id::unique(("ua_outdesc", key)), Sense::hover()).hint(format!("{name}{} : {desc}", if mono { ", en mono" } else { "" }));

        let level = o.level(&self.rack.session.outputs).copied();
        let (db, muted) = level.map(|x| (x.db, x.mute)).unwrap_or((0.0, false));
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - l.label_h()), r.max);
        let mut fy = label_r.top() - g - 1.0;
        if l.fader {
            let vol_r = Rect::from_center_size(pos2(r.center().x, fy - VOL_H / 2.0), vec2(78.0, VOL_H));
            let fz_top = vol_r.top() - g - l.fh;
            // La fente un peu à gauche du centre : la graduation et le capuchon sont centrés ensemble.
            let fr = Rect::from_min_size(pos2((r.center().x - ua::FADER_W / 2.0 - 4.0).round(), fz_top), vec2(ua::FADER_W, l.fh));
            let mut v = db;
            let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique(("ua_outfader", key)), &mut v, true);
            if ch {
                self.rack.set_output_db(o, v);
            }
            fresp.hint(format!("Volume de {name}, pour tous les racks qui y vont · double-clic : 0 dB"));
            ua::lcd(&p, vol_r, &ua::db_text(db), if muted { ua::RED_SOFT } else { ua::LCD }, 14.0, false);
            fy = fz_top - g;
        }
        let mb = Rect::from_min_max(pos2(x0, fy - l.sm_h()), pos2(x1, fy));
        if ua::button(ui, mb, egui::Id::unique(("ua_outmute", key)), Label::Text("M"), muted.then_some(ua::RED), LIT_INK, true, 15.0)
            .hint(if muted { format!("{name} coupée · clic : rétablir") } else { format!("Couper {name}") })
            .clicked()
        {
            self.rack.set_output_mute(o, !muted);
        }

        let mr = Rect::from_center_size(pos2(r.center().x, (top + mb.top() - g) / 2.0), vec2(METER_BIG.width(), (mb.top() - g - top).max(0.0)));
        let st = self.out_meters.entry(key).or_default();
        if mono {
            ua::meter(&p, mr, &[&st[0]], METER_BIG, false, running);
        } else {
            ua::meter(&p, mr, &[&st[0], &st[1]], METER_BIG, false, running);
        }
        let clip = st[0].clip || st[1].clip;
        let mresp = ui.interact(mr, egui::Id::unique(("ua_outmeter", key)), Sense::click());
        if mresp.hint(if clip { "Saturation détectée sur cette sortie · clic : effacer" } else if mono { "Niveau de la sortie, en mono" } else { "Niveau de la sortie, gauche et droite" }).clicked() {
            if let Some(s) = self.out_meters.get_mut(&key) {
                s[0].clip = false;
                s[1].clip = false;
            }
        }

        ua::vgrad(&p, label_r, &[(0.0, hex(0x4B4E53)), (1.0, hex(0x3A3D41))]);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, hex(0x111111)));
        let f = FontId::new(14.0, strong());
        p.text(label_r.center(), Align2::CENTER_CENTER, fit(&p, &name.replace("Sortie Windows", "Windows"), &f, label_r.width() - 8.0), f, hex(0xF4F5F6));
    }

    // -----------------------------------------------------------------------
    // Maître
    // -----------------------------------------------------------------------
    fn ua_master(&mut self, ui: &mut egui::Ui, r: Rect, l: &Layout, with_scene: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let m = fit_master(r.height(), l, with_scene);
        let running = self.rack.engine.running.is_some();
        ua::master_bg(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), COLOR_H)), 0.0, Color32::WHITE);
        if !m.compact {
            ua::band(&p, Rect::from_min_size(pos2(r.left(), r.top() + COLOR_H), vec2(r.width(), SECT_H)), "MAÎTRE");
        }
        let x0 = r.left() + 14.0;
        let x1 = r.right() - 14.0;
        let w = x1 - x0;
        let mut y = r.top() + m.head() + m.gap();
        let ctl = self.rack.engine.controls.clone();

        // Mono, Atténuer, et l'alignement des sorties : un réglage, pas un état à surveiller.
        let third = ((w - 12.0) / 3.0).floor();
        let cell = |i: usize| Rect::from_min_size(pos2(x0 + i as f32 * (third + 6.0), y), vec2(if i == 2 { w - 2.0 * (third + 6.0) } else { third }, m.row_h()));
        let mono = ctl.mono.load(Ordering::Relaxed);
        let dim = ctl.dim.load(Ordering::Relaxed);
        if ua::button(ui, cell(0), egui::Id::unique("ua_mono"), Label::Text("MONO"), mono.then_some(LIT), LIT_INK, true, 13.0)
            .hint(if mono { "Mono : chaque sortie joue gauche + droite des deux côtés · clic : revenir en stéréo" } else { "Écouter en mono (gauche + droite) sur toutes les sorties" })
            .clicked()
        {
            ctl.mono.store(!mono, Ordering::Relaxed);
        }
        if ua::button(ui, cell(1), egui::Id::unique("ua_dim"), Label::Text("ATTÉNUER"), dim.then_some(LIT), LIT_INK, true, 13.0)
            .hint(if dim { "Atténué de 20 dB · clic : revenir au niveau" } else { "Baisser tout de 20 dB, le temps de parler" })
            .clicked()
        {
            ctl.dim.store(!dim, Ordering::Relaxed);
        }
        let aligned = self.rack.session.align_outputs;
        let aresp = ua::button(ui, cell(2), egui::Id::unique("ua_align"), Label::Text("ALIGNÉES"), None, LIT_INK, true, 13.0);
        aresp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), aligned, "ALIGNÉES"));
        if aligned {
            ua::active_bar(&p, cell(2));
        }
        if aresp
            .hint(if aligned {
                "Sorties alignées : chaque rack est retardé pour arriver en même temps que le plus lent · clic : ne plus aligner"
            } else {
                "Sorties non alignées · clic : retarder les racks pour qu'ils arrivent en même temps"
            })
            .clicked()
        {
            actions.push(Action::SetAlign(!aligned));
        }
        y += m.row_h() + m.gap();

        // Couper tout.
        let cr = Rect::from_min_size(pos2(x0, y), vec2(w, m.cut_h()));
        let muted = ctl.mute.load(Ordering::Relaxed);
        let cresp = ui.interact(cr, egui::Id::unique("ua_cut"), Sense::click());
        cresp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), muted, "COUPER TOUT"));
        let down = cresp.is_pointer_button_down_on();
        if muted {
            p.rect_filled(cr, 6.0, if down { hex(0xC92A21) } else { ua::RED });
            p.text(cr.center(), Align2::CENTER_CENTER, "SORTIE COUPÉE", caps(17.0), ua::INK);
        } else {
            p.rect_filled(cr, 6.0, ua::RED.gamma_multiply(if down { 0.34 } else if cresp.hovered() { 0.16 } else { 0.08 }));
            p.rect_stroke(cr, 6.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
            p.text(cr.center(), Align2::CENTER_CENTER, "COUPER TOUT", caps(17.0), ua::RED_SOFT);
        }
        let cresp = cresp.hint(if muted { "Sortie coupée : clic pour rétablir le son" } else { "Coupe immédiatement tout le son de sortie" });
        if !self.learn_spot(&cresp, Target::Mute, actions) && cresp.clicked() {
            // Même chemin que la pédale : écrit aussi « Sortie coupée / rétablie » au journal.
            actions.push(Action::Run(Target::Mute));
        }
        y += m.cut_h() + m.gap();

        // Scène en cours et GO.
        if with_scene {
            self.ua_scene(ui, Rect::from_min_size(pos2(x0, y), vec2(w, m.scene_h)));
            y += m.scene_h + m.gap();
            self.ua_go(ui, Rect::from_min_size(pos2(x0, y), vec2(w, m.go_h)), running, actions);
        }

        // Fader du maître, aligné par le bas sur ceux des tranches.
        let g = l.gap();
        let label_r = Rect::from_min_max(pos2(r.left(), r.bottom() - l.label_h()), r.max);
        let lcd_r = Rect::from_center_size(pos2(r.center().x, label_r.top() - g - 1.0 - VOL_H / 2.0), vec2(110.0, VOL_H));
        let fz_top = lcd_r.top() - g - m.fh;
        let mw = METER_MASTER.width();
        let gx = (r.center().x - (ua::FADER_W + 8.0 + mw) / 2.0).round();
        let fr = Rect::from_min_size(pos2(gx, fz_top), vec2(ua::FADER_W, m.fh));
        let mut v = self.rack.session.master_db;
        let (ch, fresp) = ua::fader(ui, fr, egui::Id::unique("ua_master_fader"), &mut v, true);
        if ch {
            self.rack.set_master_db(v);
        }
        fresp.hint("Volume général, sur toutes les sorties · double-clic : 0 dB");
        let mr = Rect::from_min_size(pos2(fr.right() + 8.0, fz_top), vec2(mw, m.fh));
        ua::meter(&p, mr, &[&self.master_meters[0], &self.master_meters[1]], METER_MASTER, false, running);
        let clip = self.master_meters[0].clip || self.master_meters[1].clip;
        let mresp = ui.interact(mr, egui::Id::unique("ua_master_meter"), Sense::click());
        if mresp.hint(if clip { "Saturation détectée sur une sortie · clic : effacer" } else { "La plus forte des sorties, gauche et droite" }).clicked() {
            self.master_meters[0].clip = false;
            self.master_meters[1].clip = false;
        }
        ua::lcd(&p, lcd_r, &ua::db_text(self.rack.session.master_db), ua::LCD, 15.0, false);
        ua::vgrad(&p, label_r, &[(0.0, hex(0xF4F5F6)), (1.0, hex(0xC9CBCF))]);
        p.line_segment([label_r.left_top(), label_r.right_top()], Stroke::new(1.0, Color32::BLACK));
        p.text(label_r.center(), Align2::CENTER_CENTER, "MAÎTRE", caps(16.0), ua::INK);
    }

    /// Scène en cours : son numéro, son nom en grand, depuis quand.
    fn ua_scene(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        let n = self.rack.session.snapshots.len();
        let active = self.rack.current_scene();
        let resp = ui.interact(r, egui::Id::unique("ua_scene"), Sense::click());
        ua::well(&p, r, false);
        if resp.hovered() {
            p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(if resp.is_pointer_button_down_on() { 110 } else { 40 })), egui::StrokeKind::Inside);
        }
        let top = match active {
            Some(a) => format!("Scène {} / {n}", a + 1),
            None if n == 0 => "Scènes".to_string(),
            None => format!("{n} scène{}", if n > 1 { "s" } else { "" }),
        };
        let cur = active.map(|a| self.rack.session.snapshots[a].name.clone()).unwrap_or_else(|| if n == 0 { "aucune".into() } else { "aucune rappelée".into() });
        let since = active.and(self.scene_since).map(|(_, t0)| format!("depuis {}", duration_text(t0.elapsed())));
        let ink = hex(0xF4F5F6);
        if r.height() >= 110.0 {
            let x = r.left() + 14.0;
            p.text(pos2(x, r.top() + 21.0), Align2::LEFT_CENTER, top, FontId::new(15.0, strong()), ua::YELLOW);
            shrink_text(&p, pos2(x, r.center().y), &cur, &[34.0, 28.0, 23.0], r.width() - 28.0, ink);
            if let Some(s) = since {
                p.text(pos2(x, r.bottom() - 20.0), Align2::LEFT_CENTER, s, plain(14.0), ua::SCALE_INK);
            }
        } else {
            let x = r.left() + 12.0;
            let y = r.top() + 16.0 + (r.height() - 60.0) * 0.18;
            p.text(pos2(x, y), Align2::LEFT_CENTER, top, FontId::new(13.0, strong()), ua::YELLOW);
            if let Some(s) = since {
                p.text(pos2(r.right() - 12.0, y), Align2::RIGHT_CENTER, s, plain(13.0), ua::SCALE_INK);
            }
            let big = 24.0 + ((r.height() - 60.0) * 0.2).min(6.0);
            shrink_text(&p, pos2(x, r.bottom() - 21.0 - (r.height() - 60.0) * 0.28), &cur, &[big, 20.0], r.width() - 24.0, ink);
        }
        if resp.hint("Scène en cours · clic : page Scènes (F3)").clicked() {
            self.view = View::Show;
        }
    }

    /// GO : vert quand il y a une scène à rappeler ; sans courant si l'audio est arrêté (il marche quand même).
    fn ua_go(&mut self, ui: &mut egui::Ui, r: Rect, running: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let n = self.rack.session.snapshots.len();
        let next = self.rack.next_scene();
        let resp = ui.interact(r, egui::Id::unique("ua_go"), if next.is_some() || self.learn_all { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, next.is_some(), "GO"));
        let (hot, down) = (resp.hovered(), resp.is_pointer_button_down_on());
        let go = FontId::new(if r.height() < 120.0 { 48.0 } else { 60.0 }, strong());
        let x = r.left() + 16.0;
        match next {
            Some(nk) => {
                let ink = if running {
                    let (a, b) = if down { (hex(0x159A3F), hex(0x1BAB49)) } else if hot { (hex(0x5CF08C), hex(0x27CC5A)) } else { (hex(0x3BE771), hex(0x1FB84E)) };
                    p.rect_filled(r.expand(3.0), 10.0, ua::GREEN.gamma_multiply(0.16));
                    p.rect_filled(r, 8.0, b);
                    ua::vgrad(&p, Rect::from_min_max(r.min + vec2(3.0, 1.0), pos2(r.right() - 3.0, r.bottom() - 3.0)), &[(0.0, a), (1.0, b)]);
                    p.rect_stroke(r, 8.0, Stroke::new(1.0, hex(0x0B4A1E)), egui::StrokeKind::Inside);
                    hex(0x04140A)
                } else {
                    p.rect_filled(r, 8.0, if down { hex(0x141517) } else if hot { hex(0x2B2D31) } else { hex(0x1E2023) });
                    p.rect_stroke(r, 8.0, Stroke::new(2.0, hex(0x7C8086)), egui::StrokeKind::Inside);
                    ua::INK_D
                };
                let gr = p.text(r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "GO", go, ink);
                p.text(pos2(x, r.center().y - 14.0), Align2::LEFT_CENTER, "Suivante", FontId::new(14.0, strong()), ink);
                let sizes: &[f32] = if r.height() < 100.0 { &[22.0, 18.0, 15.0] } else { &[26.0, 21.0, 17.0] };
                shrink_text(&p, pos2(x, r.center().y + 11.0), &self.rack.session.snapshots[nk].name, sizes, gr.left() - 12.0 - x, ink);
            }
            None => {
                p.rect_filled(r, 8.0, hex(0x26282B));
                p.rect_stroke(r, 8.0, Stroke::new(1.0, hex(0x3A3D42)), egui::StrokeKind::Inside);
                let t = if n == 0 { "PAS ENCORE DE SCÈNE" } else { "DERNIÈRE SCÈNE" };
                p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, t, caps(13.0), ua::SOFT);
                p.text(r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "GO", go, hex(0x4A4D52));
            }
        }
        let resp = resp.hint(match next {
            Some(nk) => format!("Rappelle la scène {} « {} » (Espace ou Page suivante)", nk + 1, self.rack.session.snapshots[nk].name),
            None if n == 0 => "Pas encore de scène : crée-les dans la page Scènes".to_string(),
            None => "Dernière scène atteinte".to_string(),
        });
        if !self.learn_spot(&resp, Target::Next, actions) && resp.clicked() {
            actions.push(Action::Run(Target::Next));
        }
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

/// Puits d'un sélecteur posé sur l'argent.
fn select_well(p: &Painter, r: Rect, resp: &egui::Response) {
    ua::well(p, r, true);
    if resp.is_pointer_button_down_on() {
        p.rect_filled(r, 3.0, hex(0x2B2D31));
    } else if resp.hovered() {
        p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
    }
    ua::caret(p, r.right_center() - vec2(10.0, 0.0), ua::SCALE_INK);
}

/// Texte à la plus grande des tailles proposées qui tient dans `w` ; coupé à la plus petite.
fn shrink_text(p: &Painter, at: egui::Pos2, text: &str, sizes: &[f32], w: f32, ink: Color32) {
    let wide = |s: f32| p.layout_no_wrap(text.to_string(), FontId::new(s, strong()), ink).size().x;
    let size = sizes.iter().copied().find(|s| wide(*s) <= w).or(sizes.last().copied()).unwrap_or(13.0);
    let f = FontId::new(size, strong());
    p.text(at, Align2::LEFT_CENTER, fit(p, text, &f, w), f, ink);
}

/// Case de la bande d'état : l'étiquette (vide quand tout va bien), la charge et le retard.
fn state_cell(p: &Painter, r: Rect, tag: Option<Tag>, cpu: &str, late: &str) {
    if let Some(tag) = tag {
        let tr = Rect::from_min_size(r.min + vec2(6.0, 8.0), vec2(r.width() - 13.0, 24.0));
        let (t, fill, edge, ink) = tag.look();
        p.rect_filled(tr, 3.0, fill);
        if let Some(c) = edge {
            p.rect_stroke(tr, 3.0, Stroke::new(2.0, c), egui::StrokeKind::Inside);
        }
        p.text(tr.center(), Align2::CENTER_CENTER, t, caps(13.0), ink);
    }
    let y = r.top() + 46.0;
    let f = FontId::new(13.0, strong());
    let kr = p.text(pos2(r.left() + 8.0, y), Align2::LEFT_CENTER, "CPU", plain(13.0), ua::SOFT);
    p.text(pos2(kr.right() + 4.0, y), Align2::LEFT_CENTER, cpu, f.clone(), ua::INK_D);
    p.text(pos2(r.right() - 9.0, y), Align2::RIGHT_CENTER, late, f, ua::INK_D);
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

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; 4] = [true; 4];

    /// Hauteur des tranches : la fenêtre, moins la barre de titre, la bande d'état, la ligne de
    /// défilement et la barre d'infos.
    fn strips(window_h: f32) -> f32 {
        window_h - TITLE_H - BAND_H - SB_H - INFO_H
    }

    #[test]
    fn parts_fold_in_the_drawn_order() {
        let f = |h: f32| fold(strips(h), ALL, None, 2);
        let seen = |l: Layout| (l.trim, l.rows, l.sends, l.compact);
        assert_eq!(seen(f(1080.0)), (true, 6, true, false));
        assert_eq!(seen(f(1000.0)), (true, 6, true, false));
        assert_eq!(seen(f(900.0)), (true, 5, true, false));
        assert_eq!(seen(f(800.0)), (true, 5, false, false));
        assert_eq!(seen(f(768.0)), (true, 4, false, false));
        assert_eq!(seen(f(720.0)), (false, 4, false, false));
        assert_eq!(seen(f(640.0)), (false, 3, false, true));
        // La plus petite fenêtre, avec le bandeau de panne : la chaîne se replie aussi.
        assert_eq!(seen(f(640.0 - FAULT_H)), (false, 0, false, true));
    }

    #[test]
    fn strips_always_fill_their_height_and_keep_a_usable_fader() {
        for show in (0..16).map(|b| [b & 1 > 0, b & 2 > 0, b & 4 > 0, b & 8 > 0]) {
            for first in [None, Some(TRIM), Some(CHAIN), Some(SENDS)] {
                for most in [1, 2, 4, 8] {
                    for h in 380..1900 {
                        let l = fold(h as f32, show, first, most);
                        assert!(l.fixed() + l.fh <= h as f32 + 0.01, "{h} {show:?} {first:?} {most} : {l:?} déborde");
                        assert_eq!(l.fader, show[FADER]);
                        assert!(!l.fader || l.fh >= MIN_FADER, "{h} {show:?} {first:?} : {l:?}");
                        assert!((show[TRIM] || !l.trim) && (show[CHAIN] || l.rows == 0) && (show[SENDS] || !l.sends), "rien n'apparaît sans être demandé");
                    }
                }
            }
        }
    }

    #[test]
    fn the_part_just_opened_stays_open() {
        for h in [640.0, 720.0, 768.0, 800.0] {
            assert!(fold(strips(h), ALL, Some(SENDS), 2).sends, "départs à {h}");
            assert!(fold(strips(h), ALL, Some(TRIM), 2).trim, "trim à {h}");
            assert!(fold(strips(h), ALL, Some(CHAIN), 2).rows > 0, "chaîne à {h}");
        }
    }

    #[test]
    fn only_whole_racks_are_shown() {
        let av = |w: f32, outs: f32| w - NAV_W - MASTER_W - outs * OUT_W;
        let f = fit_strips(av(1600.0, 2.0), 8);
        assert_eq!((f.w, f.seen, f.all), (142.0, 7, false));
        let f = fit_strips(av(1280.0, 2.0), 8);
        assert_eq!((f.w, f.seen, f.all), (134.0, 5, false));
        let f = fit_strips(av(1920.0, 2.0), 8);
        assert_eq!((f.seen, f.all), (8, true));
        for n in 1..40 {
            for a in 140..2600 {
                let f = fit_strips(a as f32, n);
                assert!((STRIP_MIN..=STRIP_MAX).contains(&f.w), "{a} {n} {f:?}");
                let used = f.w * f.seen as f32 + if f.all { ADD_W } else { 0.0 };
                assert!(used <= a as f32 && f.seen >= 1, "{a} {n} {f:?}");
                assert!(f.all || f.seen <= n, "{a} {n} {f:?}");
            }
        }
    }

    #[test]
    fn the_master_never_overlaps_its_fader() {
        for show in [ALL, [false, true, false, true], [true, true, true, false]] {
            for scene in [true, false] {
                for h in 424..1900 {
                    let h = h as f32;
                    let l = fold(h, show, None, 2);
                    let m = fit_master(h, &l, scene);
                    let top = m.head() + 3.0 * m.gap() + m.row_h() + m.cut_h() + if scene { m.scene_h + m.go_h + 2.0 * m.gap() } else { 0.0 };
                    assert!(top + m.gap() + m.fh + l.below_fader() <= h + m.gap() + 0.01, "{h} {show:?} {scene} {l:?} {m:?}");
                    assert!(!scene || (m.scene_h >= 60.0 && m.go_h >= 56.0), "{h} {m:?}");
                }
            }
        }
    }

    #[test]
    fn the_menu_fits_every_window() {
        let fits = |menu: Menu, h: f32, racks: usize| NAV_FITS.iter().any(|z| z.need(menu, racks) <= h - TITLE_H - INFO_H);
        assert!(NAV_FITS[0].need(Menu::Console, 8) <= 900.0 - 70.0, "aéré dès 900 px");
        for racks in [1, 8, 16, 24, 32] {
            assert!(fits(Menu::Console, 640.0, racks), "640 px, {racks} racks");
            assert!(fits(Menu::Rack, 640.0 - FAULT_H, racks), "page Rack, 640 px avec une panne, {racks} racks");
            assert!(NAV_FITS[1].need(Menu::Settings, racks) <= 640.0 - FAULT_H - TITLE_H - INFO_H, "page Réglages, à peine resserré");
            assert!(NAV_FITS[1].need(Menu::Routing, racks) <= 640.0 - FAULT_H - TITLE_H - INFO_H, "page Routing, à peine resserré");
            assert!(NAV_FITS[1].need(Menu::Scenes, racks) <= 640.0 - FAULT_H - TITLE_H - INFO_H, "page Scènes, à peine resserré");
        }
        assert!(fits(Menu::Console, 640.0 - FAULT_H, 16), "640 px avec une panne");
        assert_eq!(NAV_FITS[0].need(Menu::Rack, 8), NAV_FITS[0].need(Menu::Rack, 32), "pas de banques sur la page Rack");
    }

    #[test]
    fn one_tag_says_why_a_rack_is_silent() {
        assert_eq!(rack_tag(true, false, false, false, false), None, "tout va bien : rien");
        assert_eq!(rack_tag(true, false, true, true, false), Some(Tag::Solo));
        assert_eq!(rack_tag(true, false, false, true, false), Some(Tag::BySolo));
        assert_eq!(rack_tag(true, true, false, true, false), Some(Tag::Muted));
        assert_eq!(rack_tag(false, false, false, false, false), Some(Tag::Bypass));
        // Éteint, le son passe : ce qui le coupe compte plus.
        assert_eq!(rack_tag(false, true, false, false, false), Some(Tag::Muted));
        assert_eq!(rack_tag(false, false, false, true, false), Some(Tag::BySolo));
        assert_eq!(rack_tag(true, false, false, false, true), Some(Tag::Clip));
    }
}
