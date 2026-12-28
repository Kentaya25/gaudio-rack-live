//! Page Routing façon Universal Audio (maquettes validées le 21/12) : deux vues du même réglage.
//! Grille : une ligne par rack, une case par entrée (une seule) et par sortie (une ou plusieurs).
//! Câbles : on tire un câble d'une entrée de la carte vers un rack, puis du rack vers une sortie ;
//! on clique un câble pour le choisir, régler son niveau ou le retirer.
//! En bas : aligner les sorties, le câble choisi (vue Câbles), la sortie Windows.

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, UiBuilder};

use super::baie::{dark_button, regular, section, SEC_INK};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::{fit, ms};
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::rack::pair_label;
use crate::session::{toggle_out, OutPair, RackConfig};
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

/// Place des cartes d'une colonne : au plus près de la hauteur voulue, sans chevauchement.
fn spread(wanted: &mut [(f32, usize)], top: f32, step: f32) -> Vec<f32> {
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut ys = vec![0.0; wanted.len()];
    let mut next = top;
    for (y, i) in wanted.iter() {
        // Sans rack branché : à la suite des autres.
        let y = if *y >= UNUSED { next } else { y.max(next) };
        ys[*i] = y;
        next = y + step;
    }
    ys
}

// ---------------------------------------------------------------------------
// Mesures et petits dessins
// ---------------------------------------------------------------------------

const GAP: f32 = 12.0;
const HEAD_H: f32 = 39.0;
/// Grille : hauteur d'une ligne, colonnes du nom, d'une entrée, d'une sortie, écart entre les deux groupes.
const ROW_H: f32 = 62.0;
const NAME_W: f32 = 300.0;
const IN_W: f32 = 110.0;
const OUT_W: f32 = 150.0;
const MID_GAP: f32 = 40.0;
/// Câbles : hauteur des cartes (entrée, rack, sortie) et pas entre deux racks.
const IN_H: f32 = 76.0;
const RACK_H: f32 = 76.0;
const OUT_H: f32 = 104.0;
const RACK_STEP: f32 = 90.0;
/// Phrases des panneaux du bas.
pub(super) const SOFT: Color32 = hex(0xB4B7BC);
const CHIP_INK: Color32 = hex(0xC9CBCF);

/// Paragraphe aéré (interligne 1,5), coupé à la largeur donnée.
pub(super) fn para(p: &Painter, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), regular(size), color, width);
    job.sections[0].format.line_height = Some((size * 1.5).round());
    p.layout_job(job)
}

/// Taille de capitales qui tient dans `w` (de `max` à 8,5 points).
pub(super) fn caps_fit(p: &Painter, text: &str, w: f32, max: f32) -> f32 {
    let mut s = max;
    while s > 8.5 && p.layout_no_wrap(text.to_string(), caps(s), Color32::WHITE).size().x > w {
        s -= 0.5;
    }
    s
}

/// Niveau envoyé, écrit comme sur la maquette : « 0,0 dB », « −6,0 dB ».
fn send_text(db: f32) -> String {
    if db.abs() < 0.05 {
        "0,0 dB".into()
    } else {
        ua::db_text(db)
    }
}

/// État d'un rack : mot et couleur (rien quand il joue normalement).
fn rack_state(cfg: &RackConfig) -> (&'static str, Color32) {
    if !cfg.on {
        ("ÉTEINT", hex(0x7C8086))
    } else if cfg.mute {
        ("MUET", ua::RED)
    } else if cfg.solo {
        ("SOLO", ua::YELLOW)
    } else {
        ("", ua::GREEN)
    }
}

/// Case de la grille : allumée (cyan, magenta) ou éteinte.
fn cell(p: &Painter, r: Rect, lit: Option<Color32>, hot: bool) {
    match lit {
        Some(c) => {
            p.rect_filled(r.expand(5.0), 8.0, c.gamma_multiply(0.08));
            p.rect_filled(r.expand(2.5), 6.0, c.gamma_multiply(0.2));
            let top = if hot { ua::lerp(c, Color32::WHITE, 0.14) } else { c };
            ua::vgrad_rounded(p, r, top, ua::lerp(c, Color32::BLACK, 0.2));
            p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_black_alpha(150)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(100)));
        }
        None => {
            let (a, b) = if hot { (hex(0x484B50), hex(0x35373B)) } else { (hex(0x3A3D42), hex(0x2A2C30)) };
            ua::vgrad_rounded(p, r, a, b);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, hex(0x17181A)), egui::StrokeKind::Inside);
            p.line_segment([r.left_top() + vec2(3.0, 1.0), r.right_top() + vec2(-3.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(20)));
        }
    }
}

