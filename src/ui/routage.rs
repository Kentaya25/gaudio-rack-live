//! Page Routing : deux vues du même réglage, choisies dans le menu de gauche.
//! Grille : une ligne par rack, une case par entrée (une seule) et par sortie (une ou plusieurs).
//! Câbles : on tire un câble d'une entrée de la carte vers un rack, puis du rack vers une sortie ;
//! on clique un câble pour le choisir : son niveau, son retard et RETIRER sont au pied des câbles.
//! En bas : aligner les sorties, la sortie Windows (`micros.rs`).

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, UiBuilder};

use super::baie::{draw_look, look_w, regular, SEC_INK};
use super::console::{rack_tag, Menu, Tag, LIT_INK, NAV_W};
use super::micros::n_extra;
use super::racks::{fit, ms};
use super::ua::{self, caps, hex, Course, Label};
use super::{Action, App};
use crate::rack::{pair_label, Gain};
use crate::session::{toggle_out, OutPair};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{self, Hint};

/// Un point de branchement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Port {
    /// Sortie d'une entrée de la carte (canal gauche, canal droit).
    Input(usize, usize),
    /// Entrée du rack `k`.
    RackIn(usize),
    /// Sortie du rack `k`.
    RackOut(usize),
    /// Une sortie (carte ou sortie Windows).
    Output(OutPair),
}

/// Un câble : entrée → rack, ou rack → sortie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Cable {
    In(usize),
    Out(usize, OutPair),
}

/// Ce qu'un glisser-déposer de `a` vers `b` branche, s'il branche quelque chose.
fn link(a: Port, b: Port) -> Option<(usize, Option<(usize, usize)>, Option<OutPair>)> {
    match (a, b) {
        (Port::Input(l, r), Port::RackIn(k)) | (Port::RackIn(k), Port::Input(l, r)) => Some((k, Some((l, r)), None)),
        (Port::RackOut(k), Port::Output(o)) | (Port::Output(o), Port::RackOut(k)) => Some((k, None, Some(o))),
        _ => None,
    }
}

fn bezier(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    let dx = (b.x - a.x).abs() * 0.5;
    let (c1, c2) = (pos2(a.x + dx, a.y), pos2(b.x - dx, b.y));
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    pos2(w[0] * a.x + w[1] * c1.x + w[2] * c2.x + w[3] * b.x, w[0] * a.y + w[1] * c1.y + w[2] * c2.y + w[3] * b.y)
}

fn cable_points(a: Pos2, b: Pos2) -> Vec<Pos2> {
    (0..=40).map(|i| bezier(a, b, i as f32 / 40.0)).collect()
}

fn near(points: &[Pos2], p: Pos2, tol: f32) -> bool {
    points.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_sq().max(1e-3)).clamp(0.0, 1.0);
        (a + ab * t).distance(p) < tol
    })
}

fn input_label(l: usize, r: usize) -> (String, &'static str) {
    if l == crate::session::NO_INPUT || r == crate::session::NO_INPUT {
        ("—".to_string(), "aucune")
    } else if l == r {
        (format!("{}", l + 1), "mono")
    } else {
        (format!("{}-{}", l + 1, r + 1), "stéréo")
    }
}

/// Hauteur voulue d'une carte qui ne sert à aucun rack : la mettre à la suite.
const UNUSED: f32 = 1.0e9;

/// Place des cartes d'une colonne : au plus près de la hauteur voulue, sans chevauchement, et sans
/// dépasser `bottom` tant qu'il reste de la place au-dessus.
fn spread(wanted: &mut [(f32, usize)], top: f32, bottom: f32, step: f32) -> Vec<f32> {
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut ys = vec![0.0; wanted.len()];
    let mut next = top;
    for (y, i) in wanted.iter() {
        // Sans rack branché : à la suite des autres.
        let y = if *y >= UNUSED { next } else { y.max(next) };
        ys[*i] = y;
        next = y + step;
    }
    // Trop bas : on remonte ce qu'il faut, sans jamais passer au-dessus du haut.
    let mut low = bottom.max(top + wanted.len().saturating_sub(1) as f32 * step);
    for (_, i) in wanted.iter().rev() {
        ys[*i] = ys[*i].min(low);
        low = ys[*i] - step;
    }
    ys
}

// ---------------------------------------------------------------------------
// Ce qui tient dans la fenêtre
// ---------------------------------------------------------------------------

/// Marge entre le panneau et ce qu'il contient.
const GRID_PAD: f32 = 8.0;
/// Écart entre les entrées et les sorties.
const MID_GAP: f32 = 24.0;
/// Entre deux lignes de la grille.
const ROW_GAP: f32 = 4.0;
/// Câbles : titres des colonnes, et le pied (câble choisi, autre entrée, autre sortie).
const BAY_HEAD: f32 = 28.0;
const BAR_BIG: f32 = 56.0;
const BAR_SMALL: f32 = 42.0;

/// Mesures de la page : la grille ou les câbles, puis la bande du bas.
#[derive(Clone, Copy, Debug)]
struct Fit {
    small: bool,
    pad: f32,
    gap: f32,
    main: f32,
    panels: f32,
}

impl Fit {
    /// `w`, `h` : la page ; `window` : la hauteur de la fenêtre, qui choisit la taille des textes ;
    /// `micros` : les sorties Windows installées, une ligne chacune dans la bande du bas.
    fn of(w: f32, h: f32, window: f32, micros: usize) -> Self {
        let small = w < 1400.0 || window < 860.0;
        let (pad, gap) = if small { (10.0, 8.0) } else { (14.0, 12.0) };
        let panels = if small { 92.0 } else { 122.0 } + n_extra(micros);
        Fit { small, pad, gap, main: h - 2.0 * pad - gap - panels, panels }
    }
    fn or(&self, big: f32, small: f32) -> f32 {
        if self.small { small } else { big }
    }
}

/// Mesures de la grille.
#[derive(Clone, Copy, Debug)]
struct GridFit {
    head: f32,
    /// D'une ligne à la suivante.
    row: f32,
    name: f32,
    in_w: f32,
    out_w: f32,
    /// Colonne du bouton « + », au bout des entrées et au bout des sorties.
    add: f32,
    /// Largeur totale : plus que la place, la grille défile de côté.
    width: f32,
}

/// Titre d'une colonne d'entrée.
fn in_title(num: &str, w: f32) -> String {
    if w < 74.0 { num.to_string() } else { format!("Entrée {num}") }
}

fn grid_fit(room: egui::Vec2, n: usize, ins: usize, outs: usize, small: bool) -> GridFit {
    const IN: f32 = 104.0;
    const OUT: f32 = 132.0;
    let head = if small { 62.0 } else { 86.0 };
    let row = ((room.y - head) / n.max(1) as f32).floor().clamp(38.0, 72.0);
    let least = if small { 230.0 } else { 280.0 };
    let cols = (ins as f32 * IN + outs as f32 * OUT).max(1.0);
    // Les boutons s'écrivent en entier quand les colonnes ont déjà leur largeur.
    let add = if room.x - least - MID_GAP - cols >= 2.0 * 100.0 { 100.0 } else { 44.0 };
    let s = ((room.x - least - MID_GAP - 2.0 * add) / cols).clamp(0.76, 1.3);
    let (mut in_w, out_w) = (IN * s, OUT * s);
    let mut least = least;
    // Trop juste : les entrées se serrent d'abord, pour que les sorties restent à l'écran.
    let rest = |in_w: f32| room.x - ins as f32 * in_w - outs as f32 * out_w - MID_GAP - 2.0 * add;
    if rest(in_w) < least {
        least = least.min(212.0);
        in_w = ((rest(0.0) - least) / ins.max(1) as f32).clamp(58.0, in_w);
    }
    let name = rest(in_w).clamp(least, 420.0);
    GridFit { head, row, name, in_w, out_w, add, width: name + ins as f32 * in_w + outs as f32 * out_w + MID_GAP + 2.0 * add }
}

/// Mesures des câbles : hauteur des cartes et pas de chaque colonne.
#[derive(Clone, Copy, Debug)]
struct BayFit {
    rack: (f32, f32),
    input: (f32, f32),
    output: (f32, f32),
}

/// Colonnes des câbles : début et largeur.
#[derive(Clone, Copy, Debug)]
struct Columns {
    input: (f32, f32),
    rack: (f32, f32),
    output: (f32, f32),
}

impl Columns {
    fn of(w: f32) -> Self {
        let in_w = (w * 0.171).clamp(180.0, 260.0);
        let rack_w = (w * 0.262).clamp(270.0, 400.0);
        let out_w = (w * 0.225).clamp(236.0, 340.0);
        let x_out = w - 6.0 - out_w;
        let x_rack = 6.0 + in_w + ((x_out - 6.0 - in_w - rack_w) * 0.5).max(40.0);
        Columns { input: (6.0, in_w), rack: (x_rack, rack_w), output: (x_out, out_w) }
    }
}

fn bay_fit(room: f32, n: usize, ins: usize, outs: usize) -> BayFit {
    let share = |count: usize, least: f32, most: f32, gap: f32, tallest: f32| {
        let step = (room / count.max(1) as f32).floor().clamp(least, most);
        ((step - gap).min(tallest), step)
    };
    // Huit racks tiennent toujours ; au-delà, la baie défile.
    let (_, step) = share(n, 38.0, 96.0, 4.0, 72.0);
    BayFit { rack: ((step - 4.0 - ((step - 38.0) * 0.35).min(10.0)).min(72.0), step), input: share(ins, 38.0, 96.0, (room / ins.max(1) as f32 * 0.12).clamp(6.0, 12.0), 66.0), output: share(outs, 48.0, 136.0, 12.0, 112.0) }
}

