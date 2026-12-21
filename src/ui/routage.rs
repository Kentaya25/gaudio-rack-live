//! Routage (direction Régie) : des câbles des entrées de la carte vers les racks, puis des
//! racks vers les sorties (carte ou Micro Windows). On tire un câble d'un point à un autre
//! pour brancher ; on clique un câble pour le choisir, le retirer ou voir son retard.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Pos2, Rect, Sense, Stroke, UiBuilder};

use super::racks::{fit, ms};
use super::regie::{cap, hbar, small_button};
use super::{Action, App};
use crate::session::OutPair;
use crate::ui::theme::*;
use crate::ui::widgets::{Hint, MeterState};

/// Un point de branchement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Port {
    /// Sortie d'une entrée de la carte (canal gauche, canal droit).
    Input(usize, usize),
    /// Entrée du rack `k`.
    RackIn(usize),
    /// Sortie du rack `k`.
    RackOut(usize),
    /// Une sortie (carte ou Micro Windows).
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
    (0..=32).map(|i| bezier(a, b, i as f32 / 32.0)).collect()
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
    if l == r {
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

impl App {
    pub(super) fn routing(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(18.0, 14.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt("routage").auto_shrink([false, false]).show(&mut child, |ui| {
            let w = ui.available_width();
            let (head, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            let p = ui.painter();
            p.text(head.left_center(), Align2::LEFT_CENTER, "Routage", FontId::new(24.0, strong()), INK);
            p.text(
                head.left_center() + vec2(118.0, 2.0),
                Align2::LEFT_CENTER,
                "Tire un câble d'un point à un autre pour brancher · clique un câble pour le choisir ou le retirer",
                FontId::new(13.0, egui::FontFamily::Proportional),
                INK_DIM,
            );
            ui.add_space(8.0);
            self.patch(ui, w, actions);
            ui.add_space(14.0);
            self.routing_panels(ui, w, actions);
        });
    }

    /// Entrées et sorties à montrer : celles qui servent, celles qu'on vient d'ajouter, ou toutes.
    fn route_nodes(&self) -> (Vec<(usize, usize)>, Vec<OutPair>) {
        let (n_in, n_out) = self.channel_counts();
        let racks = &self.rack.session.racks;
        let mut ins: Vec<(usize, usize)> = Vec::new();
        for r in racks {
            if !ins.contains(&(r.in_l, r.in_r)) {
                ins.push((r.in_l, r.in_r));
            }
        }
        for i in &self.route_extra_in {
            if !ins.contains(i) {
                ins.push(*i);
            }
        }
        let mut outs: Vec<OutPair> = Vec::new();
        if self.route_all {
            for j in 0..n_in {
                if !ins.contains(&(j, j)) && !ins.iter().any(|(l, r)| *l == j || *r == j) {
                    ins.push((j, j));
                }
            }
            outs.extend((0..n_out.div_ceil(2).min(16)).map(|j| OutPair { l: 2 * j, r: (2 * j + 1).min(n_out.max(1) - 1) }));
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
        for m in &self.rack.micros {
            let o = OutPair::micro(m.info.place);
            if !outs.contains(&o) {
                outs.push(o);
            }
        }
        if outs.is_empty() {
            outs.push(OutPair { l: 0, r: 1.min(n_out.max(1) - 1) });
        }
        // Les sorties de la carte d'abord, dans l'ordre des canaux ; les Micros Windows ensuite.
        outs.sort_by_key(|o| (o.micro_place().is_some(), o.l, o.r));
        (ins, outs)
    }

    /// Le tableau de câblage.
    fn patch(&mut self, ui: &mut egui::Ui, w: f32, actions: &mut Vec<Action>) {
        let (ins, outs) = self.route_nodes();
        let n = self.rack.chains.len();
        let racks = self.rack.session.racks.clone();
        let (n_in, n_out) = self.channel_counts();
        let running = self.rack.engine.running.is_some();
        let sr = self.sample_rate();

        // Colonnes.
        let pad = 22.0;
        let in_w = (w * 0.19).clamp(170.0, 290.0);
        let rack_w = (w * 0.24).clamp(210.0, 360.0);
        let out_w = (w * 0.22).clamp(190.0, 340.0);
        let (in_h, rack_h, out_h) = (60.0, 74.0, 78.0);
        let step = 90.0;
        let top = 56.0;

        // Hauteurs : racks en colonne, entrées et sorties au plus près de leurs racks.
        let rack_y: Vec<f32> = (0..n).map(|k| top + k as f32 * step).collect();
        let mut want_in: Vec<(f32, usize)> = ins
            .iter()
            .enumerate()
            .map(|(i, io)| {
                let ys: Vec<f32> = (0..n).filter(|k| (racks[*k].in_l, racks[*k].in_r) == *io).map(|k| rack_y[k] + (rack_h - in_h) / 2.0).collect();
                (if ys.is_empty() { UNUSED } else { ys.iter().sum::<f32>() / ys.len() as f32 }, i)
            })
            .collect();
        let in_y = spread(&mut want_in, top + 44.0, in_h + 12.0);
        let mut want_out: Vec<(f32, usize)> = outs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let ys: Vec<f32> = (0..n).filter(|k| racks[*k].outs.contains(o)).map(|k| rack_y[k] + (rack_h - out_h) / 2.0).collect();
                (if ys.is_empty() { UNUSED } else { ys.iter().sum::<f32>() / ys.len() as f32 }, i)
            })
            .collect();
        let out_y = spread(&mut want_out, top, out_h + 12.0);
        let bottom = rack_y.last().map_or(top, |y| y + rack_h + 56.0)
            .max(in_y.iter().fold(0.0f32, |a, y| a.max(*y)) + in_h + 64.0)
            .max(out_y.iter().fold(0.0f32, |a, y| a.max(*y)) + out_h + 64.0);

        let (board, _) = ui.allocate_exact_size(vec2(w, bottom), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(board, 16.0, PANEL_BOTTOM);
        let x_in = board.left() + pad;
        let x_out = board.right() - pad - out_w;
        let x_rack = board.left() + pad + in_w + ((x_out - (board.left() + pad + in_w)) - rack_w) / 2.0;
        cap(&p, pos2(x_in, board.top() + 22.0), Align2::LEFT_CENTER, "Entrées de la carte");
        cap(&p, pos2(x_rack, board.top() + 22.0), Align2::LEFT_CENTER, "Racks");
        cap(&p, pos2(x_out, board.top() + 22.0), Align2::LEFT_CENTER, "Sorties");

        let in_rect = |i: usize| Rect::from_min_size(pos2(x_in, board.top() + in_y[i]), vec2(in_w, in_h));
        let rack_rect = |k: usize| Rect::from_min_size(pos2(x_rack, board.top() + rack_y[k]), vec2(rack_w, rack_h));
        let out_rect = |j: usize| Rect::from_min_size(pos2(x_out, board.top() + out_y[j]), vec2(out_w, out_h));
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
        for (k, cfg) in racks.iter().enumerate() {
            let c = rack_color(cfg.color);
            if let (Some(a), Some(b)) = (port_pos(Port::Input(cfg.in_l, cfg.in_r)), port_pos(Port::RackIn(k))) {
                cables.push((Cable::In(k), cable_points(a, b), c, cfg.on));
            }
            for o in &cfg.outs {
                if let (Some(a), Some(b)) = (port_pos(Port::RackOut(k)), port_pos(Port::Output(*o))) {
                    cables.push((Cable::Out(k, *o), cable_points(a, b), c, cfg.on && !cfg.mute));
                }
            }
        }
        // Clic sur un câble : le choisir. Les cartes, posées par-dessus, gardent leurs clics.
        let bg = ui.interact(board, egui::Id::unique("route_board"), Sense::click());
        let hovered = bg.hover_pos().and_then(|hp| cables.iter().rev().find(|(_, pts, _, _)| near(pts, hp, 6.0)).map(|c| c.0));
        if bg.clicked() {
            self.route_sel = hovered;
        }
        if hovered.is_some() {
            bg.hint("Clic : choisir ce câble (en bas : son retard, le retirer)");
        }
        for (cable, pts, c, live) in &cables {
            let sel = self.route_sel == Some(*cable) || hovered == Some(*cable);
            if sel {
                p.add(egui::Shape::line(pts.clone(), Stroke::new(7.0, Color32::WHITE)));
            }
            if *live {
                p.add(egui::Shape::line(pts.clone(), Stroke::new(3.0, *c)));
            } else {
                p.add(egui::Shape::dashed_line(pts, Stroke::new(3.0, c.gamma_multiply(0.5)), 6.0, 7.0));
            }
        }

        // Câble en cours de tirage.
        let pointer = ui.ctx().pointer_latest_pos();
        if let (Some(from), Some(pp)) = (self.route_drag, pointer) {
            if let Some(a) = port_pos(from) {
                let pts = if matches!(from, Port::Input(..) | Port::RackOut(_)) { cable_points(a, pp) } else { cable_points(pp, a) };
                p.add(egui::Shape::line(pts, Stroke::new(3.0, INK)));
            }
        }

        // Niveau d'entrée de chaque rack (le plus fort des deux canaux).
        let meters: std::collections::HashMap<u64, (f32, f32)> =
            self.rack_meters.iter().map(|(id, m)| (*id, (m[0].level.max(m[1].level), m[0].hold.max(m[1].hold)))).collect();
        let mut port_hits: Vec<(Rect, Port)> = Vec::new();
        let mut drag_start: Option<Port> = None;

        // Entrées.
        for (i, (l, r)) in ins.iter().enumerate() {
            let rr = in_rect(i);
            let users: Vec<usize> = (0..n).filter(|k| (racks[*k].in_l, racks[*k].in_r) == (*l, *r)).collect();
            let absent = running && l.max(r) >= &n_in;
            let resp = ui.interact(rr, egui::Id::unique(("route_in", *l, *r)), Sense::click_and_drag());
            p.rect_filled(rr, 12.0, if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
            if absent {
                p.rect_stroke(rr, 12.0, Stroke::new(1.5, LED_RED), egui::StrokeKind::Inside);
            }
            let (num, kind) = input_label(*l, *r);
            p.text(rr.left_top() + vec2(14.0, 20.0), Align2::LEFT_CENTER, format!("Entrée {num}"), FontId::new(16.0, strong()), INK);
            p.text(rr.right_top() + vec2(-14.0, 20.0), Align2::RIGHT_CENTER, if absent { "absente" } else { kind }, FontId::new(13.0, egui::FontFamily::Proportional), if absent { RED_INK } else { INK_FAINT });
            let mut st = MeterState::default();
            for k in &users {
                if let Some((lv, hd)) = meters.get(&racks[*k].id) {
                    st.level = st.level.max(*lv);
                    st.hold = st.hold.max(*hd);
                }
            }
            if users.is_empty() {
                st.level = -120.0;
                st.hold = -120.0;
            }
            hbar(&p, Rect::from_min_size(rr.left_top() + vec2(14.0, 40.0), vec2(in_w - 28.0, 4.0)), &st);
            if resp.drag_started() {
                drag_start = Some(Port::Input(*l, *r));
            }
            resp.hint(if users.is_empty() { "Entrée libre : tire un câble vers l'entrée d'un rack" } else { "Tire un câble vers un rack pour qu'il écoute cette entrée" });
            port_hits.push((rr.expand(6.0), Port::Input(*l, *r)));
            p.circle_filled(rr.right_center(), 6.0, CHASSIS_DEEP);
            p.circle_stroke(rr.right_center(), 6.0, Stroke::new(2.5, INK));
        }
        // Autre entrée.
        let add_in = Rect::from_min_size(pos2(x_in, board.bottom() - 48.0), vec2(in_w, 34.0));
        let ar = ui.interact(add_in, egui::Id::unique("route_add_in"), Sense::click());
        p.add(egui::Shape::dashed_line(&[add_in.left_top(), add_in.right_top(), add_in.right_bottom(), add_in.left_bottom(), add_in.left_top()], Stroke::new(1.0, if ar.hovered() { INK_DIM } else { TICK }), 5.0, 4.0));
        p.text(add_in.center(), Align2::CENTER_CENTER, "+ Autre entrée", FontId::new(13.0, strong()), if ar.hovered() { INK } else { INK_DIM });
        egui::Popup::menu(&ar).show(|ui| {
            ui.label(egui::RichText::new("Mono").color(INK_DIM));
            for c in 0..n_in.max(2) {
                if !ins.contains(&(c, c)) && ui.button(format!("Entrée {}", c + 1)).clicked() {
                    self.route_extra_in.push((c, c));
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("Stéréo").color(INK_DIM));
            for j in 0..n_in.max(2) / 2 {
                let io = (2 * j, 2 * j + 1);
                if !ins.contains(&io) && ui.button(format!("Entrées {}-{}", io.0 + 1, io.1 + 1)).clicked() {
                    self.route_extra_in.push(io);
                }
            }
        });
        ar.hint("Montrer une autre entrée de la carte, pour y brancher un rack");

        // Racks.
        for (k, cfg) in racks.iter().enumerate() {
            let rr = rack_rect(k);
            let c = rack_color(cfg.color);
            let resp = ui.interact(rr, egui::Id::unique(("route_rack", cfg.id)), Sense::click_and_drag());
            let dim = !cfg.on;
            p.rect_filled(rr, 12.0, if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
            p.rect_filled(Rect::from_min_max(pos2(rr.left(), rr.top() + 12.0), pos2(rr.left() + 4.0, rr.bottom() - 12.0)), egui::CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, if dim { c.gamma_multiply(0.45) } else { c });
            // Une étiquette seulement quand l'état sort de l'ordinaire.
            let tag = if !cfg.on {
                Some(("Éteint", EDGE_STRONG, INK))
            } else if cfg.mute {
                Some(("Muet", LED_RED, Color32::WHITE))
            } else if cfg.solo {
                Some(("Solo", LED_AMBER, CHASSIS_DEEP))
            } else {
                None
            };
            let mut chip = Rect::from_min_size(pos2(rr.right() - 14.0, rr.top() + 13.0), vec2(0.0, 22.0));
            if let Some((state, chip_bg, chip_ink)) = tag {
                let cf = FontId::new(12.0, strong());
                let cw = p.layout_no_wrap(state.to_string(), cf.clone(), INK).size().x + 14.0;
                chip = Rect::from_min_size(pos2(rr.right() - 14.0 - cw, rr.top() + 13.0), vec2(cw, 22.0));
                p.rect_filled(chip, 6.0, chip_bg);
                p.text(chip.center(), Align2::CENTER_CENTER, state, cf, chip_ink);
            }
            let nf = FontId::new(17.0, strong());
            p.text(pos2(rr.left() + 20.0, rr.top() + 24.0), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, chip.left() - rr.left() - 28.0), nf, if dim { INK_DIM } else { INK });
            let ch = &self.rack.chains[k];
            let plugs = ch.plugins.len();
            let added = ch.delays[..cfg.outs.len().min(ch.delays.len())].iter().copied().max().unwrap_or(0);
            let mut info = format!("{plugs} plugin{} · latence {}", if plugs > 1 { "s" } else { "" }, ms(ch.latency, sr));
            if added > 0 && self.rack.session.align_outputs {
                info += &format!(" · +{}", ms(added, sr));
            }
            let inf = FontId::new(13.0, egui::FontFamily::Proportional);
            p.text(pos2(rr.left() + 20.0, rr.top() + 52.0), Align2::LEFT_CENTER, fit(&p, &info, &inf, rack_w - 34.0), inf, INK_FAINT);
            if resp.drag_started() {
                let side = resp.interact_pointer_pos().map_or(true, |pp| pp.x < rr.center().x);
                drag_start = Some(if side { Port::RackIn(k) } else { Port::RackOut(k) });
            }
            if resp.clone().hint("Tire depuis la gauche pour changer d'entrée, depuis la droite pour ajouter une sortie · clic : ouvrir ce rack").clicked() {
                actions.push(Action::SelectRack(k));
                self.view = super::View::Rack;
            }
            resp.context_menu(|ui| self.rack_menu(ui, k, actions));
            let left = Rect::from_min_max(rr.min - vec2(6.0, 6.0), pos2(rr.center().x, rr.bottom() + 6.0));
            port_hits.push((left, Port::RackIn(k)));
            port_hits.push((Rect::from_min_max(pos2(rr.center().x, rr.top() - 6.0), rr.max + vec2(6.0, 6.0)), Port::RackOut(k)));
            for (pt, col) in [(rr.left_center(), c), (rr.right_center(), c)] {
                p.circle_filled(pt, 6.0, CHASSIS_DEEP);
                p.circle_stroke(pt, 6.0, Stroke::new(2.5, col));
            }
        }
        if n == 0 {
            p.text(pos2(x_rack, board.top() + top + 20.0), Align2::LEFT_CENTER, "Aucun rack", FontId::new(15.0, strong()), INK_DIM);
        }

        // Sorties.
        for (j, o) in outs.iter().enumerate() {
            let rr = out_rect(j);
            let feeders: Vec<usize> = (0..n).filter(|k| racks[*k].outs.contains(o)).collect();
            let absent = running && o.micro_place().is_none() && o.l.max(o.r) >= n_out;
            let resp = ui.interact(rr, egui::Id::unique(("route_out", o.l, o.r)), Sense::click_and_drag());
            let empty = feeders.is_empty();
            p.rect_filled(rr, 12.0, if resp.hovered() { HIGHLIGHT } else { PANEL_TOP });
            if absent {
                p.rect_stroke(rr, 12.0, Stroke::new(1.5, LED_RED), egui::StrokeKind::Inside);
            }
            let (pair, name) = match o.micro_place() {
                Some(_) => (String::new(), self.rack.out_label(o)),
                None => (self.rack.out_label(o), if o.l == o.r { "Sortie mono".to_string() } else { "Sortie de la carte".to_string() }),
            };
            let pf = FontId::new(15.0, strong());
            let pw = p.layout_no_wrap(pair.clone(), pf.clone(), INK).size().x;
            p.text(rr.left_top() + vec2(14.0, 20.0), Align2::LEFT_CENTER, pair, pf, INK);
            let note = if absent {
                "absente".to_string()
            } else if empty {
                "aucun rack".to_string()
            } else if feeders.len() > 1 && self.rack.session.align_outputs {
                "alignée".to_string()
            } else {
                String::new()
            };
            let nf2 = FontId::new(13.0, egui::FontFamily::Proportional);
            let nw = p.layout_no_wrap(note.clone(), nf2.clone(), INK).size().x;
            p.text(rr.right_top() + vec2(-14.0, 20.0), Align2::RIGHT_CENTER, note, nf2, if absent || empty { RED_INK } else { INK_FAINT });
            let nf = FontId::new(15.0, strong());
            let pw = if pw > 0.0 { pw + 10.0 } else { 0.0 };
            p.text(rr.left_top() + vec2(14.0 + pw, 20.0), Align2::LEFT_CENTER, fit(&p, &name, &nf, out_w - pw - nw - 48.0), nf, INK);
            // Qui y arrive.
            let mut x = rr.left() + 14.0;
            for k in &feeders {
                let cf = FontId::new(13.0, egui::FontFamily::Proportional);
                let label = fit(&p, &racks[*k].name, &cf, 110.0);
                let tw = p.layout_no_wrap(label.clone(), cf.clone(), INK).size().x;
                let chip = Rect::from_min_size(pos2(x, rr.top() + 40.0), vec2(tw + 26.0, 24.0));
                if chip.right() > rr.right() - 10.0 {
                    p.text(pos2(x, chip.center().y), Align2::LEFT_CENTER, "…", cf, INK_DIM);
                    break;
                }
                p.rect_filled(chip, 12.0, PANEL_BOTTOM);
                p.rect_filled(Rect::from_center_size(pos2(chip.left() + 10.0, chip.center().y), vec2(7.0, 7.0)), 2.0, rack_color(racks[*k].color));
                p.text(pos2(chip.left() + 18.0, chip.center().y), Align2::LEFT_CENTER, label, cf, INK);
                x = chip.right() + 6.0;
            }
            if resp.drag_started() {
                drag_start = Some(Port::Output(*o));
            }
            resp.hint(if empty { "Rien n'arrive ici : tire un câble depuis la droite d'un rack" } else { "Tire un câble vers un rack pour qu'il sorte aussi ici" });
            port_hits.push((rr.expand(6.0), Port::Output(*o)));
            p.circle_filled(rr.left_center(), 6.0, CHASSIS_DEEP);
            p.circle_stroke(rr.left_center(), 6.0, Stroke::new(2.5, if empty || absent { LED_RED } else { INK }));
        }
        // Autre sortie / tout voir.
        let add_out = Rect::from_min_size(pos2(x_out, board.bottom() - 48.0), vec2(out_w, 34.0));
        let ar = ui.interact(add_out, egui::Id::unique("route_add_out"), Sense::click());
        p.add(egui::Shape::dashed_line(&[add_out.left_top(), add_out.right_top(), add_out.right_bottom(), add_out.left_bottom(), add_out.left_top()], Stroke::new(1.0, if ar.hovered() { INK_DIM } else { TICK }), 5.0, 4.0));
        p.text(add_out.center(), Align2::CENTER_CENTER, "+ Autre sortie", FontId::new(13.0, strong()), if ar.hovered() { INK } else { INK_DIM });
        egui::Popup::menu(&ar).show(|ui| {
            for j in 0..n_out.max(2).div_ceil(2).min(16) {
                let o = OutPair { l: 2 * j, r: (2 * j + 1).min(n_out.max(2) - 1) };
                if !outs.contains(&o) && ui.button(format!("Sortie {}", self.rack.out_label(&o))).clicked() {
                    self.route_extra_out.push(o);
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("Sortie Windows : carte « Sortie Windows » plus bas").size(12.0).color(INK_DIM));
        });
        ar.hint("Montrer une autre sortie de la carte");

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
                            outs.push(o);
                        }
                    }
                    let input = input.unwrap_or((cfg.in_l, cfg.in_r));
                    if input != (cfg.in_l, cfg.in_r) || outs != cfg.outs {
                        actions.push(Action::SetRoute(k, input, outs));
                    }
                }
            }
        }
    }

    /// Sous le câblage : alignement, câble choisi, Micro Windows.
    fn routing_panels(&mut self, ui: &mut egui::Ui, w: f32, actions: &mut Vec<Action>) {
        let gap = 14.0;
        let cols = if w > 1100.0 { 3 } else { 1 };
        let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let h = 210.0;
        let sr = self.sample_rate();
        let (_, outs) = self.route_nodes();

        let row = ui.allocate_exact_size(vec2(w, if cols == 3 { h } else { h * 2.0 + gap }), Sense::hover()).0;
        let r1 = Rect::from_min_size(row.min, vec2(cw, h));
        let r2 = if cols == 3 { r1.translate(vec2(cw + gap, 0.0)) } else { r1.translate(vec2(0.0, h + gap)) };
        let p = ui.painter().clone();
        for r in [r1, r2] {
            p.rect_filled(r, 16.0, PANEL_BOTTOM);
        }

        // Alignement.
        let align = self.rack.session.align_outputs;
        let sw = Rect::from_min_size(r1.min + vec2(16.0, 16.0), vec2(44.0, 26.0));
        let sresp = ui.interact(sw, egui::Id::unique("route_align"), Sense::click());
        p.rect_filled(sw, 13.0, if align { LED_GREEN } else { EDGE_STRONG });
        p.circle_filled(pos2(if align { sw.right() - 13.0 } else { sw.left() + 13.0 }, sw.center().y), 10.0, if align { Color32::WHITE } else { INK_DIM });
        p.text(pos2(sw.right() + 12.0, sw.center().y), Align2::LEFT_CENTER, "Aligner les sorties", FontId::new(16.0, strong()), INK);
        if sresp.hint("Coché : les racks rapides attendent le plus lent de la même sortie · décoché : chaque rack sort au plus tôt (retours de scène)").clicked() {
            actions.push(Action::SetAlign(!align));
        }
        let text = if align {
            "Sur une même sortie, les racks rapides attendent le plus lent : tout arrive ensemble, sans effet de peigne. Le retard ajouté s'affiche sur chaque rack."
        } else {
            "Chaque rack sort au plus tôt, sans attendre les autres : utile pour les retours de scène, au risque d'un effet de peigne si deux racks se mélangent."
        };
        let g = p.layout(text.to_string(), FontId::new(14.0, egui::FontFamily::Proportional), INK_DIM, cw - 32.0);
        p.galley(r1.min + vec2(16.0, 56.0), g, INK_DIM);
        let empty: Vec<String> = outs
            .iter()
            .filter(|o| o.micro_place().is_none() && !self.rack.session.racks.iter().any(|r| r.outs.contains(o)))
            .map(|o| self.rack.out_label(o))
            .collect();
        let warn = if self.rack.session.racks.iter().all(|r| r.outs.is_empty()) {
            Some("Aucun rack n'est branché sur une sortie : on n'entend rien.".to_string())
        } else if !empty.is_empty() {
            Some(format!("{} ne reçoi{} aucun rack.", empty.join(", "), if empty.len() > 1 { "vent" } else { "t" }))
        } else {
            None
        };
        if let Some(t) = warn {
            p.circle_filled(pos2(r1.left() + 20.0, r1.bottom() - 24.0), 4.5, LED_RED);
            let f = FontId::new(13.0, egui::FontFamily::Proportional);
            p.text(pos2(r1.left() + 32.0, r1.bottom() - 24.0), Align2::LEFT_CENTER, fit(&p, &t, &f, cw - 48.0), f, INK);
        }

        // Câble choisi.
        cap(&p, r2.min + vec2(16.0, 22.0), Align2::LEFT_CENTER, "Câble choisi");
        let sel = self.route_sel.filter(|c| match c {
            Cable::In(k) => *k < self.rack.chains.len(),
            Cable::Out(k, o) => self.rack.session.racks.get(*k).is_some_and(|r| r.outs.contains(o)),
        });
        let big = FontId::new(17.0, strong());
        let small = FontId::new(14.0, egui::FontFamily::Proportional);
        match sel {
            None => {
                let g = p.layout(
                    "Clique un câble pour voir son retard ou le retirer. Pour changer l'entrée d'un rack, tire un câble depuis une autre entrée.".to_string(),
                    small.clone(),
                    INK_DIM,
                    cw - 32.0,
                );
                p.galley(r2.min + vec2(16.0, 46.0), g, INK_DIM);
            }
            Some(Cable::In(k)) => {
                let cfg = &self.rack.session.racks[k];
                let (num, kind) = input_label(cfg.in_l, cfg.in_r);
                p.text(r2.min + vec2(16.0, 54.0), Align2::LEFT_CENTER, fit(&p, &format!("Entrée {num} › {}", cfg.name), &big, cw - 32.0), big.clone(), INK);
                p.text(r2.min + vec2(16.0, 82.0), Align2::LEFT_CENTER, format!("Entrée {kind} : chaque rack écoute une seule entrée."), small.clone(), INK_DIM);
                p.text(r2.min + vec2(16.0, 104.0), Align2::LEFT_CENTER, "Pour la changer, tire un câble depuis une autre entrée.", small.clone(), INK_DIM);
            }
            Some(Cable::Out(k, o)) => {
                let cfg = self.rack.session.racks[k].clone();
                let ch = &self.rack.chains[k];
                p.text(r2.min + vec2(16.0, 54.0), Align2::LEFT_CENTER, fit(&p, &format!("{} › {}", cfg.name, self.rack.out_label(&o)), &big, cw - 32.0), big.clone(), INK);
                let j = cfg.outs.iter().position(|x| *x == o).unwrap_or(0);
                let added = ch.delays.get(j).copied().unwrap_or(0);
                for (i, (a, b)) in [("Latence du rack", ms(ch.latency, sr)), ("Retard ajouté", if added > 0 { format!("+{}", ms(added, sr)) } else { "aucun".into() })].into_iter().enumerate() {
                    let y = r2.top() + 86.0 + i as f32 * 24.0;
                    p.text(pos2(r2.left() + 16.0, y), Align2::LEFT_CENTER, a, small.clone(), INK_DIM);
                    p.text(pos2(r2.right() - 16.0, y), Align2::RIGHT_CENTER, b, FontId::new(15.0, strong()), INK);
                }
                let br = Rect::from_min_size(pos2(r2.left() + 16.0, r2.bottom() - 52.0), vec2(160.0, 36.0));
                if small_button(ui, br, egui::Id::unique("route_unplug"), "Retirer le câble", None).hint("Ce rack ne sortira plus ici").clicked() {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o).collect();
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    self.route_sel = None;
                }
            }
        }
        // Tout voir.
        let label = if self.route_all { "Ne montrer que l'utile" } else { "Voir toutes les entrées et sorties" };
        let tr = Rect::from_min_size(pos2(r2.left() + 16.0, r2.bottom() - 52.0), vec2(250.0, 36.0));
        if sel.is_none() && small_button(ui, tr, egui::Id::unique("route_all"), label, None).hint("Montrer tous les canaux de la carte, même ceux qui ne servent pas").clicked() {
            self.route_all = !self.route_all;
        }

        // Micro Windows : la section existante, dans sa propre carte.
        ui.add_space(gap);
        let mw = if cols == 3 { cw } else { w };
        let r3 = if cols == 3 { Rect::from_min_size(pos2(row.left() + 2.0 * (cw + gap), row.top()), vec2(cw, h)) } else { Rect::NOTHING };
        let draw_micros = |ui: &mut egui::Ui, this: &mut App, actions: &mut Vec<Action>| {
            Frame::NONE.fill(PANEL_BOTTOM).corner_radius(16.0).inner_margin(16).show(ui, |ui| {
                ui.set_width(mw - 32.0);
                this.micros_section(ui, actions);
            });
        };
        if cols == 3 {
            let mut c = ui.new_child(UiBuilder::new().max_rect(r3.with_max_y(r3.bottom() + 400.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            draw_micros(&mut c, self, actions);
            let used = c.min_rect().bottom() - row.bottom();
            if used > 0.0 {
                ui.add_space(used);
            }
        } else {
            draw_micros(ui, self, actions);
        }
        ui.add_space(20.0);
    }
}


#[cfg(test)]
mod tests {
    use super::{link, spread, Port};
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
}
