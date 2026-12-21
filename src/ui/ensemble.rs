//! Vue d'ensemble (direction Régie, version allégée) : une tranche par rack, comme une
//! console. Ce qui entre en haut, la chaîne au milieu, le fader et ce qui sort en bas,
//! avec un repère du niveau d'entrée sur l'indicateur de sortie, et un gros bouton Couper.

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, UiBuilder};

use super::racks::fit;
use super::regie::{db_value, hbar, level_color};
use super::{Action, App};
use crate::rack::pair_label;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint, MeterState};

/// Loi du fader : (dB, position depuis le haut, de 0 à 1). Plus de précision autour de 0 dB.
const FADER_LAW: [(f32, f32); 8] = [(12.0, 0.0), (6.0, 0.08), (0.0, 0.24), (-6.0, 0.40), (-12.0, 0.56), (-24.0, 0.76), (-48.0, 0.94), (-60.0, 1.0)];

fn fader_pos(db: f32) -> f32 {
    let db = db.clamp(-60.0, 12.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if db <= d0 && db >= d1 {
            return p0 + (p1 - p0) * (d0 - db) / (d0 - d1);
        }
    }
    1.0
}

fn fader_db(pos: f32) -> f32 {
    let pos = pos.clamp(0.0, 1.0);
    for w in FADER_LAW.windows(2) {
        let ((d0, p0), (d1, p1)) = (w[0], w[1]);
        if pos >= p0 && pos <= p1 {
            return d0 + (d1 - d0) * (pos - p0) / (p1 - p0);
        }
    }
    -60.0
}

/// Écrit un niveau en dB à la française : « −1,5 dB », « −∞ ».
fn db_text(db: f32) -> String {
    if db <= -59.95 {
        "−∞ dB".into()
    } else {
        format!("{} dB", format!("{:+.1}", db).replace('.', ",").replace('-', "−"))
    }
}

/// Fader vertical : glisser, molette, double-clic pour revenir à 0 dB.
fn fader(ui: &mut egui::Ui, track: Rect, id: egui::Id, v: &mut f32) -> bool {
    let cap_h = 24.0;
    let usable = track.shrink2(vec2(0.0, cap_h / 2.0));
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let mut nv = *v;
    if resp.dragged() {
        let pos = fader_pos(nv) + resp.drag_delta().y / usable.height();
        nv = fader_db(pos);
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            nv = fader_db((pp.y - usable.top()) / usable.height());
        }
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            nv += scroll.signum() * 0.5;
        }
    }
    if resp.double_clicked() {
        nv = 0.0;
    }
    nv = (nv.clamp(-60.0, 12.0) * 10.0).round() / 10.0;
    let changed = nv != *v;
    *v = nv;
    let p = ui.painter();
    let x = track.center().x;
    p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(6.0, track.height())), 3.0, PANEL_EDGE);
    // Repère 0 dB.
    let y0 = usable.top() + fader_pos(0.0) * usable.height();
    p.line_segment([pos2(x - 12.0, y0), pos2(x + 12.0, y0)], Stroke::new(1.0, TICK));
    let y = usable.top() + fader_pos(*v) * usable.height();
    let cap = Rect::from_center_size(pos2(x, y), vec2(track.width(), cap_h));
    let light = if resp.hovered() || resp.dragged() { Color32::WHITE } else { Color32::from_rgb(0xE3, 0xE5, 0xE8) };
    p.rect_filled(cap, 4.0, light);
    p.rect_filled(Rect::from_min_max(pos2(cap.left(), cap.bottom() - 3.0), cap.max), egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, Color32::from_rgb(0xA0, 0xA4, 0xAB));
    p.line_segment([pos2(cap.left() + 6.0, y - 1.5), pos2(cap.right() - 6.0, y - 1.5)], Stroke::new(1.0, Color32::from_rgb(0x55, 0x58, 0x5E)));
    if resp.dragged() || resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    resp.hint("Volume de sortie : glisse, ou molette · double-clic : 0 dB");
    changed
}

/// Indicateur vertical d'un canal.
fn vmeter(p: &Painter, r: Rect, m: &MeterState) {
    p.rect_filled(r, 2.0, WELL);
    let pos = widgets::meter_pos(m.level);
    if pos > 0.005 {
        let f = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * pos), r.max);
        p.rect_filled(f, 2.0, level_color(m.level));
    }
    if m.hold > widgets::METER_FLOOR {
        let y = r.bottom() - r.height() * widgets::meter_pos(m.hold);
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(2.0, level_color(m.hold)));
    }
}