/// Phrases des panneaux du bas.
pub(super) const SOFT: Color32 = ua::SCALE_INK;

/// Paragraphe aéré (interligne 1,5), coupé à la largeur donnée.
pub(super) fn para(p: &Painter, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), regular(size), color, width);
    job.sections[0].format.line_height = Some((size * 1.5).round());
    p.layout_job(job)
}

/// Case de la grille : allumée (cyan, magenta) ou éteinte.
fn cell(p: &Painter, r: Rect, lit: Option<Color32>, hot: bool) {
    match lit {
        Some(c) => {
            p.rect_filled(r.expand(3.0), 6.0, c.gamma_multiply(0.18));
            let top = if hot { ua::lerp(c, Color32::WHITE, 0.18) } else { c };
            ua::vgrad_rounded(p, r, top, ua::lerp(c, Color32::BLACK, 0.1));
            p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_black_alpha(150)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(100)));
        }
        None => {
            // En creux : une place libre, pas un bouton de plus.
            p.rect_filled(r, 4.0, if hot { ua::EDGE } else { ua::DARK });
            p.rect_stroke(r, 4.0, Stroke::new(1.0, if hot { ua::SILVER } else { ua::SEC_FADE }), egui::StrokeKind::Inside);
        }
    }
}

/// Magenta des sorties, assez clair pour que l'encre noire s'y lise (5 pour 1).
const OUT_LIT: Color32 = hex(0xF24FAE);

/// Carte en argent d'un rack, coins arrondis et ombre.
fn silver_card(p: &Painter, r: Rect) {
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(120));
    p.rect_filled(r, 5.0, ua::SILVER_LOW);
    let face = r.shrink2(vec2(4.0, 0.0));
    ua::hgrad(p, face, &[(0.0, ua::SILVER), (0.06, ua::SILVER_HI), (0.5, ua::SILVER), (0.94, ua::SILVER_HI), (1.0, hex(0xB4B7BC))]);
    let mut y = r.top() + 1.0;
    while y < r.bottom() {
        p.line_segment([pos2(face.left(), y), pos2(face.right(), y)], Stroke::new(1.0, Color32::from_white_alpha(9)));
        y += 3.0;
    }
    p.rect_stroke(r, 5.0, Stroke::new(1.0, Color32::from_black_alpha(90)), egui::StrokeKind::Inside);
}

/// Un câble : ombre, gaine de couleur, reflet ; en pointillés quand rien n'y passe.
fn draw_cable(p: &Painter, pts: &[Pos2], c: Color32, live: bool, halo: u8) {
    if halo > 0 {
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(12.0, Color32::from_white_alpha(halo))));
    }
    if live {
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(5.0, c)));
        let hi: Vec<Pos2> = pts.iter().map(|q| *q - vec2(0.0, 1.2)).collect();
        p.add(egui::Shape::line(hi, Stroke::new(1.2, Color32::from_white_alpha(80))));
    } else {
        p.add(egui::Shape::dashed_line(pts, Stroke::new(3.0, c.gamma_multiply(0.55)), 7.0, 6.0));
    }
}

/// Case à cocher sur fond sombre (puits vide ou coché).
pub(super) fn tick_box(p: &Painter, r: Rect, on: bool, hot: bool) {
    ua::well(p, r, false);
    if hot {
        p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
    }
    if on {
        let s = r.width() / 14.0;
        let a = r.left_top() + vec2(3.0, 7.5) * s;
        let b = r.left_top() + vec2(6.0, 10.5) * s;
        let c = r.left_top() + vec2(11.0, 3.5) * s;
        p.line_segment([a, b], Stroke::new(2.0, ua::LCD));
        p.line_segment([b, c], Stroke::new(2.0, ua::LCD));
    }
}