/// Carte en argent (racks de la vue Câbles), coins arrondis et ombre.
fn silver_card(p: &Painter, r: Rect) {
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(120));
    p.rect_filled(r, 5.0, hex(0xA9ACB1));
    let face = r.shrink2(vec2(4.0, 0.0));
    ua::hgrad(p, face, &[(0.0, hex(0xC4C7CB)), (0.06, hex(0xCDD0D4)), (0.5, hex(0xC2C5C9)), (0.94, hex(0xCBCED2)), (1.0, hex(0xB6B9BD))]);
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
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Pages);
        let body = Rect::from_min_max(pos2(nav.right(), area.top()), area.max).shrink(GAP);
        let cables = self.rack.session.routing_cables;
        let head = Rect::from_min_size(body.min, vec2(body.width(), HEAD_H));
        self.rt_head(ui, head, cables);
        // Panneaux du bas : deux en grille (150 de haut), trois en câbles (200).
        let n_panels = if cables { 3.0 } else { 2.0 };
        let panel_w = (body.width() - GAP * (n_panels - 1.0)) / n_panels;
        let panels_h = if cables { 200.0 } else { 150.0 };
        let panels = Rect::from_min_max(pos2(body.left(), body.bottom() - panels_h), body.max);
        let main = Rect::from_min_max(pos2(body.left(), head.bottom() + GAP), pos2(body.right(), panels.top() - GAP));
        if cables {
            self.rt_bay(ui, main, actions);
        } else {
            self.rt_grid(ui, main, actions);
        }
        let rects: Vec<Rect> = (0..n_panels as usize).map(|i| Rect::from_min_size(pos2(body.left() + i as f32 * (panel_w + GAP), panels.top()), vec2(panel_w, panels_h))).collect();
        self.rt_align_panel(ui, rects[0], actions);
        if cables {
            self.rt_cable_panel(ui, rects[1], actions);
        }
        self.micro_panel(ui, *rects.last().unwrap(), actions);
        let ctx = ui.ctx().clone();
        self.micro_dialogs(&ctx, actions);
    }

    /// Titre, onglets Grille / Câbles, une phrase.
    fn rt_head(&mut self, ui: &mut egui::Ui, r: Rect, cables: bool) {
        let p = ui.painter().clone();
        let y = r.center().y;
        let t = p.text(pos2(r.left() + 2.0, y), Align2::LEFT_CENTER, "Routing", FontId::new(26.0, strong()), ua::INK_D);
        let well = Rect::from_min_size(pos2(t.right() + 16.0, y - 18.0), vec2(96.0 * 2.0 + 4.0 + 6.0, 36.0));
        p.rect_filled(well, 6.0, ua::BAR_BG);
        p.line_segment([well.left_top() + vec2(4.0, 0.5), well.right_top() + vec2(-4.0, 0.5)], Stroke::new(1.0, Color32::BLACK));
        for (i, (label, on)) in [("GRILLE", !cables), ("CÂBLES", cables)].into_iter().enumerate() {
            let br = Rect::from_min_size(well.min + vec2(3.0 + i as f32 * 100.0, 3.0), vec2(96.0, 30.0));
            let resp = ua::button(ui, br, egui::Id::unique(("rt_tab", i)), Label::Text(label), on.then_some(LIT), LIT_INK, true, 12.0);
            let tip = if i == 0 { "Routing en grille : une ligne par rack, une case par entrée et par sortie" } else { "Routing en câbles : les mêmes branchements, à tirer d'un point à un autre" };
            if resp.hint(tip).clicked() && !on {
                self.rack.session.routing_cables = i == 1;
                self.rack.mark_dirty();
                self.route_drag = None;
            }
        }
        let text = if cables {
            "Tire un câble d'un point à un autre pour brancher · clique un câble pour le choisir ou le retirer"
        } else {
            "Une ligne par rack : d'où vient le son, où il part. Même réglage que la vue Câbles et que le choix de sortie de la console."
        };
        let x = well.right() + 16.0;
        let f = regular(14.0);
        p.text(pos2(x, y), Align2::LEFT_CENTER, fit(&p, text, &f, r.right() - x), f, SEC_INK);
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
            ui.label(RichText::new("MONTRER UNE AUTRE ENTRÉE").font(caps(11.0)).color(SEC_INK));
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
            ui.label(RichText::new("Sortie Windows : panneau en bas à droite").font(regular(12.0)).color(SEC_INK));
        });
    }

    // -----------------------------------------------------------------------
    // Vue Grille
    // -----------------------------------------------------------------------
    fn rt_grid(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let (mut ins, outs) = self.route_nodes(false);
        ins.sort_by_key(|(l, rr)| (l != rr, *l, *rr));
        let racks = self.rack.session.racks.clone();
        let n = racks.len().min(self.rack.chains.len());
        if n == 0 {
            p.text(r.center(), Align2::CENTER_CENTER, "Aucun rack : crée-le dans la page Rack", regular(15.0), ua::INK_D2);
            return;
        }
        let running = self.rack.engine.running.is_some();
        let (n_in, n_out) = self.channel_counts();

        // Colonnes : à l'étroit, le nom rétrécit, puis les cases ; au-delà, on fait défiler.
        let avail = r.width() - 32.0;
        let cols = ins.len() as f32 * IN_W + outs.len() as f32 * OUT_W;
        let name_w = (avail - cols - MID_GAP).clamp(200.0, NAME_W);
        let s = ((avail - name_w - MID_GAP) / cols.max(1.0)).clamp(0.72, 1.0);
        let (in_w, out_w) = (IN_W * s, OUT_W * s);
        let content_w = (32.0 + name_w + ins.len() as f32 * in_w + MID_GAP + outs.len() as f32 * out_w).max(r.width());

        let head = Rect::from_min_max(pos2(r.left(), r.top() + 16.0), pos2(r.right(), r.top() + 82.0));
        let body = Rect::from_min_max(pos2(r.left(), head.bottom()), pos2(r.right(), r.bottom() - 10.0));
        let mut add_in: Option<egui::Response> = None;
        let mut add_out: Option<egui::Response> = None;
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(body), |ui| {
                egui::ScrollArea::both().id_salt("rt_grid").auto_shrink([false, false]).show(ui, |ui| {
                    let total_h = n as f32 * (ROW_H + 4.0) + 6.0 + 30.0 + 4.0;
                    let (cr, _) = ui.allocate_exact_size(vec2(content_w, total_h), Sense::hover());
                    let clip = ui.clip_rect();
                    let p = ui.painter().clone();
                    for (k, cfg) in racks.iter().enumerate().take(n) {
                        let row = Rect::from_min_size(pos2(cr.left(), cr.top() + k as f32 * (ROW_H + 4.0)), vec2(content_w, ROW_H));
                        self.rt_grid_row(ui, &p, row, k, cfg, &ins, &outs, name_w, in_w, out_w, actions);
                    }
                    let by = cr.top() + n as f32 * (ROW_H + 4.0) + 6.0;
                    let b1 = Rect::from_min_size(pos2(cr.left() + 16.0, by), vec2(160.0, 30.0));
                    let b2 = b1.translate(vec2(170.0, 0.0));
                    add_in = Some(ua::button(ui, b1, egui::Id::unique("rt_gadd_in"), Label::Text("+ AUTRE ENTRÉE"), None, LIT_INK, true, 11.0).hint("Ajouter une colonne : une autre entrée de la carte"));
                    add_out = Some(ua::button(ui, b2, egui::Id::unique("rt_gadd_out"), Label::Text("+ AUTRE SORTIE"), None, LIT_INK, true, 11.0).hint("Ajouter une colonne : une autre sortie de la carte"));
                    let tip = "Clic : brancher ou débrancher · le chiffre = niveau envoyé (clic droit pour le régler)";
                    let f = regular(13.0);
                    let tx = b2.right() + 24.0;
                    let right = clip.right().min(cr.right()) - 16.0;
                    if right - tx > 120.0 {
                        p.text(pos2(right, b1.center().y), Align2::RIGHT_CENTER, fit(&p, tip, &f, right - tx), f, SEC_INK);
                    }
                })
            })
            .inner;
        if let Some(resp) = add_in {
            self.rt_add_input(&resp, &ins);
        }
        if let Some(resp) = add_out {
            self.rt_add_output(&resp, &outs);
        }

        // En-tête des colonnes, décalé comme la grille quand elle défile de côté.
        let dx = out.state.clamped_offset().x;
        let hp = p.with_clip_rect(head);
        let x0 = r.left() + 16.0 - dx;
        let (yc, y1, y2) = (head.top() + 7.0, head.top() + 29.0, head.top() + 46.0);
        hp.text(pos2(x0, y2), Align2::LEFT_CENTER, "RACKS", caps(12.0), SEC_INK);
        let xin = x0 + name_w;
        if !ins.is_empty() {
            hp.text(pos2(xin + 4.0, head.top() + 23.0), Align2::LEFT_CENTER, "ENTRÉE · UNE SEULE", caps(12.0), ua::CYAN);
        }
        let nf = FontId::new(14.0, strong());
        for (i, (l, rr)) in ins.iter().enumerate() {
            let (num, kind) = input_label(*l, *rr);
            let absent = running && (*l).max(*rr) >= n_in;
            let c = pos2(xin + (i as f32 + 0.5) * in_w, y2);
            let t = hp.text(c, Align2::CENTER_CENTER, fit(&p, &format!("Entrée {num}"), &nf, in_w - 6.0), nf.clone(), if absent { ua::RED_INK } else { ua::INK_D });
            let tip = if absent { format!("Entrée {num} : absente de la carte son") } else { format!("Entrée {num} de la carte ({kind})") };
            ui.interact(t.intersect(head), egui::Id::unique(("rt_ghin", *l, *rr)), Sense::hover()).hint(tip);
        }
        let xout = xin + ins.len() as f32 * in_w + MID_GAP;
        hp.text(pos2(xout + 4.0, yc), Align2::LEFT_CENTER, "SORTIES · UNE OU PLUSIEURS", caps(12.0), ua::MAGENTA);
        for (j, o) in outs.iter().enumerate() {
            let absent = running && o.micro_place().is_none() && o.l.max(o.r) >= n_out;
            let cx = xout + (j as f32 + 0.5) * out_w;
            let name = self.out_name(o);
            let desc = if absent { "absente".to_string() } else if o.is_mono() { "mono".to_string() } else { self.out_desc(o) };
            let t = hp.text(pos2(cx, y1), Align2::CENTER_CENTER, fit(&p, &name, &nf, out_w - 6.0), nf.clone(), ua::INK_D);
            let sf = regular(11.0);
            hp.text(pos2(cx, y2), Align2::CENTER_CENTER, fit(&p, &desc, &sf, out_w - 8.0), sf, if absent { ua::RED_INK } else { SEC_INK });
            ui.interact(t.union(Rect::from_center_size(pos2(cx, y2), vec2(out_w - 8.0, 14.0))).intersect(head), egui::Id::unique(("rt_ghout", o.l, o.r)), Sense::hover())
                .hint(format!("{name} : {desc}"));
        }
    }

    /// Une ligne de la grille : le rack, puis ses cases d'entrée et de sortie.
    #[allow(clippy::too_many_arguments)]
    fn rt_grid_row(
        &mut self,
        ui: &mut egui::Ui,
        p: &Painter,
        row: Rect,
        k: usize,
        cfg: &RackConfig,
        ins: &[(usize, usize)],
        outs: &[OutPair],
        name_w: f32,
        in_w: f32,
        out_w: f32,
        actions: &mut Vec<Action>,
    ) {
        p.rect_filled(row, 5.0, if k % 2 == 0 { hex(0x26282B) } else { hex(0x202225) });
        let cy = row.center().y;
        let x0 = row.left() + 16.0;

        // Le rack : clic pour l'ouvrir, clic droit pour ses commandes.
        let name_r = Rect::from_min_size(pos2(row.left() + 6.0, row.top() + 4.0), vec2(name_w + 4.0, ROW_H - 8.0));
        let nresp = ui.interact(name_r, egui::Id::unique(("rt_gname", cfg.id)), Sense::click());
        if nresp.hovered() {
            p.rect_filled(name_r, 4.0, Color32::from_white_alpha(8));
        }
        let color = rack_color(cfg.color);
        p.rect_filled(Rect::from_min_size(pos2(x0, cy - 19.0), vec2(6.0, 38.0)), 2.0, color);
        let (st, stc) = rack_state(cfg);
        let mut right = x0 + name_w - 14.0;
        if !st.is_empty() {
            right = p.text(pos2(right, cy), Align2::RIGHT_CENTER, st, caps(11.0), stc).left() - 10.0;
        }
        let nf = FontId::new(17.0, strong());
        p.text(pos2(x0 + 16.0, cy - 9.0), Align2::LEFT_CENTER, fit(p, &cfg.name, &nf, right - x0 - 16.0), nf, ua::INK_D);
        let plugs = self.rack.chains[k].plugins.len();
        p.text(pos2(x0 + 16.0, cy + 12.0), Align2::LEFT_CENTER, format!("{plugs} plugin{}", if plugs > 1 { "s" } else { "" }), regular(12.0), SEC_INK);
        if nresp.clone().hint(format!("{} · clic : ouvrir ce rack · clic droit : ses commandes", cfg.name)).clicked() {
            actions.push(Action::SelectRack(k));
            self.view = super::View::Rack;
        }
        nresp.context_menu(|ui| self.rack_menu(ui, k, actions));

        // Entrée : une seule, cyan.
        let mut x = x0 + name_w;
        for (l, rr) in ins {
            let c = Rect::from_center_size(pos2(x + in_w / 2.0, cy), vec2(56.0f32.min(in_w - 10.0), 34.0));
            let on = (cfg.in_l, cfg.in_r) == (*l, *rr);
            let resp = ui.interact(c, egui::Id::unique(("rt_gin", cfg.id, *l, *rr)), Sense::click());
            cell(p, c, on.then_some(ua::CYAN), resp.hovered());
            if on {
                p.circle_filled(c.center(), 3.5, Color32::WHITE);
            }
            let (num, _) = input_label(*l, *rr);
            let tip = if on { format!("{} écoute l'entrée {num}", cfg.name) } else { format!("Clic : {} écoute l'entrée {num} (une seule entrée par rack)", cfg.name) };
            if resp.hint(tip).clicked() && !on {
                // L'ancienne entrée garde sa colonne : un clic ne fait pas bouger la grille.
                if !self.route_extra_in.contains(&(cfg.in_l, cfg.in_r)) {
                    self.route_extra_in.push((cfg.in_l, cfg.in_r));
                }
                actions.push(Action::SetRoute(k, (*l, *rr), cfg.outs.clone()));
            }
            x += in_w;
        }
        x += MID_GAP;

        // Sorties : une ou plusieurs, magenta, avec le niveau envoyé.
        for o in outs {
            let c = Rect::from_center_size(pos2(x + out_w / 2.0, cy), vec2(96.0f32.min(out_w - 12.0), 34.0));
            let on = cfg.outs.contains(o);
            let resp = ui.interact(c, egui::Id::unique(("rt_gout", cfg.id, o.l, o.r)), Sense::click());
            cell(p, c, on.then_some(ua::MAGENTA), resp.hovered());
            let oname = self.out_name(o);
            if on {
                p.text(c.center(), Align2::CENTER_CENTER, send_text(cfg.out_db(o)), caps(12.0), Color32::WHITE);
            }
            let tip = if on {
                format!("{} › {oname} · clic : débrancher · clic droit : régler le niveau envoyé", cfg.name)
            } else {
                format!("Clic : {} sort aussi par {oname}", cfg.name)
            };
            let resp = resp.hint(tip);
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
                }
            }
            if on {
                let title = format!("{} › {oname}", cfg.name);
                // Le menu reste ouvert pendant qu'on règle (double-clic, glisser) : il se ferme en cliquant ailleurs.
                egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.send_level_menu(ui, k, cfg.id, *o, &title));
            }
            x += out_w;
        }

        if !cfg.on {
            p.rect_filled(row, 5.0, Color32::from_rgba_unmultiplied(0x23, 0x25, 0x28, 105));
        }
    }

    /// Réglage du niveau envoyé d'un rack vers une sortie (menu du clic droit).
    fn send_level_menu(&mut self, ui: &mut egui::Ui, k: usize, id: u64, o: OutPair, title: &str) {
        ui.set_width(240.0);
        ui.label(RichText::new("NIVEAU ENVOYÉ").font(caps(11.0)).color(SEC_INK));
        ui.label(RichText::new(title).font(FontId::new(14.0, strong())).color(ua::INK_D));
        ui.add_space(4.0);
        let (lr, _) = ui.allocate_exact_size(vec2(240.0, 38.0), Sense::hover());
        let mut v = self.rack.session.racks.get(k).map_or(0.0, |c| c.out_db(&o));
        let (mut ch, lresp) = ua::drag_db(ui, lr, egui::Id::unique(("rt_level", id, o.l, o.r)), &mut v, -60.0, 12.0);
        if lresp.double_clicked() {
            v = 0.0;
            ch = true;
        }
        ua::lcd(ui.painter(), lr, &send_text(v), ua::LCD, 16.0, false);
        if lresp.hovered() || lresp.dragged() {
            ui.painter().rect_stroke(lr, 3.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
        }
        lresp.hint("Glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        ui.add_space(4.0);
        let (br, _) = ui.allocate_exact_size(vec2(240.0, 28.0), Sense::hover());
        if ua::button(ui, br, egui::Id::unique(("rt_level0", id, o.l, o.r)), Label::Text("REMETTRE À 0 dB"), None, LIT_INK, true, 11.0).clicked() {
            v = 0.0;
            ch = true;
        }
        if ch {
            self.rack.set_out_level(k, o, v);
        }
    }

    // -----------------------------------------------------------------------
    // Vue Câbles
    // -----------------------------------------------------------------------
    fn rt_bay(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 6.0, hex(0x17181A));
        p.rect_stroke(r, 6.0, Stroke::new(1.0, hex(0x26282B)), egui::StrokeKind::Inside);
        let inner = Rect::from_min_max(r.min + vec2(0.0, 14.0), r.max - vec2(0.0, 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().id_salt("rt_bay").auto_shrink([false, false]).show(ui, |ui| {
                self.rt_patch(ui, inner.width(), inner.height(), actions);
            });
        });
    }

    /// La baie de câblage : entrées de la carte, racks, sorties.
    fn rt_patch(&mut self, ui: &mut egui::Ui, w: f32, min_h: f32, actions: &mut Vec<Action>) {
        let (ins, outs) = self.route_nodes(self.route_all);
        let n = self.rack.chains.len().min(self.rack.session.racks.len());
        let racks = self.rack.session.racks.clone();
        let (n_in, n_out) = self.channel_counts();
        let running = self.rack.engine.running.is_some();
        let sr = self.sample_rate();
        let align = self.rack.session.align_outputs;

        // Colonnes (maquette : 250, 360, 290 sur 1458).
        let in_w = (w * 0.171).clamp(190.0, 250.0);
        let rack_w = (w * 0.247).clamp(260.0, 360.0);
        let out_w = (w * 0.199).clamp(220.0, 290.0);
        let x_in = 24.0;
        let x_out = w - 18.0 - out_w;
        let x_rack = x_in + in_w + ((x_out - x_in - in_w - rack_w) * 0.55).max(40.0);

        // Hauteurs (centres) : racks en colonne, entrées et sorties au plus près de leurs racks.
        let rack_y: Vec<f32> = (0..n).map(|k| 62.0 + k as f32 * RACK_STEP).collect();
        let mut want_in: Vec<(f32, usize)> = ins
            .iter()
            .enumerate()
            .map(|(i, io)| {
                let ys: Vec<f32> = (0..n).filter(|k| (racks[*k].in_l, racks[*k].in_r) == *io).map(|k| rack_y[k]).collect();
                (if ys.is_empty() { UNUSED } else { ys.iter().sum::<f32>() / ys.len() as f32 }, i)
            })
            .collect();
        let in_y = spread(&mut want_in, 24.0 + IN_H / 2.0, IN_H + 24.0);
        let mut want_out: Vec<(f32, usize)> = outs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let ys: Vec<f32> = (0..n).filter(|k| racks[*k].outs.contains(o)).map(|k| rack_y[k]).collect();
                (if ys.is_empty() { UNUSED } else { ys.iter().sum::<f32>() / ys.len() as f32 }, i)
            })
            .collect();
        let out_y = spread(&mut want_out, 24.0 + OUT_H / 2.0, OUT_H + 26.0);
        let content = rack_y.last().map_or(24.0, |y| y + RACK_H / 2.0)
            .max(in_y.iter().fold(0.0f32, |a, y| a.max(*y + IN_H / 2.0)))
            .max(out_y.iter().fold(0.0f32, |a, y| a.max(*y + OUT_H / 2.0)));
        let buttons_y = (content + 30.0).max(min_h - 42.0);
        let h = (buttons_y + 32.0 + 10.0).max(min_h);

        let (board, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter().clone();
        let o0 = board.min.to_vec2();
        for (x, t) in [(x_in, "ENTRÉES DE LA CARTE"), (x_rack, "RACKS"), (x_out, "SORTIES")] {
            p.text(pos2(x, 7.0) + o0, Align2::LEFT_CENTER, t, caps(12.0), SEC_INK);
        }
        let in_rect = |i: usize| Rect::from_center_size(pos2(x_in + in_w / 2.0, in_y[i]) + o0, vec2(in_w, IN_H));
        let rack_rect = |k: usize| Rect::from_center_size(pos2(x_rack + rack_w / 2.0, rack_y[k]) + o0, vec2(rack_w, RACK_H));
        let out_rect = |j: usize| Rect::from_center_size(pos2(x_out + out_w / 2.0, out_y[j]) + o0, vec2(out_w, OUT_H));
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
            let live = cfg.on && !cfg.mute;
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
        let hovered = bg.hover_pos().and_then(|hp| cables.iter().rev().find(|(_, pts, _, _)| near(pts, hp, 7.0)).map(|c| c.0));
        if bg.clicked() {
            self.route_sel = hovered;
        }
        if hovered.is_some() {
            bg.hint("Clic : choisir ce câble (en bas : son niveau, son retard, le retirer)");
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

        let meters: std::collections::HashMap<u64, (f32, f32)> = self.rack_meters.iter().map(|(id, m)| (*id, widgets::loudest(m[0].bar(), m[1].bar()))).collect();
        let mut port_hits: Vec<(Rect, Port)> = Vec::new();
        let mut drag_start: Option<Port> = None;
        let mut jacks: Vec<(Pos2, Option<Color32>)> = Vec::new();

        // Entrées de la carte.
        for (i, (l, r)) in ins.iter().enumerate() {
            let rr = in_rect(i);
            let users: Vec<usize> = (0..n).filter(|k| (racks[*k].in_l, racks[*k].in_r) == (*l, *r)).collect();
            let absent = running && (*l).max(*r) >= n_in;
            let resp = ui.interact(rr, egui::Id::unique(("rt_in", *l, *r)), Sense::click_and_drag());
            ua::dark_panel(&p, rr);
            if resp.hovered() {
                p.rect_filled(rr, 6.0, Color32::from_white_alpha(6));
            }
            let (num, kind) = input_label(*l, *r);
            let y1 = rr.center().y - 12.0;
            p.text(pos2(rr.left() + 14.0, y1), Align2::LEFT_CENTER, format!("Entrée {num}"), FontId::new(17.0, strong()), ua::INK_D);
            let (kt, kc) = if absent { ("ABSENTE", ua::RED_INK) } else { (if kind == "mono" { "MONO" } else { "STÉRÉO" }, ua::INK_D2) };
            p.text(pos2(rr.right() - 30.0, y1), Align2::RIGHT_CENTER, kt, caps(11.0), kc);
            let lv = users.iter().filter_map(|k| meters.get(&racks[*k].id)).fold(widgets::NO_LEVEL, |a, b| widgets::loudest(a, *b));
            ua::hmeter(&p, Rect::from_min_size(pos2(rr.left() + 14.0, rr.center().y + 10.0), vec2(rr.width() - 60.0, 8.0)), &[lv], false);
            if resp.drag_started() {
                drag_start = Some(Port::Input(*l, *r));
            }
            resp.hint(if users.is_empty() { "Entrée libre : tire un câble vers l'entrée d'un rack" } else { "Tire un câble vers un rack pour qu'il écoute cette entrée" });
            port_hits.push((rr.expand(8.0), Port::Input(*l, *r)));
            jacks.push((rr.right_center(), None));
        }

        // Racks.
        for (k, cfg) in racks.iter().enumerate().take(n) {
            let rr = rack_rect(k);
            let c = rack_color(cfg.color);
            let resp = ui.interact(rr, egui::Id::unique(("rt_rack", cfg.id)), Sense::click_and_drag());
            silver_card(&p, rr);
            let bar_c = if cfg.on { c } else { ua::lerp(c, hex(0x8A8D92), 0.6) };
            p.rect_filled(Rect::from_min_size(rr.min, vec2(10.0, RACK_H)), CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, bar_c);
            let (st, stc) = match rack_state(cfg) {
                ("", _) => ("ON", ua::GREEN),
                ("ÉTEINT", _) => ("ÉTEINT", hex(0x5C6066)),
                other => other,
            };
            let tf = caps(11.0);
            let tw = p.layout_no_wrap(st.to_string(), tf.clone(), stc).size().x + 16.0;
            let tag = Rect::from_min_size(pos2(rr.right() - 28.0 - tw, rr.center().y - 10.0), vec2(tw, 20.0));
            p.rect_filled(tag, 3.0, hex(0x1B1C1E));
            p.text(tag.center(), Align2::CENTER_CENTER, st, tf, stc);
            let nf = FontId::new(18.0, strong());
            let tx = rr.left() + 22.0;
            p.text(pos2(tx, rr.center().y - 10.0), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, tag.left() - tx - 10.0), nf, ua::INK_S);
            let ch = &self.rack.chains[k];
            let plugs = ch.plugins.len();
            let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
            let mut info = format!("{plugs} plugin{} · latence {}", if plugs > 1 { "s" } else { "" }, ms(ch.latency, sr));
            if added > 0 && align {
                info += &format!(" · +{}", ms(added, sr));
            }
            let inf = caps(12.0);
            p.text(pos2(tx, rr.center().y + 13.0), Align2::LEFT_CENTER, fit(&p, &info, &inf, tag.left() - tx - 10.0), inf, ua::INK_S2);
            if !cfg.on {
                p.rect_filled(rr, 5.0, Color32::from_black_alpha(45));
            }
            if resp.hovered() {
                p.rect_filled(rr, 5.0, Color32::from_white_alpha(22));
            }
            if resp.drag_started() {
                let side = resp.interact_pointer_pos().is_none_or(|pp| pp.x < rr.center().x);
                drag_start = Some(if side { Port::RackIn(k) } else { Port::RackOut(k) });
            }
            if resp.clone().hint("Tire depuis la gauche pour changer d'entrée, depuis la droite pour ajouter une sortie · clic : ouvrir ce rack").clicked() {
                actions.push(Action::SelectRack(k));
                self.view = super::View::Rack;
            }
            resp.context_menu(|ui| self.rack_menu(ui, k, actions));
            port_hits.push((Rect::from_min_max(rr.min - vec2(8.0, 8.0), pos2(rr.center().x, rr.bottom() + 8.0)), Port::RackIn(k)));
            port_hits.push((Rect::from_min_max(pos2(rr.center().x, rr.top() - 8.0), rr.max + vec2(8.0, 8.0)), Port::RackOut(k)));
            jacks.push((rr.left_center(), Some(bar_c)));
            jacks.push((rr.right_center(), Some(bar_c)));
        }
        if n == 0 {
            p.text(pos2(x_rack, 62.0) + o0, Align2::LEFT_CENTER, "Aucun rack : crée-le dans la page Rack", regular(15.0), ua::INK_D2);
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
            // Puces des racks qui y arrivent : trois au plus, puis « + N ».
            let cf = FontId::new(12.0, strong());
            let x_left = rr.left() + 30.0;
            let x_right = rr.right() - 14.0;
            let mut chips: Vec<(Pos2, String, Color32)> = Vec::new();
            let (mut cx, mut line) = (x_left, 0usize);
            let mut shown = 0;
            for k in feeders.iter().take(3) {
                let label = fit(&p, &racks[*k].name, &cf, 110.0);
                let cw = 12.0 + p.layout_no_wrap(label.clone(), cf.clone(), CHIP_INK).size().x;
                if cx + cw > x_right && cx > x_left {
                    if line == 1 {
                        break;
                    }
                    line += 1;
                    cx = x_left;
                }
                chips.push((pos2(cx, line as f32), label, rack_color(racks[*k].color)));
                cx += cw + 12.0;
                shown += 1;
            }
            let more = feeders.len() - shown;
            let mut more_at = None;
            if more > 0 {
                let mw = p.layout_no_wrap(format!("+ {more}"), regular(12.0), SEC_INK).size().x;
                if cx + mw > x_right && line == 0 {
                    line = 1;
                    cx = x_left;
                }
                more_at = Some(pos2(cx, line as f32));
            }
            let lines = if feeders.is_empty() { 0 } else { line + 1 };
            let block = 20.0 + 9.0 + lines as f32 * 17.0 + (lines.max(1) - 1) as f32 * 4.0 + if lines > 0 { 9.0 } else { 0.0 } + 8.0;
            let top = rr.center().y - block / 2.0;
            let code_r = {
                let cw = p.layout_no_wrap(code.clone(), caps(12.0), ua::LCD).size().x + 12.0;
                Rect::from_min_size(pos2(x_left, top), vec2(cw, 20.0))
            };
            ua::lcd(&p, code_r, &code, ua::LCD, 12.0, false);
            let (note, nc) = if absent {
                ("ABSENTE", ua::RED_INK)
            } else if feeders.is_empty() {
                ("AUCUN RACK", ua::RED_INK)
            } else if feeders.len() > 1 && align {
                ("ALIGNÉE", ua::GREEN)
            } else {
                ("", ua::GREEN)
            };
            let note_x = if note.is_empty() { x_right } else { p.text(pos2(x_right, code_r.center().y), Align2::RIGHT_CENTER, note, caps(11.0), nc).left() - 8.0 };
            let nf = FontId::new(16.0, strong());
            p.text(pos2(code_r.right() + 8.0, code_r.center().y), Align2::LEFT_CENTER, fit(&p, &name, &nf, note_x - code_r.right() - 8.0), nf, ua::INK_D);
            let chips_top = code_r.bottom() + 9.0;
            for (at, label, col) in chips {
                let y = chips_top + at.y * 21.0 + 8.5;
                ua::led(&p, pos2(at.x + 3.5, y), 3.5, col, true);
                p.text(pos2(at.x + 12.0, y), Align2::LEFT_CENTER, label, cf.clone(), CHIP_INK);
            }
            if let Some(at) = more_at {
                p.text(pos2(at.x, chips_top + at.y * 21.0 + 8.5), Align2::LEFT_CENTER, format!("+ {more}"), regular(12.0), SEC_INK);
            }
            let my = chips_top + lines as f32 * 21.0 + if lines > 0 { 5.0 } else { 0.0 };
            let lv = self.out_meters.get(&(o.l, o.r)).map_or(widgets::NO_LEVEL, |m| widgets::loudest(m[0].bar(), m[1].bar()));
            ua::hmeter(&p, Rect::from_min_size(pos2(x_left, my), vec2(rr.right() - 14.0 - x_left - 36.0, 8.0)), &[lv], false);
            if resp.drag_started() {
                drag_start = Some(Port::Output(*o));
            }
            let who: Vec<&str> = feeders.iter().map(|k| racks[*k].name.as_str()).collect();
            resp.hint(if feeders.is_empty() {
                format!("{name} : rien n'arrive ici · tire un câble depuis la droite d'un rack")
            } else {
                format!("{name} ({}) : {} · tire un câble vers un rack pour qu'il sorte aussi ici", self.out_desc(o), who.join(", "))
            });
            port_hits.push((rr.expand(8.0), Port::Output(*o)));
            jacks.push((rr.left_center(), None));
        }
        for (c, ring) in jacks {
            ua::jack(&p, c, ring);
        }

        // Montrer une autre entrée, une autre sortie.
        let b1 = Rect::from_min_size(pos2(x_in, buttons_y) + o0, vec2(in_w, 32.0));
        let b2 = Rect::from_min_size(pos2(x_out, buttons_y) + o0, vec2(out_w, 32.0));
        let r1 = ua::button(ui, b1, egui::Id::unique("rt_add_in"), Label::Text("+ AUTRE ENTRÉE"), None, LIT_INK, true, 12.0).hint("Montrer une autre entrée de la carte, pour y brancher un rack");
        let r2 = ua::button(ui, b2, egui::Id::unique("rt_add_out"), Label::Text("+ AUTRE SORTIE"), None, LIT_INK, true, 12.0).hint("Montrer une autre sortie de la carte");
        self.rt_add_input(&r1, &ins);
        self.rt_add_output(&r2, &outs);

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
            self.route_sel = None;
        }
        if let Some(from) = self.route_drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if !ui.input(|i| i.pointer.primary_down()) {
                self.route_drag = None;
                let target = pointer.and_then(|pp| port_hits.iter().find(|(r, port)| r.contains(pp) && link(from, *port).is_some()).map(|h| h.1));
                if let Some((k, input, out)) = target.and_then(|t| link(from, t)) {
                    let cfg = &self.rack.session.racks[k];
                    let mut outs = cfg.outs.clone();
                    if let Some(o) = out {
                        if !outs.contains(&o) {
                            outs = toggle_out(&outs, o);
                        }
                    }
                    let input = input.unwrap_or((cfg.in_l, cfg.in_r));
                    // L'ancienne entrée reste à l'écran, libre, pour y revenir.
                    let old = (cfg.in_l, cfg.in_r);
                    if input != old && !self.route_extra_in.contains(&old) {
                        self.route_extra_in.push(old);
                    }
                    if input != (cfg.in_l, cfg.in_r) || outs != cfg.outs {
                        actions.push(Action::SetRoute(k, input, outs));
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Panneaux du bas
    // -----------------------------------------------------------------------
    fn rt_align_panel(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().with_clip_rect(r);
        ua::dark_panel(&p, r);
        let inner = r.shrink2(vec2(16.0, 14.0));
        let align = self.rack.session.align_outputs;
        let sw = Rect::from_min_size(inner.min, vec2(62.0, 30.0));
        let tip = "Allumé : les racks rapides attendent le plus lent de la même sortie · éteint : chaque rack sort au plus tôt (retours de scène)";
        if ua::switch(ui, sw, egui::Id::unique("rt_align"), align).hint(tip).clicked() {
            actions.push(Action::SetAlign(!align));
        }
        p.text(pos2(sw.right() + 12.0, sw.center().y), Align2::LEFT_CENTER, "Aligner les sorties", FontId::new(17.0, strong()), ua::INK_D);
        let text = if align {
            "Sur une même sortie, les racks rapides attendent le plus lent : tout arrive ensemble, sans effet de peigne."
        } else {
            "Chaque rack sort au plus tôt, sans attendre les autres : utile pour les retours de scène."
        };
        let g = para(&p, text, 14.0, SOFT, inner.width());
        p.galley(pos2(inner.left(), sw.bottom() + 8.0), g, SOFT);

        // Alerte seulement quand rien ne s'entend.
        let racks = &self.rack.session.racks;
        if !racks.is_empty() && racks.iter().all(|r| r.outs.is_empty()) {
            let t = "Aucun rack n'est branché sur une sortie : on n'entend rien.";
            let y = inner.bottom() - 8.0;
            ua::led(&p, pos2(inner.left() + 5.0, y), 4.5, ua::RED, true);
            let f = regular(13.0);
            p.text(pos2(inner.left() + 18.0, y), Align2::LEFT_CENTER, fit(&p, t, &f, inner.width() - 18.0), f, ua::INK_D);
        }
    }

    /// Le câble choisi dans la vue Câbles : son niveau, son retard, le retirer.
    fn rt_cable_panel(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().with_clip_rect(r);
        ua::dark_panel(&p, r);
        let inner = r.shrink2(vec2(16.0, 14.0));
        section(&p, Rect::from_min_size(inner.min, vec2(inner.width(), 16.0)), "CÂBLE CHOISI", "");
        let sr = self.sample_rate();
        let sel = self.route_sel.filter(|c| match c {
            Cable::In(k) => *k < self.rack.chains.len().min(self.rack.session.racks.len()),
            Cable::Out(k, o) => *k < self.rack.chains.len() && self.rack.session.racks.get(*k).is_some_and(|r| r.outs.contains(o)),
        });
        if sel.is_none() {
            self.route_sel = None;
        }
        let ly = inner.top() + 16.0 + 10.0 + 11.0;
        let tf = FontId::new(16.0, strong());
        let wells_r = Rect::from_min_size(pos2(inner.left(), ly + 11.0 + 10.0), vec2(inner.width(), 48.0));
        let ww = (wells_r.width() - 8.0) / 2.0;
        let w1 = Rect::from_min_size(wells_r.min, vec2(ww, 48.0));
        let w2 = w1.translate(vec2(ww + 8.0, 0.0));
        let well = |p: &Painter, r: Rect, k: &str, v: &str, color: Color32| {
            ua::well(p, r, false);
            p.text(r.left_top() + vec2(8.0, 14.0), Align2::LEFT_CENTER, k, caps(11.0), hex(0x7C8086));
            let f = FontId::new(14.0, strong());
            p.text(r.left_top() + vec2(8.0, 34.0), Align2::LEFT_CENTER, fit(p, v, &f, r.width() - 16.0), f, color);
        };
        let mut can_remove = false;
        match sel {
            None => {
                p.text(pos2(inner.left(), ly), Align2::LEFT_CENTER, "Aucun câble choisi", tf, SEC_INK);
                well(&p, w1, "NIVEAU", "—", hex(0x5C6066));
                well(&p, w2, "RETARD AJOUTÉ", "—", hex(0x5C6066));
                ui.interact(Rect::from_min_max(pos2(inner.left(), ly - 11.0), wells_r.max), egui::Id::unique("rt_sel_none"), Sense::hover()).hint("Clique un câble dans la baie pour le choisir");
            }
            Some(Cable::In(k)) => {
                let cfg = &self.rack.session.racks[k];
                let (num, kind) = input_label(cfg.in_l, cfg.in_r);
                ua::led(&p, pos2(inner.left() + 5.0, ly), 5.0, rack_color(cfg.color), true);
                p.text(pos2(inner.left() + 18.0, ly), Align2::LEFT_CENTER, fit(&p, &format!("Entrée {num} › {}", cfg.name), &tf, inner.width() - 18.0), tf, ua::INK_D);
                well(&p, w1, "ENTRÉE", &format!("Entrée {num} · {kind}"), ua::LCD);
                well(&p, w2, "LATENCE DU RACK", &ms(self.rack.chains[k].latency, sr), ua::LCD);
                ui.interact(w1, egui::Id::unique("rt_sel_in"), Sense::hover()).hint("Un rack écoute une seule entrée : pour la changer, tire un câble depuis une autre entrée");
            }
            Some(Cable::Out(k, o)) => {
                let cfg = self.rack.session.racks[k].clone();
                let ch = &self.rack.chains[k];
                let oname = self.out_name(&o);
                ua::led(&p, pos2(inner.left() + 5.0, ly), 5.0, rack_color(cfg.color), true);
                p.text(pos2(inner.left() + 18.0, ly), Align2::LEFT_CENTER, fit(&p, &format!("{} › {oname}", cfg.name), &tf, inner.width() - 18.0), tf, ua::INK_D);
                let j = cfg.outs.iter().position(|x| *x == o).unwrap_or(0);
                let added = ch.delays.get(j).copied().unwrap_or(0);
                // Niveau : réglable en glissant, comme les afficheurs de la console.
                let mut v = cfg.out_db(&o);
                let (mut changed, lresp) = ua::drag_db(ui, w1, egui::Id::unique(("rt_sel_level", cfg.id, o.l, o.r)), &mut v, -60.0, 12.0);
                if lresp.double_clicked() {
                    v = 0.0;
                    changed = true;
                }
                well(&p, w1, "NIVEAU", &send_text(v), ua::LCD);
                if lresp.hovered() || lresp.dragged() {
                    p.rect_stroke(w1, 3.0, Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
                }
                lresp.hint("Niveau envoyé vers cette sortie : glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
                if changed {
                    self.rack.set_out_level(k, o, v);
                }
                well(&p, w2, "RETARD AJOUTÉ", &ms(added, sr), ua::LCD);
                ui.interact(w2, egui::Id::unique("rt_sel_delay"), Sense::hover()).hint(if self.rack.session.align_outputs && added > 0 {
                    "Retard ajouté pour que ce rack arrive en même temps que le plus lent de la sortie"
                } else {
                    "Aucun retard ajouté sur ce câble"
                });
                can_remove = true;
            }
        }
        let by = wells_r.bottom() + 10.0;
        let rm = Rect::from_min_size(pos2(inner.right() - 130.0, by), vec2(130.0, 30.0));
        let all = Rect::from_min_max(pos2(inner.left(), by), pos2(rm.left() - 6.0, by + 30.0));
        let label = "VOIR TOUTES LES ENTRÉES ET SORTIES";
        let size = caps_fit(&p, label, all.width() - 14.0, 11.0);
        let tip = if self.route_all { "Allumé : tous les canaux de la carte sont montrés · clic : seulement ceux qui servent" } else { "Montrer tous les canaux de la carte, même ceux qui ne servent pas" };
        if ua::button(ui, all, egui::Id::unique("rt_all"), Label::Text(label), self.route_all.then_some(LIT), LIT_INK, true, size).hint(tip).clicked() {
            self.route_all = !self.route_all;
        }
        let rresp = dark_button(ui, rm, egui::Id::unique("rt_unplug"), "RETIRER LE CÂBLE", can_remove, 11.0);
        if let (true, Some(Cable::Out(k, o))) = (can_remove, sel) {
            if rresp.hint("Ce rack ne sortira plus ici").clicked() {
                let cfg = &self.rack.session.racks[k];
                let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o).collect();
                actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                self.route_sel = None;
            }
        } else {
            rresp.hint(if matches!(sel, Some(Cable::In(_))) { "Un rack écoute toujours une entrée : tire un câble depuis une autre pour la changer" } else { "Choisis d'abord un câble vers une sortie" });
        }
    }
}

/// Ligne d'un menu : un nom à gauche, une précision à droite. Vrai si cliquée.
pub(super) fn menu_row(ui: &mut egui::Ui, name: &str, detail: &str) -> bool {
    let w = ui.available_width();
    let (rr, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rr, 4.0, hex(0x3A3D42));
    }
    p.text(rr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, FontId::new(14.0, strong()), ua::LCD);
    let f = regular(12.0);
    p.text(rr.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, fit(p, detail, &f, w * 0.5), f, SEC_INK);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::{link, send_text, spread, Port};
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
        let ys = spread(&mut w, 50.0, 70.0);
        assert_eq!(ys, vec![100.0, 170.0, 400.0]);
        let mut w = vec![(super::UNUSED, 0), (100.0, 1), (super::UNUSED, 2)];
        assert_eq!(spread(&mut w, 50.0, 70.0), vec![170.0, 100.0, 240.0], "les entrées libres viennent à la suite");
    }

    #[test]
    fn send_level_reads_like_the_mockup() {
        assert_eq!(send_text(0.0), "0,0 dB");
        assert_eq!(send_text(0.02), "0,0 dB");
        assert_eq!(send_text(-6.0), "−6,0 dB");
    }
}