impl App {
    pub(super) fn overview(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, CHASSIS_DEEP);
        let inner = area.shrink2(vec2(18.0, 16.0));
        let n = self.rack.chains.len();
        let gap = 12.0;
        let add_w = 120.0;
        let col_w = ((inner.width() - add_w - gap * n as f32) / n.max(1) as f32).clamp(184.0, 270.0);
        let h = inner.height();
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for k in 0..n {
                        let (r, _) = ui.allocate_exact_size(vec2(col_w, h - 8.0), Sense::hover());
                        self.strip(ui, k, r, actions);
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(add_w, h - 8.0), Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 12.0, PANEL_BOTTOM);
                    }
                    p.add(egui::Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], Stroke::new(1.0, if resp.hovered() { INK_DIM } else { TICK }), 6.0, 5.0));
                    p.text(r.center(), Align2::CENTER_CENTER, "+ Rack", FontId::new(16.0, strong()), if resp.hovered() { INK } else { INK_DIM });
                    if resp.hint("Ajouter un rack vide (première entrée libre)").clicked() {
                        actions.push(Action::AddRack);
                    }
                });
            });
        });
    }

    /// Une tranche : nom, entrée, chaîne, fader et sortie, Couper, ON et SOLO.
    fn strip(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let color = rack_color(cfg.color);
        let on = cfg.on;
        let current = k == self.rack.cur();
        let p = ui.painter().clone();
        p.rect_filled(r, 12.0, PANEL_BOTTOM);
        p.rect_stroke(r, 12.0, Stroke::new(1.0, if current { EDGE_STRONG } else { PANEL_EDGE }), egui::StrokeKind::Inside);
        p.rect_filled(Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(r.width() - 2.0, 6.0)), egui::CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 }, if on { color } else { color.gamma_multiply(0.35) });
        let x0 = r.left() + 14.0;
        let x1 = r.right() - 14.0;
        let w = x1 - x0;
        let ink = if on { INK } else { INK_DIM };

        // Nom et état.
        let (state, chip_bg, chip_ink) = if !on {
            ("ÉTEINT", PANEL_EDGE, INK_DIM)
        } else if cfg.mute {
            ("MUET", LED_RED, Color32::WHITE)
        } else if cfg.solo {
            ("SOLO", LED_AMBER, CHASSIS_DEEP)
        } else {
            ("ON", LED_GREEN, ON_GREEN)
        };
        let chip_font = FontId::new(10.0, strong());
        let chip_w = p.layout_no_wrap(state.to_string(), chip_font.clone(), INK).size().x + 12.0;
        let chip = Rect::from_min_size(pos2(x1 - chip_w, r.top() + 20.0), vec2(chip_w, 17.0));
        p.rect_filled(chip, 3.0, chip_bg);
        p.text(chip.center(), Align2::CENTER_CENTER, state, chip_font, chip_ink);
        let name_r = Rect::from_min_max(pos2(x0, r.top() + 16.0), pos2(chip.left() - 8.0, r.top() + 42.0));
        let nf = FontId::new(19.0, strong());
        let nresp = ui.interact(name_r, egui::Id::unique(("ov_name", id)), Sense::click());
        p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, name_r.width()), nf, if nresp.hovered() { color } else { ink });
        if nresp.clone().hint(format!("{} · clic : ouvrir ce rack · clic droit : couleur, copie, MIDI", cfg.name)).clicked() {
            actions.push(Action::SelectRack(k));
        }
        nresp.context_menu(|ui| self.rack_menu(ui, k, actions));

        // Entrée : canal, gain, niveaux.
        let small = FontId::new(12.0, egui::FontFamily::Proportional);
        let in_txt = if w > 220.0 {
            format!("Entrée {} · {}", pair_label(cfg.in_l, cfg.in_r), if cfg.in_l == cfg.in_r { "mono" } else { "stéréo" })
        } else {
            format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r))
        };
        let gain_w = 104.0;
        p.text(pos2(x0, r.top() + 56.0), Align2::LEFT_CENTER, fit(&p, &in_txt, &small, w - gain_w), small.clone(), if on { INK_DIM.gamma_multiply(1.15) } else { INK_FAINT });
        let gr = Rect::from_min_size(pos2(x1 - gain_w + 8.0, r.top() + 46.0), vec2(gain_w - 8.0, 20.0));
        let mut changed = db_value(ui, gr, egui::Id::unique(("ov_gain", id)), "gain", &mut self.rack.session.racks[k].in_gain_db, -24.0, 24.0);
        let states = self.rack_meters.entry(id).or_default();
        hbar(&p, Rect::from_min_size(pos2(x0, r.top() + 72.0), vec2(w, 5.0)), &states[0]);
        hbar(&p, Rect::from_min_size(pos2(x0, r.top() + 80.0), vec2(w, 5.0)), &states[1]);
        let in_level = states[0].level.max(states[1].level);
        let out_level = states[2].level.max(states[3].level);
        let (out_l, out_r) = (states[2].level, states[3].level);
        let (out_hl, out_hr) = (states[2].hold, states[3].hold);
        let clip = states[2].clip || states[3].clip;

        // Bas de la tranche (hauteurs fixes), puis partage du milieu entre chaîne et fader.
        let foot_h = 22.0 + 52.0 + 6.0 + 36.0 + 8.0 + 18.0 + 12.0; // volume, Couper, ON/SOLO, sorties
        let mid_top = r.top() + 96.0;
        let mid_bottom = r.bottom() - foot_h;
        let avail = (mid_bottom - mid_top).max(120.0);
        let plugs: Vec<(String, bool, bool, bool)> = self.rack.chains[k]
            .plugins
            .iter()
            .map(|pl| (pl.entry.name.clone(), pl.flags.bypass.load(Ordering::Relaxed), pl.flags.faulted.load(Ordering::Relaxed), pl.has_editor()))
            .collect();
        let units = cfg.units.max(plugs.len());
        let row_h = 28.0;
        // Même hauteur de liste pour toutes les tranches : les faders restent alignés.
        let most = self.rack.chains.iter().map(|c| c.plugins.len()).max().unwrap_or(0).max(1);
        let list_h = (most as f32 * row_h + 24.0).min(avail * 0.5).max(row_h + 24.0);
        let list = Rect::from_min_size(pos2(r.left() + 8.0, mid_top), vec2(r.width() - 16.0, list_h));
        p.line_segment([pos2(r.left() + 1.0, mid_top - 4.0), pos2(r.right() - 1.0, mid_top - 4.0)], Stroke::new(1.0, Color32::from_rgb(0x22, 0x22, 0x26)));

        // Chaîne : clic sur un plugin = le contourner ou le rallumer.
        {
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_max(list.min, pos2(list.right(), list.bottom() - 20.0)))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let ui = &mut child;
            egui::ScrollArea::vertical().id_salt(("ov_list", id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (name, bypass, faulted, has_editor)) in plugs.iter().enumerate() {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let pp = ui.painter();
                    if resp.hovered() {
                        pp.rect_filled(row, 5.0, PANEL_TOP);
                    }
                    let active = !bypass && on && !faulted;
                    pp.circle_filled(pos2(row.left() + 10.0, row.center().y), 4.0, if *faulted { LED_RED } else if active { LED_GREEN } else { EDGE_STRONG });
                    let right = if *faulted { "erreur" } else if *bypass { "contourné" } else { "" };
                    let rf = FontId::new(10.5, egui::FontFamily::Proportional);
                    let rw = if right.is_empty() { 0.0 } else { pp.layout_no_wrap(right.to_string(), rf.clone(), INK).size().x + 8.0 };
                    let f = FontId::new(13.0, strong());
                    pp.text(pos2(row.left() + 22.0, row.center().y), Align2::LEFT_CENTER, fit(pp, name, &f, row.width() - 30.0 - rw), f, if active { INK } else { INK_FAINT });
                    if !right.is_empty() {
                        pp.text(pos2(row.right() - 4.0, row.center().y), Align2::RIGHT_CENTER, right, rf, if *faulted { LED_RED } else { INK_FAINT });
                    }
                    let hint = if *faulted {
                        format!("{name} : en erreur · clic : réessayer")
                    } else if *bypass {
                        format!("{name} : contourné · clic : rallumer · clic droit : interface")
                    } else {
                        format!("{name} · clic : contourner · clic droit : interface")
                    };
                    let resp = resp.hint(hint);
                    if resp.clicked() {
                        if *faulted {
                            actions.push(Action::SelectRack(k));
                            actions.push(Action::ResetFault(i));
                        } else {
                            actions.push(Action::Bypass(k, i, !bypass));
                        }
                    }
                    resp.context_menu(|ui| {
                        if *has_editor && ui.button("Ouvrir l'interface").clicked() {
                            actions.push(Action::Editor(k, i));
                            ui.close();
                        }
                        if ui.button("Voir dans le rack").clicked() {
                            actions.push(Action::SelectRack(k));
                            ui.close();
                        }
                    });
                }
                if plugs.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Aucun plugin").size(12.5).color(INK_FAINT));
                }
            });
        }
        p.text(
            pos2(r.left() + 14.0, list.bottom() - 10.0),
            Align2::LEFT_CENTER,
            format!("{units} U · {} libre{}", units - plugs.len(), if units - plugs.len() > 1 { "s" } else { "" }),
            FontId::new(11.0, egui::FontFamily::Proportional),
            INK_FAINT,
        );

        // Fader et sortie.
        let fz = Rect::from_min_max(pos2(r.left(), list.bottom() + 6.0), pos2(r.right(), mid_bottom - 4.0));
        p.line_segment([pos2(r.left() + 1.0, fz.top() - 2.0), pos2(r.right() - 1.0, fz.top() - 2.0)], Stroke::new(1.0, Color32::from_rgb(0x22, 0x22, 0x26)));
        let group_w = 26.0 + 12.0 + 44.0 + 12.0 + 23.0;
        let gx = r.center().x - group_w / 2.0;
        let track = Rect::from_min_max(pos2(gx + 38.0, fz.top() + 10.0), pos2(gx + 82.0, fz.bottom() - 4.0));
        let usable = track.shrink2(vec2(0.0, 12.0));
        for (db, label) in [(6.0, "+6"), (0.0, "0"), (-6.0, "−6"), (-12.0, "−12"), (-24.0, "−24"), (-48.0, "−48")] {
            let y = usable.top() + fader_pos(db) * usable.height();
            p.text(pos2(gx + 26.0, y), Align2::RIGHT_CENTER, label, FontId::monospace(9.0), INK_FAINT);
        }
        changed |= fader(ui, track, egui::Id::unique(("ov_fader", id)), &mut self.rack.session.racks[k].out_gain_db);
        let ml = Rect::from_min_max(pos2(gx + 94.0, track.top()), pos2(gx + 104.0, track.bottom()));
        let mr = ml.translate(vec2(13.0, 0.0));
        let mut sl = MeterState::default();
        sl.level = out_l;
        sl.hold = out_hl;
        let mut sr_ = MeterState::default();
        sr_.level = out_r;
        sr_.hold = out_hr;
        vmeter(&p, ml, &sl);
        vmeter(&p, mr, &sr_);
        // Trait blanc : le niveau d'entrée, pour voir ce que la chaîne enlève ou ajoute.
        if in_level > widgets::METER_FLOOR && on {
            let y = ml.bottom() - ml.height() * widgets::meter_pos(in_level);
            p.line_segment([pos2(ml.left() - 4.0, y), pos2(mr.right() + 4.0, y)], Stroke::new(2.0, Color32::WHITE));
        }
        let mhit = ui.interact(Rect::from_min_max(ml.min - vec2(4.0, 0.0), mr.max + vec2(4.0, 0.0)), egui::Id::unique(("ov_meter", id)), Sense::click());
        if clip {
            widgets::led(&p, pos2((ml.left() + mr.right()) / 2.0, track.top() - 4.0), 3.5, LED_RED, true);
        }
        if mhit.hint(if clip { "Sortie : saturation détectée, clic pour effacer · trait blanc = niveau d'entrée" } else { "Sortie gauche et droite · trait blanc = niveau d'entrée" }).clicked() {
            if let Some(s) = self.rack_meters.get_mut(&id) {
                s[2].clip = false;
                s[3].clip = false;
            }
        }

        // Volume et écart entre sortie et entrée.
        let vy = mid_bottom + 10.0;
        let vol = self.rack.session.racks[k].out_gain_db;
        p.text(pos2(x0, vy), Align2::LEFT_CENTER, db_text(vol), FontId::monospace(18.0), if vol == 0.0 { ink } else { ACCENT_INK });
        let delta = if !on {
            "éteint".to_string()
        } else if cfg.mute {
            "muet".to_string()
        } else if in_level > -59.0 && out_level > -59.0 {
            format!("Δ {}", db_text(out_level - in_level))
        } else {
            String::new()
        };
        p.text(pos2(x1, vy), Align2::RIGHT_CENTER, delta, FontId::monospace(11.0), INK_DIM);

        // Couper : le geste le plus important, le plus gros bouton.
        let cut = Rect::from_min_size(pos2(r.left() + 10.0, mid_bottom + 24.0), vec2(r.width() - 20.0, 52.0));
        let cresp = ui.interact(cut, egui::Id::unique(("ov_cut", id)), Sense::click());
        let (cbg, cink, clabel) = if cfg.mute {
            (if cresp.hovered() { LED_RED.gamma_multiply(0.88) } else { LED_RED }, Color32::WHITE, "MUET · RÉTABLIR")
        } else {
            (if cresp.hovered() { HIGHLIGHT } else { WELL }, INK, "COUPER")
        };
        p.rect_filled(cut, 8.0, cbg);
        p.text(cut.center(), Align2::CENTER_CENTER, clabel, FontId::new(16.0, strong()), cink);
        if cresp.hint(if cfg.mute { "Rack coupé : clic pour rétablir le son" } else { "Couper la sortie de ce rack" }).clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }
        let half = (cut.width() - 6.0) / 2.0;
        let onr = Rect::from_min_size(pos2(cut.left(), cut.bottom() + 6.0), vec2(half, 36.0));
        let sor = Rect::from_min_size(pos2(onr.right() + 6.0, onr.top()), vec2(half, 36.0));
        let oresp = ui.interact(onr, egui::Id::unique(("ov_on", id)), Sense::click());
        let (obg, oink, olabel) = if on {
            (Color32::from_rgb(0x1E, 0x3A, 0x27), Color32::from_rgb(0x7C, 0xF0, 0xA0), "ALLUMÉ")
        } else {
            (if oresp.hovered() { HIGHLIGHT } else { WELL }, INK, "ALLUMER")
        };
        p.rect_filled(onr, 7.0, obg);
        if oresp.hovered() && on {
            p.rect_stroke(onr, 7.0, Stroke::new(1.0, LED_GREEN.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        }
        p.text(onr.center(), Align2::CENTER_CENTER, olabel, FontId::new(13.0, strong()), oink);
        if oresp.hint(if on { "Allumé : la chaîne traite le son · clic : éteindre (le signal passe sans traitement)" } else { "Éteint : le son passe sans traitement · clic : rallumer" }).clicked() {
            actions.push(Action::RackOn(k, !on));
        }
        let sresp = ui.interact(sor, egui::Id::unique(("ov_solo", id)), Sense::click());
        if cfg.solo {
            p.rect_filled(sor, 7.0, LED_AMBER);
        } else {
            p.rect_filled(sor, 7.0, if sresp.hovered() { HIGHLIGHT } else { Color32::TRANSPARENT });
            p.rect_stroke(sor, 7.0, Stroke::new(1.0, EDGE_STRONG), egui::StrokeKind::Inside);
        }
        p.text(sor.center(), Align2::CENTER_CENTER, "SOLO", FontId::new(13.0, strong()), if cfg.solo { CHASSIS_DEEP } else { INK });
        if sresp.hint("Solo : seuls les racks en solo sonnent").clicked() {
            actions.push(Action::RackSolo(k, !cfg.solo));
        }
        let outs = if cfg.outs.is_empty() { "aucune sortie".to_string() } else { cfg.outs.iter().map(|o| self.rack.out_label(o)).collect::<Vec<_>>().join(" · ") };
        let of = FontId::new(11.0, egui::FontFamily::Proportional);
        let ot = fit(&p, &format!("› {outs}"), &of, r.width() - 20.0);
        let ores = ui.interact(Rect::from_center_size(pos2(r.center().x, onr.bottom() + 14.0), vec2(r.width() - 20.0, 16.0)), egui::Id::unique(("ov_outs", id)), Sense::click());
        p.text(pos2(r.center().x, onr.bottom() + 14.0), Align2::CENTER_CENTER, ot, of, if ores.hovered() { INK } else { INK_DIM });
        if ores.hint(format!("Sorties : {outs} · clic : changer (Routage)")).clicked() {
            self.view = super::View::Routing;
        }

        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fader_db, fader_pos};

    #[test]
    fn fader_law_round_trips() {
        for db in [12.0, 6.0, 3.0, 0.0, -1.5, -6.0, -18.0, -40.0, -60.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 0.01, "{db} dB");
        }
        assert_eq!(fader_pos(0.0), 0.24);
        assert!(fader_pos(-6.0) > fader_pos(0.0), "plus bas = moins fort");
    }
}