impl App {
    pub(super) fn routing(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let z = Fit::of(area.width(), area.height(), ui.ctx().content_rect().height(), self.rack.micros.len());
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Routing);
        let body = Rect::from_min_max(pos2(nav.right(), area.top()), area.max).shrink(z.pad);
        let main = Rect::from_min_size(body.min, vec2(body.width(), z.main));
        if self.rack.session.routing_cables {
            self.rt_bay(ui, main, &z, actions);
        } else {
            self.rt_grid(ui, main, &z, actions);
        }
        // La sortie Windows a plus à dire que l'alignement.
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - z.panels), body.max);
        let (left, right) = foot.split_left_right_at_x(foot.left() + (foot.width() * 0.38).round());
        self.rt_align_panel(ui, left.with_max_x(left.right() - z.gap / 2.0), &z, actions);
        self.micro_panel(ui, right.with_min_x(right.left() + z.gap / 2.0), actions);
        let ctx = ui.ctx().clone();
        self.micro_dialogs(&ctx, actions);
    }

    /// Grille (0) ou câbles (1), depuis le menu de gauche.
    pub(super) fn routing_view(&mut self, i: usize) {
        self.rack.session.routing_cables = i == 1;
        self.rack.mark_dirty();
        self.route_drag = None;
        self.route_hold = None;
    }

    /// Plaque d'argent d'un rack : sa couleur, son nom, son état avec les mots de la Console, puis
    /// `info` et son niveau, jusqu'à `right`. Sur une seule ligne quand la place manque.
    fn rt_plate(&self, p: &Painter, r: Rect, k: usize, info: &str, right: f32) {
        let cfg = &self.rack.session.racks[k];
        silver_card(p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(10.0, r.height())), CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, rack_color(cfg.color));
        let tag = self.rt_tag(k);
        let two = r.height() >= 46.0;
        let x = r.left() + 20.0;
        let y = if two { r.center().y - 10.0 } else { r.top() + r.height() * 0.40 };
        let mut end = right;
        if let Some(t) = tag {
            let l = t.look();
            let w = look_w(p, l, 13.0, 7.0);
            draw_look(p, Rect::from_center_size(pos2(right - w / 2.0, y), vec2(w, 19.0)), l, 13.0);
            end = right - w - 8.0;
        }
        let nf = FontId::new(17.0, strong());
        p.text(pos2(x, y), Align2::LEFT_CENTER, fit(p, &cfg.name, &nf, end - x), nf, ua::INK);
        let live = self.rack.engine.running.is_some() && !matches!(tag, Some(Tag::Muted | Tag::BySolo));
        let level = self.rack_meters.get(&cfg.id).filter(|_| live).map_or(widgets::NO_LEVEL, |s| widgets::loudest(s[2].bar(), s[3].bar()));
        let bar = |x0: f32, y: f32, h: f32| {
            if right - x0 >= 50.0 {
                ua::hmeter(p, Rect::from_min_max(pos2(x0, y - h / 2.0), pos2(right, y + h / 2.0)), &[level], true);
            }
        };
        if two {
            let y2 = r.center().y + 12.0;
            let f = regular(13.0);
            let t = p.text(pos2(x, y2), Align2::LEFT_CENTER, fit(p, info, &f, right - x), f, ua::INK_S2);
            bar(t.right() + 10.0, y2, 9.0);
        } else {
            bar(x, r.top() + r.height() * 0.84, 7.0);
        }
    }

    fn rt_tag(&self, k: usize) -> Option<Tag> {
        let racks = &self.rack.session.racks;
        let c = &racks[k];
        let clip = self.rack.engine.running.is_some() && self.rack_meters.get(&c.id).is_some_and(|s| s[2].clip || s[3].clip);
        rack_tag(c.on, c.mute, c.solo, racks.iter().any(|r| r.solo), clip)
    }

    /// Niveau reçu sur une entrée de la carte.
    fn rt_in_level(&self, l: usize, r: usize) -> (f32, f32) {
        let at = |c: usize| self.card_in.get(c).map_or(widgets::NO_LEVEL, |m| m.bar());
        widgets::loudest(at(l), at(r))
    }

    fn rt_out_level(&self, o: &OutPair) -> (f32, f32) {
        let live = self.rack.engine.running.is_some();
        self.out_meters.get(&(o.l, o.r)).filter(|_| live).map_or(widgets::NO_LEVEL, |m| widgets::loudest(m[0].bar(), m[1].bar()))
    }

    /// Entrées et sorties à montrer : celles qui servent, celles qu'on vient d'ajouter, ou toutes.
    fn route_nodes(&self, all: bool) -> (Vec<(usize, usize)>, Vec<OutPair>) {
        let (n_in, n_out) = self.channel_counts();
        let racks = &self.rack.session.racks;
        let mut ins: Vec<(usize, usize)> = Vec::new();
        for r in racks {
            if r.has_input() && !ins.contains(&(r.in_l, r.in_r)) {
                ins.push((r.in_l, r.in_r));
            }
        }
        for i in &self.route_extra_in {
            if !ins.contains(i) {
                ins.push(*i);
            }
        }
        let mut outs: Vec<OutPair> = Vec::new();
        if all {
            for j in 0..n_in {
                if !ins.contains(&(j, j)) && !ins.iter().any(|(l, r)| *l == j || *r == j) {
                    ins.push((j, j));
                }
            }
        }
        for r in racks {
            for o in &r.outs {
                if !outs.contains(o) {
                    outs.push(*o);
                }
            }
        }
        for o in &self.route_extra_out {
            if !outs.contains(o) {
                outs.push(*o);
            }
        }
        if all {
            // Les canaux qui ne servent pas : par paire, ou seuls si leur voisin est montré en mono.
            for j in 0..n_out.div_ceil(2) {
                let pair = OutPair { l: 2 * j, r: (2 * j + 1).min(n_out - 1) };
                if !outs.iter().any(|o| o.overlaps(&pair)) {
                    outs.push(pair);
                    continue;
                }
                for c in [OutPair::mono(pair.l), OutPair::mono(pair.r)] {
                    if !outs.iter().any(|o| o.overlaps(&c)) {
                        outs.push(c);
                    }
                }
            }
        }
        for m in &self.rack.micros {
            let o = OutPair::micro(m.info.place);
            if !outs.contains(&o) {
                outs.push(o);
            }
        }
        if outs.is_empty() {
            outs.push(OutPair { l: 0, r: 1.min(n_out.max(1) - 1) });
        }
        // Les sorties de la carte d'abord, dans l'ordre des canaux ; les sorties Windows ensuite.
        outs.sort_by_key(|o| (o.micro_place().is_some(), o.l, o.r));
        (ins, outs)
    }

    /// Montrer une autre entrée de la carte (menu du bouton « + Autre entrée »).
    fn rt_add_input(&mut self, resp: &egui::Response, ins: &[(usize, usize)]) {
        let (n_in, _) = self.channel_counts();
        let mut rows: Vec<((usize, usize), String, &'static str)> = Vec::new();
        for c in 0..n_in.max(2) {
            if !ins.contains(&(c, c)) {
                rows.push(((c, c), format!("Entrée {}", c + 1), "mono"));
            }
        }
        for j in 0..n_in.max(2) / 2 {
            let io = (2 * j, 2 * j + 1);
            if !ins.contains(&io) {
                rows.push((io, format!("Entrée {}", pair_label(io.0, io.1)), "stéréo"));
            }
        }
        egui::Popup::menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(260.0);
            ui.label(RichText::new("MONTRER UNE AUTRE ENTRÉE").font(caps(13.0)).color(SEC_INK));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for (io, name, kind) in rows {
                    if menu_row(ui, &name, kind) {
                        self.route_extra_in.push(io);
                        ui.close();
                    }
                }
            });
        });
    }

    /// Montrer une autre sortie de la carte (menu du bouton « + Autre sortie »).
    fn rt_add_output(&mut self, resp: &egui::Response, outs: &[OutPair]) {
        egui::Popup::menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let clicked = self.out_picker(
                ui,
                "MONTRER UNE SORTIE",
                &[],
                false,
                &|o| (outs.contains(o), outs.contains(o).then_some("Cette sortie est déjà montrée")),
                &|o, _| format!("Clic : montrer {}, en {}", self.out_name(o), if o.is_mono() { "mono" } else { "stéréo" }),
            );
            if let Some(o) = clicked {
                self.route_extra_out.push(o);
                ui.close();
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Sortie Windows : panneau en bas à droite").font(regular(13.0)).color(SEC_INK));
        });
    }

    // -----------------------------------------------------------------------
    // Vue Grille
    // -----------------------------------------------------------------------
    fn rt_grid(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let (mut ins, outs) = self.route_nodes(self.route_all);
        ins.sort_unstable();
        let n = self.rack.session.racks.len().min(self.rack.chains.len());
        if n == 0 {
            p.text(r.center(), Align2::CENTER_CENTER, "Aucun rack : crée-le dans la page Rack", regular(15.0), ua::INK_D2);
            return;
        }
        let inner = r.shrink(GRID_PAD);
        let g = grid_fit(inner.size(), n, ins.len(), outs.len(), z.small);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), g.head));
        let body = Rect::from_min_max(pos2(inner.left(), head.bottom()), inner.max);

        // Colonne sous la souris : éclairée de haut en bas, pour suivre une case jusqu'à son titre.
        let dx = self.route_dx;
        let x_in = inner.left() + g.name - dx;
        let x_out = x_in + ins.len() as f32 * g.in_w + g.add + MID_GAP;
        let left_edge = inner.left() + g.name;
        let hover = ui.ctx().pointer_hover_pos().filter(|m| inner.contains(*m) && m.x > left_edge && ui.ctx().layer_id_at(*m) == Some(ui.layer_id()));
        let column = |m: Pos2| -> Option<Rect> {
            let (x0, w, n) = if m.x < x_out - MID_GAP - g.add { (x_in, g.in_w, ins.len()) } else { (x_out, g.out_w, outs.len()) };
            let i = ((m.x - x0) / w).floor();
            (i >= 0.0 && (i as usize) < n).then(|| Rect::from_min_max(pos2(x0 + i * w, inner.top()), pos2(x0 + (i + 1.0) * w, inner.bottom())))
        };
        let clip = p.with_clip_rect(Rect::from_min_max(pos2(left_edge, inner.top()), inner.max));
        if let Some(c) = hover.and_then(column) {
            clip.rect_filled(c.shrink2(vec2(2.0, 0.0)), 4.0, Color32::from_white_alpha(14));
        }

        let out = ui
            .scope_builder(UiBuilder::new().max_rect(body), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
                let mut list = egui::ScrollArea::both().id_salt("rt_grid").auto_shrink([false, false]).scroll_bar_visibility(hidden);
                if let Some(x) = ui.data_mut(|d| d.remove_temp::<f32>(egui::Id::unique("rt_side_to"))) {
                    list = list.horizontal_scroll_offset(x);
                }
                list.show(ui, |ui| {
                    let (cr, _) = ui.allocate_exact_size(vec2(g.width, n as f32 * g.row), Sense::hover());
                    for k in 0..n {
                        let row = Rect::from_min_size(pos2(cr.left(), cr.top() + k as f32 * g.row), vec2(g.width, g.row - ROW_GAP));
                        if ui.is_rect_visible(row) {
                            self.rt_grid_row(ui, row, k, &ins, &outs, &g, body.left(), hover, actions);
                        }
                    }
                })
            })
            .inner;
        let off = out.state.clamped_offset();
        self.route_dx = off.x;
        ua::scroll_mark(&p, Rect::from_min_max(pos2(r.right() - 6.0, body.top()), pos2(r.right() - 3.0, body.bottom())), off.y, body.height(), n as f32 * g.row);
        if g.width > body.width() + 0.5 {
            // Barre de côté, au pied des cases : à attraper, ou Maj + molette.
            let track = Rect::from_min_max(pos2(left_edge, r.bottom() - 7.0), pos2(body.right(), r.bottom() - 2.0));
            let (view, all) = (body.width() - g.name, g.width - g.name);
            let w = track.width() * view / all;
            let most = all - view;
            let resp = ui.interact(track.expand2(vec2(0.0, 3.0)), egui::Id::unique("rt_side"), Sense::drag());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, "Défiler vers les autres sorties"));
            if resp.dragged() {
                let to = (off.x + resp.drag_delta().x * most / (track.width() - w).max(1.0)).clamp(0.0, most);
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("rt_side_to"), to));
            }
            let x = track.left() + (track.width() - w) * (off.x / most).clamp(0.0, 1.0);
            let hot = resp.hovered() || resp.dragged();
            p.rect_filled(track, 2.5, ua::DARK);
            p.rect_filled(Rect::from_min_size(pos2(x, track.top()), vec2(w, 5.0)), 2.5, if hot { ua::LCD } else { ua::INK_D3 });
            resp.hint("Glisser : voir les autres colonnes (ou Maj + molette)");
        }
        self.rt_grid_head(ui, head, &g, z, &ins, &outs, (x_in, x_out));
    }

    /// Titres des colonnes, avec ce qui arrive sur chaque entrée et ce qui part de chaque sortie.
    #[allow(clippy::too_many_arguments)]
    fn rt_grid_head(&mut self, ui: &mut egui::Ui, head: Rect, g: &GridFit, z: &Fit, ins: &[(usize, usize)], outs: &[OutPair], (x_in, x_out): (f32, f32)) {
        let running = self.rack.engine.running.is_some();
        let (n_in, n_out) = self.channel_counts();
        let p = ui.painter().clone();
        p.text(pos2(head.left() + 4.0, head.top() + 10.0), Align2::LEFT_CENTER, format!("RACKS  {}", self.rack.chains.len()), caps(13.0), ua::SOFT);
        if !z.small {
            p.text(pos2(head.left() + 4.0, head.top() + 32.0), Align2::LEFT_CENTER, "Clic sur une case : brancher, débrancher", regular(13.0), ua::SOFT);
            p.text(pos2(head.left() + 4.0, head.top() + 50.0), Align2::LEFT_CENTER, "Glisser sur une sortie : son niveau", regular(13.0), ua::SOFT);
        } else {
            p.text(pos2(head.left() + 4.0, head.top() + 30.0), Align2::LEFT_CENTER, "Clic : brancher · glisser : niveau", regular(13.0), ua::SOFT);
        }
        let zone = Rect::from_min_max(pos2(head.left() + g.name, head.top()), head.max);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(zone).id_salt("rt_head"));
        ui.set_clip_rect(zone.intersect(ui.clip_rect()));
        let p = ui.painter().clone();
        let (y1, y2, ym) = (head.top() + 10.0, head.top() + z.or(32.0, 30.0), head.top() + z.or(70.0, 47.0));
        let tf = caps(13.0);
        let bar = |x: f32, w: f32, level: (f32, f32)| {
            let w = (w - 16.0).min(96.0);
            ua::hmeter(&p, Rect::from_center_size(pos2(x, ym), vec2(w, 9.0)), &[level], false);
        };
        let nf = FontId::new(15.0, strong());
        let in_all = ins.len() as f32 * g.in_w + g.add;
        p.text(pos2(x_in + 6.0, y1), Align2::LEFT_CENTER, fit(&p, "ENTRÉE · UNE SEULE", &tf, in_all - 8.0), tf.clone(), ua::CYAN);
        for (i, (l, rr)) in ins.iter().enumerate() {
            let (num, kind) = input_label(*l, *rr);
            let absent = running && (*l).max(*rr) >= n_in;
            let cx = x_in + (i as f32 + 0.5) * g.in_w;
            let name = fit(&p, &in_title(&num, g.in_w), &nf, g.in_w - 4.0);
            let t = p.text(pos2(cx, y2), Align2::CENTER_CENTER, name, nf.clone(), if absent { ua::RED_INK } else { ua::INK_D });
            // Pas la place d'écrire « absente » : le nom est barré.
            if z.small && absent {
                p.line_segment([t.left_center(), t.right_center()], Stroke::new(1.5, ua::RED_INK));
            }
            if !z.small {
                let (t, c) = if absent { ("absente", ua::RED_INK) } else { (kind, ua::SOFT) };
                p.text(pos2(cx, head.top() + 50.0), Align2::CENTER_CENTER, t, regular(13.0), c);
            }
            bar(cx, g.in_w, self.rt_in_level(*l, *rr));
            let tip = if absent { format!("Entrée {num} : absente de la carte son") } else { format!("Entrée {num} de la carte ({kind}), et ce qui y arrive") };
            ui.interact(Rect::from_x_y_ranges(cx - g.in_w / 2.0..=cx + g.in_w / 2.0, y2 - 10.0..=head.bottom()), egui::Id::unique(("rt_ghin", *l, *rr)), Sense::hover()).hint(tip);
        }
        p.text(pos2(x_out + 6.0, y1), Align2::LEFT_CENTER, fit(&p, "SORTIES · UNE OU PLUSIEURS", &tf, outs.len() as f32 * g.out_w + g.add - 8.0), tf.clone(), ua::MAGENTA_INK);
        for (j, o) in outs.iter().enumerate() {
            let absent = running && o.micro_place().is_none() && o.l.max(o.r) >= n_out;
            let cx = x_out + (j as f32 + 0.5) * g.out_w;
            let name = self.out_name(o);
            let desc = if absent { "absente".to_string() } else if o.is_mono() { "mono".to_string() } else { self.out_desc(o) };
            let t = p.text(pos2(cx, y2), Align2::CENTER_CENTER, fit(&p, &name, &nf, g.out_w - 4.0), nf.clone(), if absent { ua::RED_INK } else { ua::INK_D });
            if z.small && absent {
                p.line_segment([t.left_center(), t.right_center()], Stroke::new(1.5, ua::RED_INK));
            }
            if !z.small {
                let sf = regular(13.0);
                p.text(pos2(cx, head.top() + 50.0), Align2::CENTER_CENTER, fit(&p, &desc, &sf, g.out_w - 8.0), sf, if absent { ua::RED_INK } else { ua::SOFT });
            }
            bar(cx, g.out_w, self.rt_out_level(o));
            ui.interact(Rect::from_x_y_ranges(cx - g.out_w / 2.0..=cx + g.out_w / 2.0, y2 - 10.0..=head.bottom()), egui::Id::unique(("rt_ghout", o.l, o.r)), Sense::hover())
                .hint(format!("{name} : {desc}"));
        }
        // Une colonne de plus : au bout de chaque groupe, là où elle apparaîtra.
        let long = g.add >= 96.0;
        let mut plus = |x: f32, id: &'static str, short: &str, full: &str, tip: &str| {
            let br = Rect::from_min_size(pos2(x + 6.0, y2 - 13.0), vec2(g.add - 12.0, 28.0));
            let resp = ua::button(&mut ui, br, egui::Id::unique(id), Label::Text(if long { short } else { "+" }), None, LIT_INK, true, if long { 13.0 } else { 17.0 });
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, full));
            resp.hint(tip)
        };
        let a = plus(x_in + ins.len() as f32 * g.in_w, "rt_add_in", "+ ENTRÉE", "+ AUTRE ENTRÉE", "Montrer une autre entrée de la carte : une colonne de plus");
        let b = plus(x_out + outs.len() as f32 * g.out_w, "rt_add_out", "+ SORTIE", "+ AUTRE SORTIE", "Montrer une autre sortie de la carte : une colonne de plus");
        self.rt_add_input(&a, ins);
        self.rt_add_output(&b, outs);
    }

    /// Une ligne de la grille : les cases d'entrée et de sortie, puis le rack, qui reste à gauche
    /// quand la grille défile de côté (`left`).
    #[allow(clippy::too_many_arguments)]
    fn rt_grid_row(&mut self, ui: &mut egui::Ui, row: Rect, k: usize, ins: &[(usize, usize)], outs: &[OutPair], g: &GridFit, left: f32, hover: Option<Pos2>, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let cfg = self.rack.session.racks[k].face();
        let hot = hover.is_some_and(|m| m.y >= row.top() && m.y < row.bottom() + ROW_GAP);
        p.rect_filled(row, 5.0, Color32::from_white_alpha(if hot { 20 } else if k.is_multiple_of(2) { 7 } else { 0 }));
        let cy = row.center().y;
        let ch = (row.height() - 10.0).clamp(26.0, 38.0);

        // Entrée : une seule, cyan.
        let mut x = row.left() + g.name;
        for (l, rr) in ins {
            let c = Rect::from_center_size(pos2(x + g.in_w / 2.0, cy), vec2((g.in_w - 14.0).min(76.0), ch));
            let on = (cfg.in_l, cfg.in_r) == (*l, *rr);
            let resp = ui.interact(c, egui::Id::unique(("rt_gin", cfg.id, *l, *rr)), Sense::click());
            let (num, _) = input_label(*l, *rr);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("{} : entrée {num}", cfg.name)));
            cell(&p, c, on.then_some(ua::CYAN), resp.hovered());
            if on || resp.hovered() {
                p.text(c.center(), Align2::CENTER_CENTER, &num, caps(14.0), if on { ua::INK } else { ua::INK_D });
            }
            let tip = if on { format!("{} écoute l'entrée {num}", cfg.name) } else { format!("Clic : {} écoute l'entrée {num} (une seule entrée par rack)", cfg.name) };
            if resp.hint(tip).clicked() && !on {
                // L'ancienne entrée garde sa colonne : un clic ne fait pas bouger la grille.
                if cfg.has_input() && !self.route_extra_in.contains(&(cfg.in_l, cfg.in_r)) {
                    self.route_extra_in.push((cfg.in_l, cfg.in_r));
                }
                actions.push(Action::SetRoute(k, (*l, *rr), cfg.outs.clone()));
            }
            x += g.in_w;
        }
        x += g.add + MID_GAP;

        // Sorties : une ou plusieurs, magenta, avec le niveau envoyé.
        for o in outs {
            let c = Rect::from_center_size(pos2(x + g.out_w / 2.0, cy), vec2((g.out_w - 14.0).min(104.0), ch));
            let on = cfg.outs.contains(o);
            let gid = egui::Id::unique(("rt_gout", cfg.id, o.l, o.r));
            let mut db = cfg.out_db(o);
            // Branchée : la case est aussi son niveau, à glisser vers le haut ou le bas.
            let resp = if on {
                let (changed, resp) = ua::drag_db(ui, c, gid, &mut db, -60.0, 12.0);
                if changed {
                    self.rack.set_gain(Gain::Send(cfg.id, *o), db);
                }
                resp
            } else {
                ui.interact(c, gid, Sense::click())
            };
            let oname = self.out_name(o);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("{} : {oname}", cfg.name)));
            cell(&p, c, on.then_some(OUT_LIT), resp.hovered());
            if on {
                p.text(c.center(), Align2::CENTER_CENTER, ua::db_text(db), caps(14.0), ua::INK);
            } else if resp.hovered() {
                p.text(c.center(), Align2::CENTER_CENTER, "BRANCHER", caps(13.0), ua::INK_D);
            }
            let tip = if on {
                format!("{} › {oname} · clic : débrancher · glisse vers le haut ou le bas : niveau du send", cfg.name)
            } else {
                format!("Clic : {} sort aussi par {oname}", cfg.name)
            };
            let resp = resp.hint(tip);
            // Le même nom, branchée ou non : « Voix lead : Carte 1-2 », et sa valeur quand elle en a une.
            resp.ctx.accesskit_node_builder(resp.id, |n| n.set_label(format!("{} : {oname}", cfg.name)));
            if resp.clicked() {
                let v = toggle_out(&cfg.outs, *o);
                // Une sortie débranchée garde sa colonne : un clic ne fait pas bouger la grille.
                for x in cfg.outs.iter().filter(|x| x.micro_place().is_none() && !v.contains(x)) {
                    if !self.route_extra_out.contains(x) {
                        self.route_extra_out.push(*x);
                    }
                }
                if v.len() > crate::engine::MAX_OUTS {
                    self.rack.status("Huit sorties au plus par rack : débranches-en une d'abord");
                } else {
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), v));
                    if on {
                        self.rack.info(format!("« {} » ne sort plus par {oname} · {}+Z : rebrancher", cfg.name, super::CTRL));
                    }
                }
            }
            if on {
                let title = format!("{} › {oname}", cfg.name);
                // Le menu reste ouvert pendant qu'on règle (double-clic, glisser) : il se ferme en cliquant ailleurs.
                egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.send_level_menu(ui, k, cfg.id, *o, &title));
            }
            x += g.out_w;
        }

        // Le rack, par-dessus les cases qui défilent : clic pour l'ouvrir, clic droit pour ses commandes.
        if row.left() < left - 0.5 {
            p.rect_filled(Rect::from_min_max(pos2(left, row.top() - ROW_GAP), pos2(left + g.name, row.bottom() + ROW_GAP)), 0.0, ua::RULE);
        }
        let plate = Rect::from_min_size(pos2(left, row.top()), vec2(g.name - 10.0, row.height()));
        let resp = ui.interact(plate, egui::Id::unique(("rt_gname", cfg.id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &cfg.name));
        let plugs = self.rack.chains[k].plugins.len();
        self.rt_plate(&p, plate, k, &format!("{plugs} plugin{}", if plugs > 1 { "s" } else { "" }), plate.right() - 10.0);
        if resp.hovered() {
            p.rect_filled(plate, 5.0, Color32::from_white_alpha(40));
        }
        let state = self.rt_tag(k).map(|t| format!(" · {}", t.hint())).unwrap_or_default();
        if resp.clone().hint(format!("{}{state} · clic : ouvrir ce rack · clic droit : ses commandes", cfg.name)).clicked() {
            actions.push(Action::SelectRack(k));
            self.view = super::View::Rack;
        }
        resp.context_menu(|ui| self.rack_menu(ui, k, actions));
    }

    /// Réglage du niveau envoyé d'un rack vers une sortie (menu du clic droit).
    fn send_level_menu(&mut self, ui: &mut egui::Ui, k: usize, id: u64, o: OutPair, title: &str) {
        ui.set_width(240.0);
        ui.label(RichText::new("NIVEAU DU SEND").font(caps(13.0)).color(SEC_INK));
        ui.label(RichText::new(title).font(FontId::new(14.0, strong())).color(ua::INK_D));
        ui.add_space(4.0);
        let (lr, _) = ui.allocate_exact_size(vec2(240.0, 38.0), Sense::hover());
        let mut v = self.rack.session.racks.get(k).map_or(0.0, |c| c.out_db(&o));
        let (mut ch, lresp) = ua::db_lcd(ui, lr, egui::Id::unique(("rt_level", id, o.l, o.r)), &mut v, Course::Fader, (ua::LCD, 16.0, false));
        lresp.hint("Glisse vers le haut ou le bas, ou molette · clic : écrire la valeur");
        ui.add_space(4.0);
        let (br, _) = ui.allocate_exact_size(vec2(240.0, 28.0), Sense::hover());
        if ua::button(ui, br, egui::Id::unique(("rt_level0", id, o.l, o.r)), Label::Text("REMETTRE À 0 dB"), None, LIT_INK, true, 13.0).clicked() {
            v = 0.0;
            ch = true;
        }
        if ch {
            self.rack.set_gain(Gain::Send(id, o), v);
        }
    }

    // -----------------------------------------------------------------------
    // Vue Câbles
    // -----------------------------------------------------------------------
    fn rt_bay(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 6.0, ua::DEEP);
        p.rect_stroke(r, 6.0, Stroke::new(1.0, ua::RULE), egui::StrokeKind::Inside);
        let inner = r.shrink(GRID_PAD);
        let (top, bar) = inner.split_top_bottom_at_y(inner.bottom() - z.or(BAR_BIG, BAR_SMALL));
        let c = Columns::of(inner.width());
        let titles = Rect::from_min_size(top.min, vec2(top.width(), BAY_HEAD));
        for (x, t) in [(c.input.0, "ENTRÉES DE LA CARTE"), (c.rack.0, "RACKS"), (c.output.0, "SORTIES")] {
            p.text(pos2(top.left() + x, titles.top() + 10.0), Align2::LEFT_CENTER, t, caps(13.0), ua::SOFT);
        }
        let view = top.with_min_y(titles.bottom());
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(view), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical().id_salt("rt_bay").auto_shrink([false, false]).show(ui, |ui| self.rt_patch(ui, view.size(), &c, actions))
            })
            .inner;
        ua::scroll_mark(&p, Rect::from_min_max(pos2(r.right() - 6.0, view.top()), pos2(r.right() - 3.0, view.bottom())), out.state.clamped_offset().y, view.height(), out.content_size.y);
        self.rt_cable_bar(ui, bar, &c, actions);
    }

    /// La baie de câblage : entrées de la carte, racks, sorties.
    fn rt_patch(&mut self, ui: &mut egui::Ui, room: egui::Vec2, c: &Columns, actions: &mut Vec<Action>) {
        let (w, min_h) = (room.x, room.y);
        let (mut ins, outs) = self.route_nodes(self.route_all);
        ins.sort_unstable();
        let n = self.rack.chains.len().min(self.rack.session.racks.len());
        let racks: Vec<_> = self.rack.session.racks.iter().map(|r| r.face()).collect();
        let (n_in, n_out) = self.channel_counts();
        let running = self.rack.engine.running.is_some();
        let sr = self.sample_rate();
        let align = self.rack.session.align_outputs;
        let b = bay_fit(min_h, n, ins.len(), outs.len());
        let ((x_in, in_w), (x_rack, rack_w), (x_out, out_w)) = (c.input, c.rack, c.output);
        let ((rack_h, rack_step), (in_h, in_step), (out_h, out_step)) = (b.rack, b.input, b.output);

        // Hauteurs (centres) : racks en colonne, entrées et sorties au plus près de leurs racks.
        let rack_y: Vec<f32> = (0..n).map(|k| (k as f32 + 0.5) * rack_step).collect();
        let place = |users: Vec<usize>| if users.is_empty() { UNUSED } else { users.iter().map(|k| rack_y[*k]).sum::<f32>() / users.len() as f32 };
        let mut want_in: Vec<(f32, usize)> = ins.iter().enumerate().map(|(i, io)| (place((0..n).filter(|k| (racks[*k].in_l, racks[*k].in_r) == *io).collect()), i)).collect();
        let in_y = spread(&mut want_in, in_step / 2.0, min_h - in_step / 2.0, in_step);
        let mut want_out: Vec<(f32, usize)> = outs.iter().enumerate().map(|(i, o)| (place((0..n).filter(|k| racks[*k].outs.contains(o)).collect()), i)).collect();
        let out_y = spread(&mut want_out, out_step / 2.0, min_h - out_step / 2.0, out_step);
        let h = (n as f32 * rack_step)
            .max(in_y.iter().fold(0.0f32, |a, y| a.max(*y + in_step / 2.0)))
            .max(out_y.iter().fold(0.0f32, |a, y| a.max(*y + out_step / 2.0)));
        // Une fraction de pixel ne fait pas défiler.
        let h = if h <= min_h + 1.0 { min_h } else { h };

        let (board, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter().clone();
        let o0 = board.min.to_vec2();
        let in_rect = |i: usize| Rect::from_center_size(pos2(x_in + in_w / 2.0, in_y[i]) + o0, vec2(in_w, in_h));
        let rack_rect = |k: usize| Rect::from_center_size(pos2(x_rack + rack_w / 2.0, rack_y[k]) + o0, vec2(rack_w, rack_h));
        let out_rect = |j: usize| Rect::from_center_size(pos2(x_out + out_w / 2.0, out_y[j]) + o0, vec2(out_w, out_h));
        let port_pos = |port: Port| -> Option<Pos2> {
            match port {
                Port::Input(l, r) => ins.iter().position(|x| *x == (l, r)).map(|i| in_rect(i).right_center()),
                Port::RackIn(k) => (k < n).then(|| rack_rect(k).left_center()),
                Port::RackOut(k) => (k < n).then(|| rack_rect(k).right_center()),
                Port::Output(o) => outs.iter().position(|x| *x == o).map(|j| out_rect(j).left_center()),
            }
        };

        // Câbles.
        let mut cables: Vec<(Cable, Vec<Pos2>, Color32, bool)> = Vec::new();
        for (k, cfg) in racks.iter().enumerate().take(n) {
            let c = rack_color(cfg.color);
            // Éteint, le rack laisse passer le son : seul un rack coupé a ses câbles en pointillés.
            let live = !matches!(self.rt_tag(k), Some(Tag::Muted | Tag::BySolo));
            if let (Some(a), Some(b)) = (port_pos(Port::Input(cfg.in_l, cfg.in_r)), port_pos(Port::RackIn(k))) {
                cables.push((Cable::In(k), cable_points(a, b), c, live));
            }
            for o in &cfg.outs {
                if let (Some(a), Some(b)) = (port_pos(Port::RackOut(k)), port_pos(Port::Output(*o))) {
                    cables.push((Cable::Out(k, *o), cable_points(a, b), c, live));
                }
            }
        }
        // Clic sur un câble : le choisir. Les cartes, posées par-dessus, gardent leurs clics.
        let bg = ui.interact(board, egui::Id::unique("rt_board"), Sense::click());
        // Au clavier, hors d'un champ ou d'un menu : Échap lâche ce qu'on tient.
        let free = !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx());
        if free && (self.route_drag.is_some() || self.route_hold.is_some() || self.route_sel.is_some()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.route_drag = None;
            self.route_hold = None;
            self.route_sel = None;
        }
        // Prise d'un clic, puis retirée de l'écran : elle ne tient plus.
        if self.route_hold.is_some_and(|h| port_pos(h).is_none()) {
            self.route_hold = None;
        }
        let hovered = bg.hover_pos().and_then(|hp| cables.iter().rev().find(|(_, pts, _, _)| near(pts, hp, 7.0)).map(|c| c.0));
        if bg.clicked() {
            self.route_sel = hovered;
            self.route_hold = None;
        }
        if hovered.is_some() {
            bg.hint("Clic : choisir ce câble (en dessous : son niveau, son retard, le retirer)");
        }
        for (_, pts, _, live) in &cables {
            if *live {
                let sh: Vec<Pos2> = pts.iter().map(|q| *q + vec2(0.0, 3.0)).collect();
                p.add(egui::Shape::line(sh, Stroke::new(8.0, Color32::from_black_alpha(140))));
            }
        }
        for (cable, pts, c, live) in &cables {
            let halo = if self.route_sel == Some(*cable) { 210 } else if hovered == Some(*cable) { 70 } else { 0 };
            draw_cable(&p, pts, *c, *live, halo);
        }

        // Au clavier : chaque câble se choisit avec Tab puis Entrée, comme au clic.
        for (cable, pts, _, _) in &cables {
            let mid = Rect::from_center_size(pts[pts.len() / 2], vec2(26.0, 18.0));
            let resp = ui.interact(mid, egui::Id::unique(("rt_cable", format!("{cable:?}"))), Sense::focusable_noninteractive());
            let (k, end) = match *cable {
                Cable::In(k) => (k, format!("Entrée {}", input_label(racks[k].in_l, racks[k].in_r).0)),
                Cable::Out(k, o) => (k, self.out_name(&o)),
            };
            let name = format!("Câble : {} · {end}", racks[k].name);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), self.route_sel == Some(*cable), &name));
            if resp.has_focus() {
                crate::ui::widgets::set_hint(ui.ctx(), format!("{name} · Entrée : le choisir (en dessous : son niveau, son retard, le retirer)"));
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.route_sel = Some(*cable);
                    self.route_hold = None;
                }
            }
        }

        let mut port_hits: Vec<(Rect, Port)> = Vec::new();
        let mut drag_start: Option<Port> = None;
        let mut jacks: Vec<(Pos2, Option<Color32>)> = Vec::new();

        // Entrées de la carte.
        for (i, (l, r)) in ins.iter().enumerate() {
            let rr = in_rect(i);
            let used = (0..n).any(|k| (racks[k].in_l, racks[k].in_r) == (*l, *r));
            let absent = running && (*l).max(*r) >= n_in;
            let resp = ui.interact(rr, egui::Id::unique(("rt_in", *l, *r)), Sense::click_and_drag());
            ua::dark_panel(&p, rr);
            if resp.hovered() {
                p.rect_filled(rr, 6.0, Color32::from_white_alpha(6));
            }
            let (num, kind) = input_label(*l, *r);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Entrée {num}")));
            let two = rr.height() >= 52.0;
            let y1 = if two { rr.center().y - 10.0 } else { rr.top() + rr.height() * 0.38 };
            let (kt, kc) = if absent { ("ABSENTE", ua::RED_INK) } else { (if kind == "mono" { "MONO" } else { "STÉRÉO" }, ua::SOFT) };
            let kr = p.text(pos2(rr.right() - 22.0, y1), Align2::RIGHT_CENTER, kt, caps(13.0), kc);
            let nf = FontId::new(16.0, strong());
            let x = rr.left() + 12.0;
            p.text(pos2(x, y1), Align2::LEFT_CENTER, fit(&p, &format!("Entrée {num}"), &nf, kr.left() - 8.0 - x), nf, ua::INK_D);
            let (my, mh) = if two { (rr.center().y + 13.0, 9.0) } else { (rr.top() + rr.height() * 0.78, 7.0) };
            ua::hmeter(&p, Rect::from_min_max(pos2(x, my - mh / 2.0), pos2(rr.right() - 22.0, my + mh / 2.0)), &[self.rt_in_level(*l, *r)], false);
            if resp.drag_started() {
                drag_start = Some(Port::Input(*l, *r));
            }
            self.rt_take(&p, &resp, rr, Port::Input(*l, *r));
            resp.hint(if !used { "Entrée libre : tire un câble vers un rack, ou clique-la puis clique le rack" } else { "Tire un câble vers un rack, ou clique-la puis clique le rack : il écoutera cette entrée" });
            port_hits.push((rr.expand(8.0), Port::Input(*l, *r)));
            jacks.push((rr.right_center(), None));
        }

        // Racks.
        for (k, cfg) in racks.iter().enumerate().take(n) {
            let rr = rack_rect(k);
            let resp = ui.interact(rr, egui::Id::unique(("rt_rack", cfg.id)), Sense::click_and_drag());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &cfg.name));
            let ch = &self.rack.chains[k];
            let plugs = ch.plugins.len();
            let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
            let mut info = format!("{plugs} plugin{} · {}", if plugs > 1 { "s" } else { "" }, ms(ch.latency, sr));
            if added > 0 && align {
                info += &format!(" · +{}", ms(added, sr));
            }
            self.rt_plate(&p, rr, k, &info, rr.right() - 22.0);
            if resp.hovered() {
                p.rect_filled(rr, 5.0, Color32::from_white_alpha(40));
            }
            if resp.drag_started() {
                let side = resp.interact_pointer_pos().is_none_or(|pp| pp.x < rr.center().x);
                drag_start = Some(if side { Port::RackIn(k) } else { Port::RackOut(k) });
            }
            // Une entrée ou une sortie est prise : le clic la branche ici ; sinon, il ouvre le rack.
            let plug = self.route_hold.and_then(|h| [Port::RackIn(k), Port::RackOut(k)].into_iter().find_map(|t| link(h, t)));
            let tip = if plug.is_some() { "Clic : brancher ce rack · Échap : lâcher" } else { "Tire depuis la gauche pour changer d'entrée, depuis la droite pour ajouter une sortie · clic : ouvrir ce rack" };
            if resp.clone().hint(tip).clicked() {
                if let Some(wire) = plug {
                    self.rt_plug(wire, actions);
                    self.route_hold = None;
                } else {
                    actions.push(Action::SelectRack(k));
                    self.view = super::View::Rack;
                }
            }
            resp.context_menu(|ui| self.rack_menu(ui, k, actions));
            port_hits.push((Rect::from_min_max(rr.min - vec2(8.0, 8.0), pos2(rr.center().x, rr.bottom() + 8.0)), Port::RackIn(k)));
            port_hits.push((Rect::from_min_max(pos2(rr.center().x, rr.top() - 8.0), rr.max + vec2(8.0, 8.0)), Port::RackOut(k)));
            jacks.push((rr.left_center(), Some(rack_color(cfg.color))));
            jacks.push((rr.right_center(), Some(rack_color(cfg.color))));
        }
        if n == 0 {
            p.text(pos2(x_rack, 20.0) + o0, Align2::LEFT_CENTER, "Aucun rack : crée-le dans la page Rack", regular(15.0), ua::INK_D2);
        }

        // Sorties.
        for (j, o) in outs.iter().enumerate() {
            let rr = out_rect(j);
            let feeders: Vec<usize> = (0..n).filter(|k| racks[*k].outs.contains(o)).collect();
            let absent = running && o.micro_place().is_none() && o.l.max(o.r) >= n_out;
            let resp = ui.interact(rr, egui::Id::unique(("rt_out", o.l, o.r)), Sense::click_and_drag());
            ua::dark_panel(&p, rr);
            if resp.hovered() {
                p.rect_filled(rr, 6.0, Color32::from_white_alpha(6));
            }
            let (code, name) = match o.micro_place() {
                Some(_) => {
                    let l = self.rack.out_label(o);
                    let num: String = l.chars().filter(|c| c.is_ascii_digit()).collect();
                    (format!("W{num}"), l)
                }
                None => (pair_label(o.l, o.r), if o.l == o.r { "Sortie mono".to_string() } else { "Sortie de la carte".to_string() }),
            };
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} {code}")));
            let (x_left, x_right) = (rr.left() + 24.0, rr.right() - 12.0);
            let (note, nc) = if absent {
                ("ABSENTE", ua::RED_INK)
            } else if feeders.is_empty() {
                ("AUCUN RACK", ua::AMBER)
            } else if feeders.len() > 1 && align {
                ("ALIGN", ua::GREEN)
            } else {
                ("", ua::GREEN)
            };
            let level = self.rt_out_level(o);
            let nf = FontId::new(16.0, strong());
            let code_w = p.layout_no_wrap(code.clone(), caps(14.0), ua::LCD).size().x + 14.0;
            let code_at = |y: f32| Rect::from_min_size(pos2(x_left, y - 11.0), vec2(code_w, 22.0));
            if rr.height() >= 88.0 {
                // Le nom ; les racks qui y arrivent ; le niveau, et l'état de la sortie.
                let y1 = rr.top() + 20.0;
                ua::lcd(&p, code_at(y1), &code, ua::LCD, 14.0, false);
                p.text(pos2(x_left + code_w + 8.0, y1), Align2::LEFT_CENTER, fit(&p, &name, &nf, x_right - x_left - code_w - 8.0), nf, ua::INK_D);
                let y2 = rr.center().y + 2.0;
                let cf = FontId::new(13.0, strong());
                let mut x = x_left;
                for (i, k) in feeders.iter().enumerate() {
                    let rest = feeders.len() - i;
                    let label = p.layout_no_wrap(racks[*k].name.clone(), cf.clone(), ua::PALE).size().x;
                    let room = x_right - x - if rest > 1 { 34.0 } else { 0.0 };
                    if i > 0 && label + 12.0 > room {
                        p.text(pos2(x, y2), Align2::LEFT_CENTER, format!("+ {rest}"), regular(13.0), ua::PALE);
                        break;
                    }
                    ua::led(&p, pos2(x + 3.5, y2), 3.5, rack_color(racks[*k].color), true);
                    x = p.text(pos2(x + 12.0, y2), Align2::LEFT_CENTER, fit(&p, &racks[*k].name, &cf, room - 12.0), cf.clone(), ua::PALE).right() + 12.0;
                }
                if feeders.is_empty() {
                    p.text(pos2(x_left, y2), Align2::LEFT_CENTER, fit(&p, "Tire un câble depuis un rack", &regular(13.0), x_right - x_left), regular(13.0), ua::SOFT);
                }
                let y3 = rr.bottom() - 18.0;
                let end = if note.is_empty() { x_right } else { p.text(pos2(x_right, y3), Align2::RIGHT_CENTER, note, caps(13.0), nc).left() - 10.0 };
                ua::hmeter(&p, Rect::from_min_max(pos2(x_left, y3 - 5.0), pos2(end, y3 + 4.0)), &[level], false);
            } else {
                let two = rr.height() >= 52.0;
                let y1 = if two { rr.center().y - 10.0 } else { rr.top() + rr.height() * 0.38 };
                ua::lcd(&p, code_at(y1), &code, ua::LCD, 14.0, false);
                let end = if note.is_empty() { x_right } else { p.text(pos2(x_right, y1), Align2::RIGHT_CENTER, note, caps(13.0), nc).left() - 8.0 };
                p.text(pos2(x_left + code_w + 8.0, y1), Align2::LEFT_CENTER, fit(&p, &name, &nf, end - x_left - code_w - 8.0), nf, ua::INK_D);
                let (my, mh) = if two { (rr.center().y + 13.0, 9.0) } else { (rr.top() + rr.height() * 0.80, 7.0) };
                ua::hmeter(&p, Rect::from_min_max(pos2(x_left, my - mh / 2.0), pos2(x_right, my + mh / 2.0)), &[level], false);
            }
            if resp.drag_started() {
                drag_start = Some(Port::Output(*o));
            }
            self.rt_take(&p, &resp, rr, Port::Output(*o));
            let who: Vec<&str> = feeders.iter().map(|k| racks[*k].name.as_str()).collect();
            resp.hint(if feeders.is_empty() {
                format!("{name} : rien n'arrive ici · tire un câble depuis un rack, ou clique-la puis clique le rack")
            } else {
                format!("{name} ({}) : {} · tire un câble vers un rack pour qu'il sorte aussi ici", self.out_desc(o), who.join(", "))
            });
            port_hits.push((rr.expand(8.0), Port::Output(*o)));
            jacks.push((rr.left_center(), None));
        }
        for (c, ring) in jacks {
            ua::jack(&p, c, ring);
        }

        // Câble en cours de tirage.
        let pointer = ui.ctx().pointer_latest_pos();
        if let (Some(from), Some(pp)) = (self.route_drag, pointer) {
            if let Some(a) = port_pos(from) {
                let pts = if matches!(from, Port::Input(..) | Port::RackOut(_)) { cable_points(a, pp) } else { cable_points(pp, a) };
                p.add(egui::Shape::line(pts, Stroke::new(4.0, ua::LCD)));
            }
        }

        // Début et fin d'un câble tiré.
        if let Some(port) = drag_start {
            self.route_drag = Some(port);
            self.route_hold = None;
            self.route_sel = None;
        }
        if let Some(from) = self.route_drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if !ui.input(|i| i.pointer.primary_down()) {
                self.route_drag = None;
                let target = pointer.and_then(|pp| port_hits.iter().find(|(r, port)| r.contains(pp) && link(from, *port).is_some()).map(|h| h.1));
                if let Some(wire) = target.and_then(|t| link(from, t)) {
                    self.rt_plug(wire, actions);
                }
            }
        }
    }

    /// Clic (ou Entrée) sur une entrée ou une sortie : la prendre, ou la lâcher.
    fn rt_take(&mut self, p: &egui::Painter, resp: &egui::Response, r: Rect, port: Port) {
        if resp.clicked() {
            self.route_hold = (self.route_hold != Some(port)).then_some(port);
            self.route_sel = None;
        }
        if self.route_hold == Some(port) {
            p.rect_stroke(r.expand(1.0), 7.0, Stroke::new(2.5, super::console::LIT), egui::StrokeKind::Outside);
        }
    }

    /// Branche un câble : le rack `k`, sa nouvelle entrée ou une sortie de plus.
    fn rt_plug(&mut self, (k, input, out): (usize, Option<(usize, usize)>, Option<OutPair>), actions: &mut Vec<Action>) {
        let cfg = &self.rack.session.racks[k];
        let mut outs = cfg.outs.clone();
        if let Some(o) = out {
            if !outs.contains(&o) {
                outs = toggle_out(&outs, o);
            }
        }
        let old = (cfg.in_l, cfg.in_r);
        let input = input.unwrap_or(old);
        if input != old || outs != cfg.outs {
            // L'ancienne entrée reste à l'écran, libre, pour y revenir.
            if input != old && !self.route_extra_in.contains(&old) {
                self.route_extra_in.push(old);
            }
            actions.push(Action::SetRoute(k, input, outs));
        }
    }

    // -----------------------------------------------------------------------
    // Panneaux du bas
    // -----------------------------------------------------------------------
    fn rt_align_panel(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().with_clip_rect(r);
        ua::dark_panel(&p, r);
        let inner = r.shrink2(vec2(14.0, z.or(14.0, 10.0)));
        let align = self.rack.session.align_outputs;
        let sw = Rect::from_min_size(inner.min, vec2(62.0, 30.0));
        let tip = "Allumé : sur une même sortie, les racks rapides attendent le plus lent, sans effet de peigne · éteint : chaque rack sort au plus tôt (retours de scène)";
        let resp = ua::switch(ui, sw, egui::Id::unique("rt_align"), align);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, align, "Aligner les sorties"));
        if resp.hint(tip).clicked() {
            actions.push(Action::SetAlign(!align));
        }
        p.text(pos2(sw.right() + 12.0, sw.center().y), Align2::LEFT_CENTER, "Aligner les sorties", FontId::new(17.0, strong()), ua::INK_D);

        // Rien ne s'entend : l'alerte remplace l'explication.
        let racks = &self.rack.session.racks;
        if !racks.is_empty() && racks.iter().all(|r| r.outs.is_empty()) {
            let y = sw.bottom() + 20.0;
            ua::led(&p, pos2(inner.left() + 5.0, y), 4.5, ua::RED, true);
            let f = FontId::new(14.0, strong());
            p.text(pos2(inner.left() + 18.0, y), Align2::LEFT_CENTER, fit(&p, "Aucun rack n'a de sortie : on n'entend rien.", &f, inner.width() - 18.0), f, ua::RED_SOFT);
            return;
        }
        let text = match (align, z.small) {
            (true, false) => "Sur une même sortie, les racks rapides attendent le plus lent : tout arrive ensemble, sans effet de peigne.",
            (true, true) => "Les racks d'une même sortie arrivent ensemble.",
            (false, false) => "Chaque rack sort au plus tôt, sans attendre les autres : utile pour les retours de scène.",
            (false, true) => "Chaque rack sort au plus tôt, sans attendre.",
        };
        let g = para(&p, text, 14.0, SOFT, inner.width());
        p.galley(pos2(inner.left(), sw.bottom() + z.or(8.0, 10.0)), g, SOFT);
    }

    /// Pied des câbles : le câble choisi (son niveau, son retard, le retirer), entre « autre entrée »
    /// et « autre sortie ».
    fn rt_cable_bar(&mut self, ui: &mut egui::Ui, r: Rect, c: &Columns, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, ua::RULE));
        let y = r.center().y + 2.0;
        let (ins, outs) = self.route_nodes(self.route_all);
        let bw = c.input.1.min(170.0);
        let b1 = Rect::from_center_size(pos2(r.left() + c.input.0 + bw / 2.0, y), vec2(bw, 32.0));
        let b2 = Rect::from_center_size(pos2(r.left() + c.output.0 + c.output.1 - bw / 2.0, y), vec2(bw, 32.0));
        let r1 = ua::button(ui, b1, egui::Id::unique("rt_add_in"), Label::Text("+ AUTRE ENTRÉE"), None, LIT_INK, true, 13.0).hint("Montrer une autre entrée de la carte, pour y brancher un rack");
        let r2 = ua::button(ui, b2, egui::Id::unique("rt_add_out"), Label::Text("+ AUTRE SORTIE"), None, LIT_INK, true, 13.0).hint("Montrer une autre sortie de la carte");
        self.rt_add_input(&r1, &ins);
        self.rt_add_output(&r2, &outs);

        let mid = Rect::from_min_max(pos2(b1.right() + 14.0, r.top()), pos2(b2.left() - 14.0, r.bottom()));
        let sr = self.sample_rate();
        self.route_sel = self.route_sel.filter(|c| match c {
            Cable::In(k) => *k < self.rack.chains.len().min(self.rack.session.racks.len()),
            Cable::Out(k, o) => *k < self.rack.chains.len() && self.rack.session.racks.get(*k).is_some_and(|r| r.outs.contains(o)),
        });
        let Some(sel) = self.route_sel else {
            let f = regular(14.0);
            let text = match self.route_hold {
                Some(Port::Input(l, r)) => format!("Entrée {} prise : clique le rack qui doit l'écouter · Échap : la lâcher", input_label(l, r).0),
                Some(Port::Output(o)) => format!("{} prise : clique le rack qui doit y sortir · Échap : la lâcher", self.out_name(&o)),
                _ => "Tire un câble, ou clique ses deux bouts · clique un câble pour le régler ou le retirer".to_string(),
            };
            p.text(mid.center(), Align2::CENTER_CENTER, fit(&p, &text, &f, mid.width()), f, if self.route_hold.is_some() { super::console::LIT } else { ua::SOFT });
            return;
        };
        let k = match sel {
            Cable::In(k) | Cable::Out(k, _) => k,
        };
        let cfg = self.rack.session.racks[k].face();
        // De droite à gauche : retirer, le retard, le niveau ; le nom prend ce qui reste.
        let h = 32.0;
        let slot = |x1: f32, w: f32| Rect::from_min_size(pos2(x1 - w, y - h / 2.0), vec2(w, h));
        let well = |p: &Painter, r: Rect, k: &str, v: &str| {
            ua::well(p, r, false);
            let t = p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, k, regular(13.0), ua::SOFT);
            let f = FontId::new(15.0, strong());
            p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, fit(p, v, &f, r.right() - 14.0 - t.right()), f, ua::LCD);
        };
        let (title, end) = match sel {
            Cable::In(_) => {
                let (num, _) = input_label(cfg.in_l, cfg.in_r);
                let w = slot(mid.right(), 150.0);
                well(&p, w, "Latence", &ms(self.rack.chains[k].latency, sr));
                ui.interact(w, egui::Id::unique("rt_sel_in"), Sense::hover()).hint("Un rack écoute une seule entrée : pour la changer, tire un câble depuis une autre entrée");
                (format!("Entrée {num} › {}", cfg.name), w.left())
            }
            Cable::Out(_, o) => {
                let oname = self.out_name(&o);
                let rm = slot(mid.right(), 160.0);
                let dl = slot(rm.left() - 8.0, 130.0);
                let lv = slot(dl.left() - 8.0, 140.0);
                let del = !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
                if ua::button_ink(ui, rm, egui::Id::unique("rt_unplug"), "RETIRER LE CÂBLE", ua::REMOVE_INK, 13.0).hint(format!("{} ne sortira plus par {oname} (Suppr)", cfg.name)).clicked() || del {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o).collect();
                    // La sortie reste à l'écran, libre, pour y revenir.
                    if o.micro_place().is_none() && !self.route_extra_out.contains(&o) {
                        self.route_extra_out.push(o);
                    }
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    self.route_sel = None;
                }
                let j = cfg.outs.iter().position(|x| *x == o).unwrap_or(0);
                let added = self.rack.chains[k].delays.get(j).copied().unwrap_or(0);
                well(&p, dl, "Retard", &ms(added, sr));
                ui.interact(dl, egui::Id::unique("rt_sel_delay"), Sense::hover()).hint(if self.rack.session.align_outputs && added > 0 {
                    "Retard ajouté pour que ce rack arrive en même temps que le plus lent de la sortie"
                } else {
                    "Aucun retard ajouté sur ce câble"
                });
                // Niveau : réglable en glissant, comme les afficheurs de la console.
                let mut v = cfg.out_db(&o);
                let (mut changed, lresp) = ua::drag_db(ui, lv, egui::Id::unique(("rt_sel_level", cfg.id, o.l, o.r)), &mut v, -60.0, 12.0);
                if lresp.double_clicked() {
                    v = 0.0;
                    changed = true;
                }
                well(&p, lv, "Niveau", &ua::db_text(v));
                if lresp.hovered() || lresp.dragged() {
                    p.rect_stroke(lv, 3.0, Stroke::new(1.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
                }
                lresp.hint("Niveau du send vers cette sortie : glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
                if changed {
                    self.rack.set_gain(Gain::Send(cfg.id, o), v);
                }
                (format!("{} › {oname}", cfg.name), lv.left())
            }
        };
        ua::led(&p, pos2(mid.left() + 6.0, y), 5.0, rack_color(cfg.color), true);
        let f = FontId::new(16.0, strong());
        p.text(pos2(mid.left() + 18.0, y), Align2::LEFT_CENTER, fit(&p, &title, &f, end - 10.0 - mid.left() - 18.0), f, ua::INK_D);
    }
}

/// Ligne d'un menu : un nom à gauche, une précision à droite. Vrai si cliquée.
pub(super) fn menu_row(ui: &mut egui::Ui, name: &str, detail: &str) -> bool {
    let w = ui.available_width();
    let (rr, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rr, 4.0, ua::EDGE);
    }
    p.text(rr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, FontId::new(14.0, strong()), ua::LCD);
    let f = regular(13.0);
    p.text(rr.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, fit(p, detail, &f, w * 0.5), f, SEC_INK);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::OutPair;

    #[test]
    fn cables_link_inputs_to_racks_and_racks_to_outputs() {
        let o = OutPair { l: 2, r: 3 };
        assert_eq!(link(Port::Input(0, 1), Port::RackIn(2)), Some((2, Some((0, 1)), None)));
        assert_eq!(link(Port::RackIn(2), Port::Input(4, 4)), Some((2, Some((4, 4)), None)));
        assert_eq!(link(Port::Output(o), Port::RackOut(1)), Some((1, None, Some(o))));
        assert_eq!(link(Port::Input(0, 0), Port::Output(o)), None, "une entrée ne va pas droit à une sortie");
        assert_eq!(link(Port::RackOut(0), Port::RackIn(1)), None, "pas de rack dans un rack");
    }

    #[test]
    fn spread_keeps_cards_apart() {
        let mut w = vec![(100.0, 0), (105.0, 1), (400.0, 2)];
        let ys = spread(&mut w, 50.0, 900.0, 70.0);
        assert_eq!(ys, vec![100.0, 170.0, 400.0]);
        let mut w = vec![(super::UNUSED, 0), (100.0, 1), (super::UNUSED, 2)];
        assert_eq!(spread(&mut w, 50.0, 900.0, 70.0), vec![170.0, 100.0, 240.0], "les entrées libres viennent à la suite");
        let mut w = vec![(300.0, 0), (320.0, 1), (super::UNUSED, 2)];
        assert_eq!(spread(&mut w, 50.0, 330.0, 70.0), vec![190.0, 260.0, 330.0], "remontées pour tenir à l'écran");
        let mut w = vec![(300.0, 0), (320.0, 1), (330.0, 2)];
        assert_eq!(spread(&mut w, 50.0, 100.0, 70.0), vec![50.0, 120.0, 190.0], "trop de cartes : la page défile");
    }

    /// Fenêtres essayées : largeur, hauteur, et le bandeau de panne.
    fn windows() -> impl Iterator<Item = (f32, f32, f32)> {
        [(1200.0, 640.0), (1280.0, 720.0), (1366.0, 768.0), (1440.0, 900.0), (1600.0, 1000.0), (1920.0, 1080.0), (2560.0, 1440.0)]
            .into_iter()
            .flat_map(|(w, h)| [0.0, 60.0].map(|fault| (w, h, fault)))
    }

    #[test]
    fn eight_racks_show_without_scrolling() {
        for (w, window, fault) in windows() {
            let h = window - 70.0 - fault;
            let z = Fit::of(w, h, window, 1);
            assert!((2.0 * z.pad + z.gap + z.main + z.panels - h).abs() < 0.5, "{w}x{window} : {z:?}");
            let room = vec2(w - NAV_W - 2.0 * z.pad - 2.0 * GRID_PAD, z.main - 2.0 * GRID_PAD);
            for n in 1..=8 {
                let g = grid_fit(room, n, 3, 2, z.small);
                assert!(g.head + n as f32 * g.row <= room.y + 0.5, "{w}x{window} panne {fault}, {n} racks : {g:?} dans {room:?}");
                assert!(g.row >= 38.0 && g.row <= 72.0, "{g:?}");
                let b = bay_fit(room.y - BAY_HEAD - z.or(BAR_BIG, BAR_SMALL), n, 3, 2);
                assert!(n as f32 * b.rack.1 <= room.y - BAY_HEAD - z.or(BAR_BIG, BAR_SMALL) + 0.5, "{w}x{window}, {n} racks : {b:?}");
                assert!(b.rack.0 >= 34.0 && b.rack.0 < b.rack.1 && b.input.0 < b.input.1 && b.output.0 < b.output.1, "{b:?}");
            }
        }
    }

    #[test]
    fn the_columns_use_the_width_then_scroll() {
        for (w, _, _) in windows() {
            for (ins, outs) in [(1, 1), (3, 2), (7, 3), (16, 8)] {
                let room = vec2(w - NAV_W - 36.0, 500.0);
                let g = grid_fit(room, 8, ins, outs, w < 1400.0);
                let used = g.name + ins as f32 * g.in_w + outs as f32 * g.out_w + 2.0 * g.add + MID_GAP;
                assert!((used - g.width).abs() < 0.5, "{w}, {ins}/{outs} : {g:?}");
                assert!(g.name >= 200.0 && g.in_w >= 58.0 && g.out_w >= 100.0 && g.add >= 40.0, "{w}, {ins}/{outs} : {g:?}");
                if ins <= 7 {
                    assert!(g.width <= room.x + 0.5, "{w}, {ins}/{outs} : tout tient, {g:?}");
                }
            }
        }
        // Une colonne étroite n'écrit que le numéro : le titre dit déjà « ENTRÉE ».
        assert_eq!((in_title("6-7", 60.0), in_title("6-7", 79.0)), ("6-7".to_string(), "Entrée 6-7".to_string()));
    }

    #[test]
    fn send_level_reads_like_the_mockup() {
        assert_eq!(ua::db_text(0.0), "0,0 dB");
        assert_eq!(ua::db_text(0.02), "0,0 dB");
        assert_eq!(ua::db_text(-6.0), "−6,0 dB");
    }
}
