//! Page Rack façon Universal Audio (maquette validée le 21/12) : à gauche la liste des racks
//! et la bibliothèque de plugins, au centre le rack choisi monté en baie (en-tête, barre
//! d'entrée, une unité en argent par plugin, barre de sortie), à droite l'unité choisie
//! (interface, mélange, latence, charge, scènes, commande MIDI).

use std::sync::atomic::Ordering;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, UiBuilder};

use super::console::{LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::regie::{family, family_rank, short_trigger};
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::control::{self, Target};
use crate::session::{OutPair, Scope};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::{self, Hint};
use crate::vst::module::ClassEntry;

/// Plugin du rack que l'on fait glisser pour le déplacer (position dans la chaîne).
struct UnitDrag(usize);

const UNIT_H: f32 = 52.0;
const UNIT_GAP: f32 = 5.0;
pub(super) const COL_BG: Color32 = hex(0x1A1B1D);
pub(super) const SEC_INK: Color32 = hex(0x8C9096);
const DIM_INK: Color32 = hex(0x7C8086);
/// Largeur d'un départ dans la barre de sortie : bouton, nom et afficheur.
const SEND_W: f32 = 36.0 + 6.0 + 86.0 + 14.0;

pub(super) fn regular(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Proportional)
}

/// Titre de section : capitales grises, une valeur à droite.
pub(super) fn section(p: &Painter, r: Rect, left: &str, right: &str) {
    p.text(r.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, left, caps(12.0), SEC_INK);
    if !right.is_empty() {
        p.text(r.right_center() - vec2(2.0, 0.0), Align2::RIGHT_CENTER, right, caps(12.0), SEC_INK);
    }
}

/// Vis de façade.
fn screw(p: &Painter, c: Pos2) {
    p.circle_filled(c, 4.5, hex(0x5A5D62));
    p.circle_filled(c - vec2(0.4, 0.5), 3.8, hex(0x8E9196));
    p.circle_filled(c - vec2(1.2, 1.4), 2.0, hex(0xD9DBDE));
    let a = 30f32.to_radians();
    let d = vec2(a.cos(), -a.sin()) * 3.4;
    p.line_segment([c - d, c + d], Stroke::new(1.0, Color32::from_black_alpha(130)));
}

/// Étiquette de famille (« DYN », « EQ ») sur un aplat sombre.
fn tag(p: &Painter, left_center: Pos2, code: &str, w: f32) -> Rect {
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 9.0), vec2(w, 18.0));
    p.rect_filled(r, 3.0, hex(0x1B1C1E));
    p.text(r.center(), Align2::CENTER_CENTER, code, caps(11.0), hex(0xC9CBCF));
    r
}

/// Bouton gris sur fond sombre, grisé quand il ne fait rien.
pub(super) fn dark_button(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, enabled: bool, size: f32) -> egui::Response {
    let resp = ua::button(ui, r, id, Label::Text(text), None, LIT_INK, true, size);
    if !enabled {
        ui.painter().rect_filled(r, 4.0, Color32::from_black_alpha(130));
    }
    resp
}

impl App {
    /// Unité choisie : celle cliquée, sinon la première du rack.
    fn sel_unit(&self) -> Option<usize> {
        let plugs = self.rack.plugins();
        self.unit_sel.and_then(|u| plugs.iter().position(|p| p.uid == u)).or(if plugs.is_empty() { None } else { Some(0) })
    }

    pub(super) fn baie_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let w = area.width();
        let left_w = if w < 1400.0 { 240.0 } else { 270.0 };
        let insp_w = if w < 1180.0 { 0.0 } else if w < 1400.0 { 300.0 } else { 350.0 };
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        let left = Rect::from_min_size(pos2(nav.right(), area.top()), vec2(left_w, area.height()));
        let insp = Rect::from_min_max(pos2(area.right() - insp_w, area.top()), area.max);
        let center = Rect::from_min_max(pos2(left.right(), area.top()), pos2(insp.left(), area.bottom()));
        self.ua_nav(ui, nav, actions, false);
        self.baie_left(ui, left, actions);
        if self.rack.chains.is_empty() {
            ui.painter().text(center.center(), Align2::CENTER_CENTER, "Aucun rack : « + Nouveau rack » à gauche", regular(15.0), ua::INK_D2);
            return;
        }
        self.baie_center(ui, center, actions);
        if insp_w > 0.0 {
            self.baie_insp(ui, insp, actions);
        }
    }

    // -----------------------------------------------------------------------
    // Colonne de gauche : racks et bibliothèque
    // -----------------------------------------------------------------------
    fn baie_left(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, COL_BG);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let inner = r.shrink(12.0);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let n = self.rack.chains.len();
            let (hr, _) = ui.allocate_exact_size(vec2(inner.width(), 16.0), Sense::hover());
            section(ui.painter(), hr, "RACKS", &n.to_string());
            let max_h = (inner.height() * 0.45).max(140.0);
            egui::ScrollArea::vertical().id_salt("baie_racks").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for k in 0..n {
                    self.baie_tab(ui, k, actions);
                }
            });
            let (br, _) = ui.allocate_exact_size(vec2(inner.width(), 30.0), Sense::hover());
            if ua::button(ui, br, egui::Id::unique("baie_add"), Label::Text("+ NOUVEAU RACK"), None, LIT_INK, true, 12.0)
                .hint("Ajouter un rack vide, branché sur la première entrée libre")
                .clicked()
            {
                actions.push(Action::AddRack);
            }
            ui.add_space(6.0);
            self.baie_library(ui, actions);
        });
    }

    /// Onglet d'un rack : couleur, témoin, nom, état, niveau de sortie, nombre de plugins.
    fn baie_tab(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let n_plug = self.rack.chains[k].plugins.len();
        let sel = k == self.rack.cur();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
        if sel && self.scroll_to_tab {
            resp.scroll_to_me(None);
            self.scroll_to_tab = false;
        }
        let p = ui.painter().clone();
        let bg = if sel { hex(0x35383C) } else if resp.hovered() { hex(0x2A2C30) } else { hex(0x232528) };
        p.rect_filled(r, 5.0, bg);
        p.rect_stroke(r, 5.0, Stroke::new(1.0, if sel { LIT } else { hex(0x2E3034) }), egui::StrokeKind::Inside);
        let color = rack_color(cfg.color);
        p.rect_filled(Rect::from_min_size(r.min, vec2(5.0, r.height())), CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, if cfg.on { color } else { ua::lerp(bg, color, 0.4) });

        let (st, stc) = if !cfg.on {
            ("ÉTEINT", DIM_INK)
        } else if cfg.mute {
            ("MUET", ua::RED)
        } else if cfg.solo {
            ("SOLO", ua::YELLOW)
        } else {
            ("", ua::GREEN)
        };
        let x = r.left() + 16.0;
        let y1 = r.top() + 18.0;
        ua::led(&p, pos2(x + 4.0, y1), 4.0, stc, true);
        let mut right = r.right() - 10.0;
        if !st.is_empty() {
            right = p.text(pos2(right, y1), Align2::RIGHT_CENTER, st, caps(11.0), stc).left() - 8.0;
        }
        let name_x = x + 16.0;
        // Le nom se modifie dans l'en-tête du rack (un seul champ de saisie à la fois).
        let nf = FontId::new(15.0, strong());
        p.text(pos2(name_x, y1), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, right - name_x), nf, if cfg.on { LIT } else { SEC_INK });
        let y2 = r.top() + 42.0;
        let cnt = format!("{n_plug} plugin{}", if n_plug > 1 { "s" } else { "" });
        let cr = p.text(pos2(r.right() - 10.0, y2), Align2::RIGHT_CENTER, cnt, FontId::new(12.0, strong()), SEC_INK);
        let lvl = if !cfg.on || cfg.mute { widgets::NO_LEVEL } else { self.rack_meters.get(&id).map_or(widgets::NO_LEVEL, |m| widgets::loudest(m[2].bar(), m[3].bar())) };
        ua::hmeter(&p, Rect::from_min_max(pos2(x, y2 - 4.0), pos2(cr.left() - 10.0, y2 + 4.0)), &[lvl], false);

        let resp = resp.hint(format!("{} · {} · clic : l'afficher · double-clic : renommer · clic droit : couleur, copie, MIDI, retrait", cfg.name, self.route_text(k)));
        if resp.double_clicked() {
            self.renaming_rack = Some((k, cfg.name.clone()));
            if !sel {
                actions.push(Action::SelectRack(k));
            }
        } else if resp.clicked() && !sel {
            actions.push(Action::SelectRack(k));
        }
        resp.context_menu(|ui| self.rack_menu(ui, k, actions));
    }

    /// Bibliothèque : recherche, familles (ou marques) qui s'ouvrent sur leurs plugins.
    fn baie_library(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let w = ui.available_width();
        let (hr, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        let p = ui.painter().clone();
        p.text(hr.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, "BIBLIOTHÈQUE", caps(12.0), SEC_INK);
        // Classement : par type ou par marque.
        let mut xr = hr.right();
        for (label, by_vendor, hint) in [("MARQUE", true, "Classer les plugins par marque"), ("TYPE", false, "Classer les plugins par type")] {
            let g = p.layout_no_wrap(label.to_string(), caps(11.0), LIT);
            let tr = Rect::from_min_max(pos2(xr - g.size().x - 10.0, hr.top() - 3.0), pos2(xr, hr.bottom() + 3.0));
            let resp = ui.interact(tr, egui::Id::unique(("baie_sort", label)), Sense::click());
            let on = self.lib_by_vendor == by_vendor;
            if on {
                p.rect_filled(tr, 3.0, hex(0x3A3D42));
            }
            p.text(tr.center(), Align2::CENTER_CENTER, label, caps(11.0), if on { LIT } else if resp.hovered() { ua::INK_D } else { DIM_INK });
            if resp.hint(hint).clicked() {
                self.lib_by_vendor = by_vendor;
            }
            xr = tr.left() - 4.0;
        }

        // Recherche.
        let (sr, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        ua::well(&p, sr, false);
        ui.scope_builder(UiBuilder::new().max_rect(sr.shrink2(vec2(8.0, 4.0))), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .frame(egui::Frame::NONE)
                    .hint_text(RichText::new("Chercher : reverb, Pro-Q, Waves…").color(DIM_INK))
                    .font(regular(13.0))
                    .text_color(ua::LCD)
                    .desired_width(f32::INFINITY)
                    .align(egui::Align2::LEFT_CENTER),
            );
        });
        if let Some((d, t, name)) = &self.scan_progress {
            widgets::progress(ui, if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }, &format!("Analyse des plugins : {d} sur {t} ({name})"));
            if ui.small_button("Arrêter l'analyse").clicked() {
                if let Some(c) = &self.scan_ctl {
                    c.cancel.store(true, Ordering::Relaxed);
                }
            }
        }

        let f = self.filter.to_lowercase();
        let mut list: Vec<(String, String, ClassEntry)> = self
            .classes
            .iter()
            .filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f) || c.vendor.to_lowercase().contains(&f) || c.sub_categories.to_lowercase().contains(&f))
            .map(|c| {
                if self.lib_by_vendor {
                    let v = if c.vendor.is_empty() { "Éditeur inconnu".to_string() } else { c.vendor.clone() };
                    (v.clone(), v, c.clone())
                } else {
                    let (code, label) = family(&c.sub_categories, &c.name);
                    (code.to_string(), label.to_string(), c.clone())
                }
            })
            .collect();
        if self.lib_by_vendor {
            list.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then(a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase())));
        } else {
            list.sort_by(|a, b| family_rank(&a.0).cmp(&family_rank(&b.0)).then(a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase())));
        }
        let target = self.rack.session.racks.get(self.rack.cur()).map(|r| r.name.clone()).unwrap_or_default();
        let by_vendor = self.lib_by_vendor;
        egui::ScrollArea::vertical().id_salt("baie_lib").auto_shrink([false, false]).max_height((ui.available_height() - 38.0).max(60.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.classes.is_empty() && self.scan_rx.is_none() {
                ui.label(RichText::new("Aucun plugin VST3 trouvé. Dossiers parcourus :").color(ua::INK_D));
                for dir in crate::vst::scan::search_paths(&self.rack.session.extra_vst3_paths) {
                    let exists = dir.is_dir();
                    ui.label(RichText::new(format!("{} {}", if exists { "•" } else { "×" }, dir.display())).size(12.5).color(if exists { ua::INK_D2 } else { DIM_INK }));
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Si tes plugins sont ailleurs, ajoute leur dossier dans Réglages. Les plugins VST2 (.dll) et 32 bits ne sont pas pris en charge.").size(12.5).color(ua::INK_D2));
            } else if list.is_empty() && !f.is_empty() {
                ui.label(RichText::new("Aucun résultat.").color(ua::INK_D2));
            }
            let mut group: Option<String> = None;
            let mut open = false;
            for (key, label, c) in &list {
                if group.as_deref() != Some(key.as_str()) {
                    group = Some(key.clone());
                    let store = format!("{}:{key}", if by_vendor { "v" } else { "t" });
                    open = !f.is_empty() || self.open_vendors.contains(&store);
                    let count = list.iter().filter(|x| &x.0 == key).count();
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                    let p = ui.painter();
                    if open || resp.hovered() {
                        p.rect_filled(r, 4.0, hex(0x2E3034));
                    }
                    let mut x = r.left() + 8.0;
                    if !by_vendor {
                        x = tag(p, pos2(x, r.center().y), key, 36.0).right() + 10.0;
                    }
                    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, fit(p, label, &FontId::new(14.0, strong()), r.right() - 36.0 - x), FontId::new(14.0, strong()), hex(0xE4E5E8));
                    p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), regular(12.0), DIM_INK);
                    let resp = resp.hint(if open { format!("{label} : clic pour refermer") } else { format!("{label} : clic pour voir les plugins") });
                    if resp.clicked() && f.is_empty() && !self.open_vendors.remove(&store) {
                        self.open_vendors.insert(store);
                    }
                }
                if open {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click_and_drag());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, 4.0, hex(0x26282B));
                    }
                    let nf = regular(13.0);
                    let indent = if by_vendor { 18.0 } else { 54.0 };
                    let nm = fit(p, &c.name, &nf, r.width() - indent - 8.0);
                    let used = p.text(pos2(r.left() + indent, r.center().y), Align2::LEFT_CENTER, nm, nf, if resp.hovered() { LIT } else { hex(0xC9CBCF) }).width();
                    let extra = if by_vendor { family(&c.sub_categories, &c.name).1.to_string() } else { c.vendor.clone() };
                    let room = r.width() - indent - used - 14.0;
                    if room > 40.0 && !extra.is_empty() {
                        let sf = regular(11.5);
                        p.text(pos2(r.left() + indent + used + 8.0, r.center().y), Align2::LEFT_CENTER, fit(p, &extra, &sf, room), sf, hex(0x6F737A));
                    }
                    if resp.drag_started() {
                        resp.dnd_set_drag_payload(c.clone());
                    }
                    if resp.dragged() {
                        if let Some(pos) = ui.ctx().pointer_interact_pos() {
                            let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("baie_lib_drag")));
                            let g = lp.layout_no_wrap(c.name.clone(), FontId::new(13.0, strong()), ua::LCD);
                            let br = Rect::from_min_size(pos + vec2(14.0, 6.0), g.size() + vec2(16.0, 10.0));
                            lp.rect_filled(br, 4.0, hex(0x3A3D42));
                            lp.rect_stroke(br, 4.0, Stroke::new(1.0, LIT), egui::StrokeKind::Inside);
                            lp.galley(br.min + vec2(8.0, 5.0), g, ua::LCD);
                        }
                    }
                    let hint = format!("{} · double-clic : monter dans « {target} » · ou glisse-le sur le rack", if c.sub_categories.is_empty() { c.vendor.clone() } else { c.sub_categories.replace('|', " · ") });
                    let resp = resp.hint(hint);
                    if resp.double_clicked() {
                        actions.push(Action::Add(c.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Monter dans le rack").clicked() {
                            actions.push(Action::Add(c.clone()));
                            ui.close();
                        }
                    });
                }
            }
        });
        // Nouvelle analyse des plugins installés.
        ui.add_space(2.0);
        let (br, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        let idle = self.scan_rx.is_none();
        let half = (w - 6.0) / 2.0;
        let b1 = Rect::from_min_size(br.min, vec2(half, 26.0));
        let b2 = Rect::from_min_size(pos2(b1.right() + 6.0, br.top()), vec2(half, 26.0));
        if dark_button(ui, b1, egui::Id::unique("baie_scan_new"), "NOUVEAUX", idle, 11.0).hint("Cherche les plugins installés depuis la dernière analyse").clicked() && idle {
            actions.push(Action::Rescan(false));
        }
        if dark_button(ui, b2, egui::Id::unique("baie_scan_all"), "TOUT RÉANALYSER", idle, 11.0).hint("Réanalyse tous les fichiers, même ceux déjà connus").clicked() && idle {
            actions.push(Action::Rescan(true));
        }
    }

    // -----------------------------------------------------------------------
    // Centre : le rack en baie
    // -----------------------------------------------------------------------
    fn baie_center(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        ui.painter().rect_filled(r, 0.0, hex(0x141517));
        let inner = r.shrink(12.0);
        let k = self.rack.cur();
        let mut top = inner.top();
        // Sans aucun son d'entrée, le bandeau rouge du haut le dit déjà.
        if self.diag.problem(&self.rack).is_some_and(|p| !matches!(p, crate::diag::Problem::NoInputData)) {
            let resp = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| self.diag_banner(ui)).response;
            if resp.rect.height() > 0.0 {
                top = resp.rect.bottom() + 10.0;
            }
        }
        let head = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + 78.0));
        self.baie_head(ui, k, head, actions);
        let inb = Rect::from_min_size(pos2(inner.left(), head.bottom() + 10.0), vec2(inner.width(), 56.0));
        self.baie_in(ui, k, inb, actions);
        let outb = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 60.0), inner.max);
        let bay = Rect::from_min_max(pos2(inner.left(), inb.bottom() + 10.0), pos2(inner.right(), outb.top() - 10.0));
        self.baie_bay(ui, k, bay, actions);
        self.baie_out(ui, k, outb, actions);
    }

    /// En-tête : nom, place, occupation, taille, marche / Solo / Muet.
    fn baie_head(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let n_plug = self.rack.chains[k].plugins.len();
        let n_racks = self.rack.chains.len();
        let units = cfg.units.max(n_plug);
        let p = ui.painter().clone();
        let color = rack_color(cfg.color);
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(90));
        let bar = Rect::from_min_size(r.min, vec2(12.0, r.height()));
        p.rect_filled(bar, CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, if cfg.on { color } else { ua::lerp(hex(0x2E3034), color, 0.4) });
        let panel = Rect::from_min_max(pos2(bar.right(), r.top()), r.max);
        ua::anthracite(&p, panel);

        // À droite : marche, Solo, Muet.
        let by = r.center().y - 22.0;
        let mut x = panel.right() - 16.0;
        for what in [2u8, 1, 0] {
            x -= 52.0;
            let br = Rect::from_min_size(pos2(x, by), vec2(52.0, 44.0));
            match what {
                0 => {
                    let b = ua::button(ui, br, egui::Id::unique(("baie_on", cfg.id)), Label::Power, cfg.on.then_some(ua::GREEN), hex(0x06130A), true, 12.0)
                        .hint(if cfg.on { "Allumé : la chaîne traite le son · clic : éteindre (le son passe sans traitement)" } else { "Éteint : le son passe sans traitement · clic : rallumer" });
                    if !self.learn_spot(&b, Target::RackOn(cfg.id), actions) && b.clicked() {
                        actions.push(Action::RackOn(k, !cfg.on));
                    }
                }
                1 => {
                    let b = ua::button(ui, br, egui::Id::unique(("baie_solo", cfg.id)), Label::Text("S"), cfg.solo.then_some(ua::YELLOW), LIT_INK, true, 16.0).hint("Solo : seuls les racks en solo sonnent");
                    if !self.learn_spot(&b, Target::RackSolo(cfg.id), actions) && b.clicked() {
                        actions.push(Action::RackSolo(k, !cfg.solo));
                    }
                }
                _ => {
                    let b = ua::button(ui, br, egui::Id::unique(("baie_mute", cfg.id)), Label::Text("M"), cfg.mute.then_some(ua::RED), Color32::WHITE, true, 16.0)
                        .hint(if cfg.mute { "Muet : clic pour rétablir le son" } else { "Couper la sortie de ce rack" });
                    if !self.learn_spot(&b, Target::RackMute(cfg.id), actions) && b.clicked() {
                        actions.push(Action::RackMute(k, !cfg.mute));
                    }
                }
            }
            x -= 6.0;
        }

        // Taille du rack.
        x -= 14.0;
        let sx = x - 104.0;
        p.text(pos2(sx + 52.0, by + 4.0), Align2::CENTER_CENTER, "TAILLE", caps(11.0), ua::INK_D2);
        for (j, u) in [12usize, 24].into_iter().enumerate() {
            let br = Rect::from_min_size(pos2(sx + j as f32 * 54.0, by + 14.0), vec2(50.0, 28.0));
            let on = cfg.units == u;
            let t = format!("{u} U");
            if ua::button(ui, br, egui::Id::unique(("baie_size", u, cfg.id)), Label::Text(&t), on.then_some(LIT), LIT_INK, true, 12.0)
                .hint(format!("Rack de {u} unités (la place réservée ; un rack plein grandit tout seul)"))
                .clicked()
                && !on
            {
                self.rack.session.racks[k].units = u;
                self.rack.mark_dirty();
            }
        }

        // À gauche : nom, puis place et occupation.
        let left = panel.left() + 16.0;
        let text_w = (sx - left - 16.0).max(60.0);
        let name_r = Rect::from_min_size(pos2(left, r.top() + 12.0), vec2(text_w, 34.0));
        let renaming = matches!(&self.renaming_rack, Some((rk, _)) if *rk == k);
        if renaming {
            let mut done = false;
            let mut cancel = false;
            if let Some((_, text)) = &mut self.renaming_rack {
                ui.scope_builder(UiBuilder::new().max_rect(name_r), |ui| {
                    let te = ui.add(egui::TextEdit::singleline(text).desired_width(name_r.width().min(360.0)).font(FontId::new(20.0, strong())));
                    if ui.input(|x| x.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    } else if te.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                        done = true;
                    } else {
                        te.request_focus();
                    }
                });
            }
            if cancel {
                self.renaming_rack = None;
            } else if done {
                if let Some((_, t)) = self.renaming_rack.take() {
                    self.rack.rename_rack(k, &t);
                }
            }
        } else {
            let nf = FontId::new(28.0, strong());
            let nw = p.text(name_r.left_center(), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, text_w), nf, if cfg.on { LIT } else { SEC_INK }).width();
            let nresp = ui.interact(Rect::from_min_size(name_r.min, vec2(nw, name_r.height())), egui::Id::unique(("baie_name", cfg.id)), Sense::click());
            if nresp.clone().hint(format!("{} · double-clic : renommer · clic droit : couleur, copie, MIDI", cfg.name)).double_clicked() {
                self.renaming_rack = Some((k, cfg.name.clone()));
            }
            nresp.context_menu(|ui| self.rack_menu(ui, k, actions));
        }
        let sub = format!("Rack {} / {n_racks} · {n_plug} plugin{} sur {units} U", k + 1, if n_plug > 1 { "s" } else { "" });
        p.text(pos2(left, r.top() + 58.0), Align2::LEFT_CENTER, fit(&p, &sub, &regular(13.0), text_w), regular(13.0), ua::INK_D2);
    }

    /// Barre d'entrée : canal, trim, phase, signal de test, niveau.
    fn baie_in(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let p = ui.painter().clone();
        ua::anthracite(&p, r);
        let cy = r.center().y;
        let mut x = r.left() + 16.0;
        p.text(pos2(x, cy), Align2::LEFT_CENTER, "ENTRÉE", caps(12.0), ua::INK_D2);
        x += 70.0;

        let sel = Rect::from_min_size(pos2(x, cy - 14.0), vec2(150.0, 28.0));
        let iresp = ui.interact(sel, egui::Id::unique(("baie_in", id)), Sense::click());
        ua::well(&p, sel, false);
        if iresp.hovered() {
            p.rect_stroke(sel, 3.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
        }
        let f = caps(13.0);
        p.text(sel.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(&p, &super::console::input_text(&cfg), &f, sel.width() - 30.0), f, if cfg.has_input() { ua::LCD } else { SEC_INK });
        ua::caret(&p, sel.right_center() - vec2(12.0, 0.0), SEC_INK);
        let iresp = iresp.hint(super::console::input_hint(&cfg));
        let choices = self.input_choices();
        egui::Popup::menu(&iresp).show(|ui| super::console::input_menu(ui, k, &cfg, &choices, actions));
        x = sel.right() + 14.0;

        let mut changed = false;
        let kr = Rect::from_min_size(pos2(x, cy - 20.0), vec2(40.0, 40.0));
        let mut t = (cfg.in_gain_db + 24.0) / 48.0;
        let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("baie_trim", id)), &mut t, 0.5, ua::CYAN, true, 0.5 / 48.0);
        if ch {
            self.rack.session.racks[k].in_gain_db = ((t * 48.0 - 24.0) * 2.0).round() / 2.0;
            changed = true;
        }
        if kresp.double_clicked() {
            self.rack.session.racks[k].in_gain_db = 0.0;
            changed = true;
        }
        kresp.hint("Trim : niveau numérique après la carte · glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        x = kr.right() + 8.0;
        p.text(pos2(x, cy - 13.0), Align2::LEFT_CENTER, "TRIM", caps(11.0), ua::INK_D2);
        let gain = self.rack.session.racks[k].in_gain_db;
        ua::lcd(&p, Rect::from_min_size(pos2(x, cy - 4.0), vec2(76.0, 22.0)), &ua::db_text(gain), ua::LCD, 13.0, false);
        x += 76.0 + 14.0;

        let phr = Rect::from_min_size(pos2(x, cy - 14.0), vec2(34.0, 28.0));
        if ua::button(ui, phr, egui::Id::unique(("baie_phase", id)), Label::Text("Ø"), cfg.invert.then_some(ua::CYAN), LIT_INK, true, 15.0)
            .hint(if cfg.invert { "Phase inversée · clic : remettre" } else { "Inverser la phase de l'entrée" })
            .clicked()
        {
            self.rack.set_rack_invert(k, !cfg.invert);
        }
        x = phr.right() + 8.0;
        let tone = self.rack.engine.controls.test_tone.load(Ordering::Relaxed);
        let tr = Rect::from_min_size(pos2(x, cy - 14.0), vec2(60.0, 28.0));
        if ua::button(ui, tr, egui::Id::unique("baie_tone"), Label::Text("TEST"), tone.then_some(LIT), LIT_INK, true, 12.0)
            .hint("Signal de test 440 Hz à la place des entrées, dans tous les racks à la fois : pour vérifier les chaînes sans micro")
            .clicked()
        {
            self.rack.engine.controls.test_tone.store(!tone, Ordering::Relaxed);
        }
        x = tr.right() + 16.0;

        let mr = Rect::from_min_max(pos2(x, cy - 6.0), pos2(r.right() - 16.0, cy + 6.0));
        if mr.width() > 40.0 {
            let (a, b) = self.rack_meters.get(&id).map_or((widgets::NO_LEVEL, widgets::NO_LEVEL), |s| (s[0].bar(), s[1].bar()));
            ua::hmeter(&p, mr, &[a, b], false);
            ui.interact(mr, egui::Id::unique(("baie_inmeter", id)), Sense::hover()).hint("Niveau d'entrée du rack, après le trim, gauche et droite");
        }
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    /// La baie : montants, une unité par plugin, l'emplacement libre, l'occupation.
    fn baie_bay(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let rack_on = self.rack.session.racks[k].on;
        let units = self.rack.session.racks[k].units;
        let n = self.rack.plugins().len();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(90));
        ua::hgrad(
            &p,
            r,
            &[
                (0.0, hex(0x3A3D42)),
                (0.02, hex(0x55585D)),
                (0.04, hex(0x3A3D42)),
                (0.04, hex(0x1E1F22)),
                (0.96, hex(0x1E1F22)),
                (0.96, hex(0x3A3D42)),
                (0.98, hex(0x55585D)),
                (1.0, hex(0x3A3D42)),
            ],
        );
        let pad_x = (r.width() * 0.045).round();
        let foot = 26.0;
        let list_r = Rect::from_min_max(pos2(r.left() + pad_x, r.top() + 10.0), pos2(r.right() - pad_x, r.bottom() - foot));
        p.text(pos2(r.center().x, r.bottom() - 13.0), Align2::CENTER_CENTER, format!("{n} / {} U OCCUPÉES", units.max(n)), caps(12.0), hex(0x5C6066));
        let drag_lib = egui::DragAndDrop::has_payload_of_type::<ClassEntry>(ui.ctx());
        let sel = self.sel_unit();
        let show_midi = list_r.width() > 640.0;
        let show_meter = list_r.width() > 540.0;
        ui.scope_builder(UiBuilder::new().max_rect(list_r), |ui| {
            egui::ScrollArea::vertical().id_salt(("baie_units", k)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = UNIT_GAP;
                // Place pour le contour de l'unité choisie.
                ui.add_space(2.0);
                for i in 0..n {
                    let (ur, _) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, UNIT_H), Sense::hover());
                    let ur = ur.translate(vec2(2.0, 0.0));
                    self.baie_unit(ui, k, i, n, ur, sel == Some(i), show_midi, show_meter, actions);
                }
                let (br, bresp) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, UNIT_H), Sense::hover());
                let br = br.translate(vec2(2.0, 0.0));
                let hov = drag_lib && ui.rect_contains_pointer(list_r);
                let col = if hov { ua::LCD } else { hex(0x4A4D52) };
                let pp = ui.painter();
                pp.add(egui::Shape::dashed_line(&[br.left_top(), br.right_top(), br.right_bottom(), br.left_bottom(), br.left_top()], Stroke::new(1.0, col), 5.0, 4.0));
                let t = if drag_lib { "DÉPOSE ICI POUR MONTER LE PLUGIN" } else { "+ PLUGIN · GLISSE-LE DEPUIS LA BIBLIOTHÈQUE" };
                pp.text(br.center(), Align2::CENTER_CENTER, t, caps(13.0), if hov { ua::LCD } else { SEC_INK });
                bresp.hint("Monter un plugin : double-clique dessus dans la bibliothèque, ou glisse-le sur le rack");
            });
        });
        // Rack éteint : toute la baie s'assombrit, comme sa tranche sur la Console.
        if !rack_on {
            p.rect_filled(r, 0.0, Color32::from_black_alpha(60));
        }
        // Un plugin de la bibliothèque déposé n'importe où sur la baie : monté en bas de la chaîne.
        let drop = ui.interact(r, egui::Id::unique("baie_drop"), Sense::hover());
        if let Some(entry) = drop.dnd_release_payload::<ClassEntry>() {
            actions.push(Action::Add((*entry).clone()));
        }
    }

    /// Une unité : vis, numéro, marche, famille, nom et marque, commande MIDI, activité, interface.
    #[allow(clippy::too_many_arguments)]
    fn baie_unit(&mut self, ui: &mut egui::Ui, k: usize, i: usize, n: usize, r: Rect, selected: bool, show_midi: bool, show_meter: bool, actions: &mut Vec<Action>) {
        let (uid, bypass, faulted, nans, name, vendor, code, fam, has_editor, editor_open, mix) = {
            let plug = &self.rack.plugins()[i];
            let (code, fam) = family(&plug.entry.sub_categories, &plug.entry.name);
            (
                plug.uid,
                plug.flags.bypass.load(Ordering::Relaxed),
                plug.flags.faulted.load(Ordering::Relaxed),
                plug.flags.nan_events.load(Ordering::Relaxed),
                plug.entry.name.clone(),
                plug.entry.vendor.clone(),
                code,
                fam,
                plug.has_editor(),
                plug.editor.is_some(),
                plug.mix(),
            )
        };
        let level = self.plug_meters.get(&uid).map_or(widgets::NO_LEVEL, |m| m.bar());
        let running = self.rack.engine.is_running();
        let rack_on = self.rack.session.racks[k].on;
        let active = !bypass && !faulted;
        let drag_unit = egui::DragAndDrop::has_payload_of_type::<UnitDrag>(ui.ctx());

        let resp = ui.interact(r, egui::Id::unique(("baie_unit", uid)), Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 3.0, Color32::from_black_alpha(120));
        ua::silver(&p, r);
        if drag_unit && resp.contains_pointer() {
            p.line_segment([r.left_top() - vec2(0.0, 3.0), r.right_top() - vec2(0.0, 3.0)], Stroke::new(2.0, ua::CYAN));
        }
        for y in [r.top() + 12.5, r.bottom() - 12.5] {
            screw(&p, pos2(r.left() + 13.5, y));
            screw(&p, pos2(r.right() - 13.5, y));
        }
        let cy = r.center().y;
        let mut x = r.left() + 30.0;
        p.text(pos2(x, cy), Align2::LEFT_CENTER, format!("{:02}", i + 1), caps(12.0), ua::INK_S2);
        x += 26.0;

        let pw = Rect::from_min_size(pos2(x, cy - 14.0), vec2(34.0, 28.0));
        let (lit, ink) = if faulted { (Some(ua::RED), Color32::WHITE) } else if active { (Some(ua::GREEN), hex(0x06130A)) } else { (None, LIT_INK) };
        let pw_hint = if faulted {
            "Module en erreur : il est contourné pour protéger la sortie · clic : réessayer"
        } else if bypass {
            "Contourné (bypass) · clic : le rallumer"
        } else if !rack_on {
            "Allumé, mais le rack est éteint : toute la chaîne est contournée · clic : contourner ce plugin"
        } else {
            "Allumé : traite le son · clic : le contourner (bypass)"
        };
        let pwr = ua::button(ui, pw, egui::Id::unique(("baie_pw", uid)), Label::Power, lit, ink, false, 12.0).hint(pw_hint);
        if !self.learn_spot(&pwr, Target::Bypass(uid), actions) && pwr.clicked() {
            if faulted || nans > 0 {
                actions.push(Action::ResetFault(k, i));
            } else {
                actions.push(Action::Bypass(k, i, !bypass));
            }
        }
        x = pw.right() + 12.0;
        x = tag(&p, pos2(x, cy), code, 40.0).right() + 12.0;

        // À droite, de droite à gauche : interface, activité, commande MIDI.
        let mut xr = r.right() - 30.0;
        if has_editor {
            let ib = Rect::from_min_size(pos2(xr - 96.0, cy - 14.0), vec2(96.0, 28.0));
            if ua::button(ui, ib, egui::Id::unique(("baie_ed", uid)), Label::Text(if editor_open { "FERMER" } else { "INTERFACE" }), None, LIT_INK, false, 12.0)
                .hint(if editor_open { "Fermer l'interface du plugin" } else { "Ouvrir l'interface du plugin" })
                .clicked()
            {
                actions.push(Action::Editor(k, i));
            }
            xr = ib.left() - 12.0;
        }
        if show_meter {
            let mr = Rect::from_min_max(pos2(xr - 90.0, cy - 4.0), pos2(xr, cy + 4.0));
            let lvl = if running && active && rack_on { level } else { widgets::NO_LEVEL };
            ua::hmeter(&p, mr, &[lvl], true);
            xr = mr.left() - 12.0;
        }
        let line_right = xr;
        if show_midi {
            if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid)) {
                let txt = short_trigger(t).replace(' ', " · ").to_uppercase();
                let g = p.layout_no_wrap(txt.clone(), caps(11.0), ua::AMBER);
                let mr = Rect::from_min_max(pos2(xr - g.size().x - 14.0, cy - 10.0), pos2(xr, cy + 10.0));
                ua::well(&p, mr, true);
                p.text(mr.center(), Align2::CENTER_CENTER, txt, caps(11.0), ua::AMBER);
                xr = mr.left() - 12.0;
            }
        }

        // Nom, marque, état.
        let nf = FontId::new(18.0, strong());
        let err_ink = hex(0xB3261E);
        let name_col = if faulted { err_ink } else if active { ua::INK_S } else { hex(0x6A6D72) };
        let used = p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &name, &nf, (xr - x).max(40.0)), nf, name_col).width();
        let mut tx = x + used + 8.0;
        if xr - tx > 30.0 && !vendor.is_empty() {
            let vf = regular(13.0);
            tx += p.text(pos2(tx, cy + 1.0), Align2::LEFT_CENTER, fit(&p, &vendor, &vf, xr - tx), vf, ua::INK_S2).width() + 8.0;
        }
        let state = if faulted {
            Some(("EN ERREUR", err_ink))
        } else if nans > 0 {
            Some(("VALEURS INVALIDES", hex(0x9A5B00)))
        } else if bypass {
            Some(("CONTOURNÉ", hex(0x5C6066)))
        } else {
            None
        };
        if let Some((s, c)) = state {
            if xr - tx > 60.0 {
                p.text(pos2(tx, cy + 1.0), Align2::LEFT_CENTER, s, caps(11.0), c);
            }
        }
        // Dosage : trait cyan sous le nom.
        if active && mix < 0.995 {
            let lr = Rect::from_min_max(pos2(x, r.bottom() - 9.0), pos2(line_right.max(x + 40.0), r.bottom() - 7.0));
            p.rect_filled(lr, 1.0, Color32::from_black_alpha(46));
            p.rect_filled(Rect::from_min_size(lr.min, vec2(lr.width() * mix, 2.0)), 1.0, ua::CYAN);
        }
        if !active {
            p.rect_filled(r, 3.0, Color32::from_black_alpha(26));
        }
        if selected {
            p.rect_stroke(r.expand(1.0), 4.0, Stroke::new(2.0, LIT), egui::StrokeKind::Outside);
        } else if resp.hovered() {
            p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_white_alpha(170)), egui::StrokeKind::Inside);
        }

        if resp.drag_started() {
            resp.dnd_set_drag_payload(UnitDrag(i));
        }
        if let Some(from) = resp.dnd_release_payload::<UnitDrag>() {
            if from.0 != i {
                actions.push(Action::Move(k, from.0, i));
            }
        }
        let dosage = if mix < 0.995 { format!(" · dosé à {} %", (mix * 100.0).round() as i32) } else { String::new() };
        let resp = resp.hint(format!("{name} · {fam}{dosage} · clic : choisir · double-clic : interface · glisser : déplacer · clic droit : actions"));
        if resp.clicked() {
            self.unit_sel = Some(uid);
        }
        if resp.double_clicked() && has_editor {
            actions.push(Action::Editor(k, i));
        }
        resp.context_menu(|ui| self.unit_menu(ui, k, i, n, actions));
    }

    /// Barre de sortie : sorties, départs, volume, niveau.
    fn baie_out(&mut self, ui: &mut egui::Ui, k: usize, r: Rect, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].clone();
        let id = self.rack.chains[k].id;
        let p = ui.painter().clone();
        ua::anthracite(&p, r);
        let cy = r.center().y;
        let mut x = r.left() + 16.0;
        p.text(pos2(x, cy), Align2::LEFT_CENTER, "SORTIE", caps(12.0), ua::INK_D2);
        x += 70.0;
        let sel = Rect::from_min_size(pos2(x, cy - 14.0), vec2(130.0, 28.0));
        self.ua_out_select(ui, k, &cfg, sel, false, actions);
        x = sel.right() + 16.0;

        // Volume (et vumètre s'il reste de la place) à droite.
        let right = r.right() - 16.0;
        let vol_w = 86.0;
        let fit_sends = ((right - vol_w - 14.0 - x) / SEND_W).floor().max(0.0) as usize;
        let shown = cfg.outs.len().min(fit_sends);
        for (j, o) in cfg.outs.iter().enumerate().take(shown) {
            let label = self.out_name(o);
            let db = cfg.out_db(o);
            let kr = Rect::from_min_size(pos2(x, cy - 18.0), vec2(36.0, 36.0));
            let mut t = 1.0 - ua::fader_pos(db);
            let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("baie_send", id, j)), &mut t, 0.0, if cfg.on { ua::MAGENTA } else { hex(0x7D8187) }, true, 0.01);
            if ch {
                self.rack.set_out_level(k, *o, (ua::fader_db(1.0 - t) * 2.0).round() / 2.0);
            }
            if kresp.double_clicked() {
                self.rack.set_out_level(k, *o, 0.0);
            }
            kresp.hint(format!("Niveau envoyé vers {label} : glisse vers le haut ou le bas · double-clic : 0 dB"));
            let tx = kr.right() + 6.0;
            let nr = Rect::from_min_max(pos2(tx, cy - 20.0), pos2(tx + 96.0, cy - 6.0));
            let f = caps(11.0);
            p.text(nr.left_center(), Align2::LEFT_CENTER, fit(&p, &label.to_uppercase(), &f, nr.width()), f, ua::INK_D2);
            let nresp = ui.interact(nr, egui::Id::unique(("baie_sendname", id, j)), Sense::click()).hint(format!("{label} · clic droit : retirer cette sortie"));
            let o2 = *o;
            nresp.context_menu(|ui| {
                if ui.button(format!("Ne plus envoyer vers {label}")).clicked() {
                    let outs: Vec<OutPair> = cfg.outs.iter().copied().filter(|x| *x != o2).collect();
                    actions.push(Action::SetRoute(k, (cfg.in_l, cfg.in_r), outs));
                    ui.close();
                }
            });
            ua::lcd(&p, Rect::from_min_size(pos2(tx, cy - 4.0), vec2(86.0, 22.0)), &ua::db_text(db), ua::LCD, 12.0, false);
            x = tx + 86.0 + 14.0;
        }
        if shown < cfg.outs.len() {
            let rest = cfg.outs.len() - shown;
            let tr = p.text(pos2(x, cy), Align2::LEFT_CENTER, format!("+ {rest}"), caps(12.0), ua::INK_D2);
            let names: Vec<String> = cfg.outs[shown..].iter().map(|o| self.out_name(o)).collect();
            ui.interact(tr.expand(4.0), egui::Id::unique(("baie_more_sends", id)), Sense::hover())
                .hint(format!("Aussi vers : {} (leurs niveaux sont sur la Console)", names.join(", ")));
            x = tr.right() + 14.0;
        }

        let meter_w = (right - (x + vol_w + 14.0)).min(240.0);
        let vx = if meter_w >= 60.0 { right - meter_w - 14.0 - vol_w } else { right - vol_w };
        let vr = Rect::from_min_size(pos2(vx, cy - 4.0), vec2(vol_w, 24.0));
        p.text(pos2(vr.right(), cy - 14.0), Align2::RIGHT_CENTER, "VOLUME", caps(11.0), ua::INK_D2);
        let (ch, vresp) = ua::drag_lcd(ui, vr, egui::Id::unique(("baie_vol", id)), &mut self.rack.session.racks[k].out_gain_db, -60.0, 12.0, if cfg.mute { ua::RED_INK } else { ua::LCD }, 14.0);
        let mut changed = ch;
        if vresp.double_clicked() {
            self.rack.session.racks[k].out_gain_db = 0.0;
            changed = true;
        }
        vresp.hint("Volume du rack : glisse vers le haut ou le bas, ou molette · double-clic : 0 dB");
        if meter_w >= 60.0 {
            let mr = Rect::from_min_max(pos2(right - meter_w, cy - 6.0), pos2(right, cy + 6.0));
            let (a, b) = self.rack_meters.get(&id).map_or((widgets::NO_LEVEL, widgets::NO_LEVEL), |s| (s[2].bar(), s[3].bar()));
            ua::hmeter(&p, mr, &[a, b], false);
            ui.interact(mr, egui::Id::unique(("baie_outmeter", id)), Sense::hover()).hint("Sortie du rack, après le volume, gauche et droite");
        }
        if changed {
            self.rack.apply_rack_controls(k);
            self.rack.mark_dirty();
        }
    }

    // -----------------------------------------------------------------------
    // À droite : l'unité choisie
    // -----------------------------------------------------------------------
    fn baie_insp(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let inner = r.shrink(14.0);
        let (x0, w) = (inner.left(), inner.width());
        let mut y = inner.top();
        let k = self.rack.cur();
        let n = self.rack.plugins().len();
        let Some(i) = self.sel_unit() else {
            section(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 16.0)), "UNITÉ CHOISIE", "");
            let g = p.layout("Le rack est vide. Monte un plugin depuis la bibliothèque\u{a0}: double-clic, ou glisse-le sur le rack.".to_string(), regular(13.0), ua::INK_D2, w);
            p.galley(pos2(x0, y + 28.0), g, ua::INK_D2);
            return;
        };
        let (uid, name, vendor, fam, bypass, faulted, has_editor, editor_open, mix, latency, cpu) = {
            let plug = &self.rack.plugins()[i];
            (
                plug.uid,
                plug.entry.name.clone(),
                plug.entry.vendor.clone(),
                family(&plug.entry.sub_categories, &plug.entry.name).1,
                plug.flags.bypass.load(Ordering::Relaxed),
                plug.flags.faulted.load(Ordering::Relaxed),
                plug.has_editor(),
                plug.editor.is_some(),
                plug.mix(),
                plug.latency,
                f32::from_bits(plug.flags.cpu.load(Ordering::Relaxed)),
            )
        };
        let safe = self.rack.is_recall_safe(uid);
        let running = self.rack.engine.running.as_ref().map(|nn| nn.sample_rate as f32);

        section(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 16.0)), "UNITÉ CHOISIE", &format!("U{:02}", i + 1));
        y += 16.0 + 12.0;
        let nf = FontId::new(30.0, strong());
        p.text(pos2(x0, y + 16.0), Align2::LEFT_CENTER, fit(&p, &name, &nf, w), nf, ua::LCD);
        y += 36.0;
        let sub = format!("{} · VST3 · {fam}", if vendor.is_empty() { "Éditeur inconnu" } else { &vendor });
        p.text(pos2(x0, y + 8.0), Align2::LEFT_CENTER, fit(&p, &sub, &regular(14.0), w), regular(14.0), ua::INK_D2);
        y += 18.0 + 14.0;

        // Interface et contournement.
        let half = (w - 6.0) / 2.0;
        let b1 = Rect::from_min_size(pos2(x0, y), vec2(half, 36.0));
        let b2 = Rect::from_min_size(pos2(b1.right() + 6.0, y), vec2(half, 36.0));
        if has_editor {
            if ua::button(ui, b1, egui::Id::unique(("baie_insp_ed", uid)), Label::Text(if editor_open { "FERMER L'INTERFACE" } else { "OUVRIR L'INTERFACE" }), (!editor_open).then_some(LIT), LIT_INK, true, 12.0)
                .hint(if editor_open { "Fermer la fenêtre du plugin" } else { "Ouvrir la fenêtre du plugin" })
                .clicked()
            {
                actions.push(Action::Editor(k, i));
            }
        } else {
            dark_button(ui, b1, egui::Id::unique(("baie_insp_ed", uid)), "PAS D'INTERFACE", false, 12.0).hint("Ce plugin n'a pas de fenêtre de réglage");
        }
        let lbl = if faulted { "RÉESSAYER" } else if bypass { "RALLUMER" } else { "CONTOURNER" };
        if dark_button(ui, b2, egui::Id::unique(("baie_insp_byp", uid)), lbl, true, 12.0)
            .hint(if faulted { "Module en erreur : clic pour réessayer" } else if bypass { "Contourné : clic pour le rallumer" } else { "Contourner ce plugin (bypass)" })
            .clicked()
        {
            if faulted {
                actions.push(Action::ResetFault(k, i));
            } else {
                actions.push(Action::Bypass(k, i, !bypass));
            }
        }
        y += 36.0 + 14.0;

        // Mélange.
        let mp = Rect::from_min_size(pos2(x0, y), vec2(w, 76.0));
        ua::anthracite(&p, mp);
        let kr = Rect::from_min_size(pos2(mp.left() + 6.0, mp.center().y - 32.0), vec2(64.0, 64.0));
        let mut t = mix;
        let (ch, kresp) = ua::knob(ui, kr, egui::Id::unique(("baie_mix", uid)), &mut t, 0.0, ua::CYAN, true, 0.01);
        if ch {
            self.rack.set_plugin_mix(uid, (t * 100.0).round() / 100.0);
        }
        if kresp.double_clicked() {
            self.rack.set_plugin_mix(uid, 1.0);
        }
        kresp.hint("Mélange : à fond = 100 % traité · glisse vers le haut ou le bas, ou molette · double-clic : à fond");
        let tx = kr.right() + 10.0;
        p.text(pos2(tx, mp.top() + 22.0), Align2::LEFT_CENTER, "MÉLANGE", caps(12.0), hex(0xF1F2F3));
        p.text(pos2(tx, mp.top() + 42.0), Align2::LEFT_CENTER, "À fond = 100 % traité.", regular(13.0), ua::INK_D2);
        p.text(pos2(tx, mp.top() + 59.0), Align2::LEFT_CENTER, "Tourne pour doser.", regular(13.0), ua::INK_D2);
        y += 76.0 + 14.0;

        let snaps: Vec<(String, Option<(bool, Scope)>)> = self.rack.session.snapshots.iter().map(|s| (s.name.clone(), s.entries.iter().find(|e| e.uid == uid).map(|e| (e.bypass, e.scope)))).collect();
        let all = |sc: Scope| !snaps.is_empty() && snaps.iter().all(|(_, e)| e.map(|x| x.1) == Some(sc));
        let current = if safe { 2 } else if all(Scope::Full) { 0 } else if all(Scope::BypassOnly) { 1 } else { 9 };
        let note = if snaps.is_empty() {
            Some("Pas encore de scène\u{a0}: règle ton rack, puis « Capturer une scène » dans la page Scènes.")
        } else if current == 9 {
            Some("Varie selon la scène (réglé scène par scène dans « Modifier »).")
        } else {
            None
        };
        let note = note.map(|t| p.layout(t.to_string(), regular(12.5), ua::INK_D2, w));
        // Petite fenêtre : d'abord sans latence ni charge, puis sans la remarque ; rien ne se chevauche.
        let bottom_h = 16.0 + 8.0 + 30.0 + 14.0 + 30.0 + 8.0 + 34.0;
        let note_h = note.as_ref().map_or(0.0, |g| g.size().y + 8.0);
        let (show_stats, show_note) = side_fit(inner.bottom() - y - bottom_h, note_h, !snaps.is_empty());

        // Latence et charge.
        let lat_txt = running.map(|sr| format!("{:.1} ms", latency as f32 * 1000.0 / sr).replace('.', ",")).unwrap_or_else(|| "—".into());
        let cpu_txt = if running.is_some() && !bypass && !faulted { format!("{:.1} %", cpu * 100.0).replace('.', ",") } else { "—".into() };
        let half = (w - 8.0) / 2.0;
        let stats = [("LATENCE", lat_txt, "Retard ajouté par ce plugin"), ("CHARGE", cpu_txt, "Part du temps de calcul prise par ce plugin à chaque bloc de son")];
        for (j, (label, val, hint)) in stats.into_iter().enumerate().filter(|_| show_stats) {
            let br = Rect::from_min_size(pos2(x0 + j as f32 * (half + 8.0), y), vec2(half, 50.0));
            ua::well(&p, br, false);
            p.text(br.left_top() + vec2(9.0, 15.0), Align2::LEFT_CENTER, label, caps(11.0), DIM_INK);
            p.text(br.left_top() + vec2(9.0, 34.0), Align2::LEFT_CENTER, val, FontId::new(14.0, strong()), ua::LCD);
            ui.interact(br, egui::Id::unique(("baie_stat", j)), Sense::hover()).hint(hint);
        }
        if show_stats {
            y += STATS_H;
        }

        // Ce que les scènes changent.
        section(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 16.0)), "CE QUE LES SCÈNES CHANGENT", "");
        y += 16.0 + 8.0;
        let weights = [0.40, 0.30, 0.30];
        let seg_w = w - 8.0;
        let mut sx = x0;
        for (j, label) in ["RÉGLAGES + BYPASS", "BYPASS SEUL", "PROTÉGÉ"].into_iter().enumerate() {
            let br = Rect::from_min_size(pos2(sx, y), vec2(seg_w * weights[j], 30.0));
            sx = br.right() + 4.0;
            let on = current == j;
            // Libellé à la taille du bouton : un peu plus petit si l'inspecteur est étroit.
            let mut fs = 11.0;
            while fs > 9.0 && p.layout_no_wrap(label.to_string(), caps(fs), LIT).size().x > br.width() - 10.0 {
                fs -= 0.5;
            }
            let hint = match j {
                0 => "Chaque scène rappelle ses réglages et son état (allumé ou contourné)",
                1 => "Les scènes allument ou contournent ce plugin, sans toucher à ses réglages",
                _ => "Aucune scène ne touche ce plugin, même les prochaines (pratique pour un limiteur de sortie)",
            };
            if ua::button(ui, br, egui::Id::unique(("baie_scope", j, uid)), Label::Text(label), on.then_some(LIT), LIT_INK, true, fs).hint(hint).clicked() && !on {
                match j {
                    2 => actions.push(Action::SetSafe(uid, true)),
                    _ => {
                        if safe {
                            actions.push(Action::SetSafe(uid, false));
                        }
                        let sc = if j == 0 { Scope::Full } else { Scope::BypassOnly };
                        for s in 0..snaps.len() {
                            actions.push(Action::SetScope(s, uid, sc));
                        }
                    }
                }
            }
        }
        y += 30.0 + 8.0;
        if let Some(g) = note.filter(|_| show_note) {
            let h = g.size().y;
            p.galley(pos2(x0, y), g, ua::INK_D2);
            y += h + 8.0;
        }

        // Pied : commande MIDI, déplacer, retirer.
        let list_avail = (inner.bottom() - bottom_h - 14.0 - y).max(30.0);
        let list_h = (snaps.len() as f32 * 30.0).min(list_avail);
        if !snaps.is_empty() {
            let active_scene = self.rack.session.active_snapshot;
            let lr = Rect::from_min_size(pos2(x0, y), vec2(w, list_h));
            ui.scope_builder(UiBuilder::new().max_rect(lr), |ui| {
                // Hauteur imposée : par défaut, egui ne descend pas sous 64 px et déborderait sur la suite.
                egui::ScrollArea::vertical().id_salt("baie_insp_scenes").auto_shrink([false, false]).min_scrolled_height(list_h).max_height(list_h).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (s, (sname, e)) in snaps.iter().enumerate() {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                        let pp = ui.painter();
                        let cur = active_scene == Some(s);
                        if cur {
                            pp.rect_filled(rr, 4.0, hex(0x3A3D42));
                        } else if resp.hovered() {
                            pp.rect_filled(rr, 4.0, hex(0x2E3034));
                        }
                        let cy = rr.center().y;
                        pp.text(pos2(rr.left() + 8.0, cy), Align2::LEFT_CENTER, (s + 1).to_string(), caps(12.0), if cur { ua::YELLOW } else { SEC_INK });
                        let (txt, lit) = match (safe, e) {
                            (true, _) => ("protégé", false),
                            (_, None) => ("absent", false),
                            (_, Some((_, Scope::Ignore))) => ("pas touché", false),
                            (_, Some((true, _))) => ("contourné", false),
                            (_, Some((false, _))) => ("allumé", true),
                        };
                        let st_w = 74.0;
                        let nf = FontId::new(14.0, strong());
                        pp.text(pos2(rr.left() + 30.0, cy), Align2::LEFT_CENTER, fit(pp, sname, &nf, rr.width() - 30.0 - st_w - 22.0), nf, ua::LCD);
                        ua::led(pp, pos2(rr.right() - st_w - 10.0, cy), 4.0, ua::GREEN, lit);
                        pp.text(pos2(rr.right() - st_w, cy), Align2::LEFT_CENTER, txt, FontId::new(12.0, strong()), if lit { hex(0xC9CBCF) } else { DIM_INK });
                        if resp.hint(format!("Scène {} « {sname} » : {txt} · clic : modifier la scène", s + 1)).clicked() {
                            actions.push(Action::EditScene(s));
                        }
                    }
                });
            });
            y += list_h + 14.0;
        }

        // Commande MIDI.
        section(&p, Rect::from_min_size(pos2(x0, y), vec2(w, 16.0)), "COMMANDE MIDI", "");
        y += 16.0 + 8.0;
        let learning = self.learning == Some(Target::Bypass(uid));
        let trig = control::trigger_of(&self.rack.session.midi_bindings, Target::Bypass(uid));
        let wr = Rect::from_min_size(pos2(x0, y), vec2(w - 108.0, 30.0));
        ua::well(&p, wr, false);
        let t = if learning { "Appuie sur la touche MIDI…".to_string() } else { trig.map(|t| format!("{} › contourner", t.label())).unwrap_or_else(|| "Aucune".into()) };
        let tf = regular(13.0);
        p.text(wr.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(&p, &t, &tf, wr.width() - 16.0), tf, if learning { ua::AMBER } else if trig.is_some() { ua::LCD } else { DIM_INK });
        let ar = Rect::from_min_size(pos2(wr.right() + 8.0, y), vec2(100.0, 30.0));
        if ua::button(ui, ar, egui::Id::unique(("baie_learn", uid)), Label::Text("APPRENDRE"), learning.then_some(ua::AMBER), LIT_INK, true, 12.0)
            .hint("Associe une note ou un CC au contournement de ce plugin : clique, puis touche ta pédale ou ton contrôleur")
            .clicked()
        {
            actions.push(Action::Learn(Target::Bypass(uid)));
        }

        // En bas : monter, descendre, retirer.
        let rr = Rect::from_min_size(pos2(x0, inner.bottom() - 34.0), vec2(w, 34.0));
        let mv = Rect::from_min_size(pos2(x0, rr.top() - 8.0 - 30.0), vec2(w, 30.0));
        let half = (w - 6.0) / 2.0;
        let up = Rect::from_min_size(mv.min, vec2(half, 30.0));
        let down = Rect::from_min_size(pos2(up.right() + 6.0, mv.top()), vec2(half, 30.0));
        if dark_button(ui, up, egui::Id::unique(("baie_up", uid)), "MONTER", i > 0, 12.0).hint("Monter ce plugin d'un cran dans la chaîne").clicked() && i > 0 {
            actions.push(Action::Move(k, i, i - 1));
        }
        if dark_button(ui, down, egui::Id::unique(("baie_down", uid)), "DESCENDRE", i + 1 < n, 12.0).hint("Descendre ce plugin d'un cran dans la chaîne").clicked() && i + 1 < n {
            actions.push(Action::Move(k, i, i + 1));
        }
        let resp = ui.interact(rr, egui::Id::unique(("baie_rm", uid)), Sense::click());
        if resp.hovered() {
            p.rect_filled(rr, 5.0, ua::RED.gamma_multiply(0.12));
        }
        p.rect_stroke(rr, 5.0, Stroke::new(2.0, ua::RED), egui::StrokeKind::Inside);
        p.text(rr.center(), Align2::CENTER_CENTER, "RETIRER DU RACK", caps(12.0), ua::RED_INK);
        if resp.hint("Retirer ce plugin du rack (une confirmation est demandée)").clicked() {
            self.confirm_remove = Some((self.rack.chains[k].id, uid));
        }
    }
}
/// Latence et charge, dans la colonne du plugin choisi.
const STATS_H: f32 = 50.0 + 14.0;

/// Ce qui tient dans la colonne du plugin choisi : (latence et charge, remarque sur les scènes).
/// `room` : hauteur entre le mélange et le pied (commande MIDI, déplacer, retirer).
fn side_fit(room: f32, note_h: f32, scenes: bool) -> (bool, bool) {
    // Titre et trois choix, puis au moins une scène ; le pied tolère 10 px de moins.
    let need = 24.0 + 38.0 + if scenes { 44.0 } else { 0.0 } - 10.0;
    (room >= need + note_h + STATS_H, room >= need + note_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fenêtre de 1200 × 640 : 166 px sans bandeau de panne, 106 px avec.
    #[test]
    fn the_plugin_column_never_overlaps() {
        assert_eq!(side_fit(166.0, 0.0, true), (true, true), "comme avant");
        assert_eq!(side_fit(166.0, 40.0, true), (false, true), "la remarque prend la place de la latence");
        assert_eq!(side_fit(106.0, 0.0, true), (false, true), "bandeau de panne");
        assert_eq!(side_fit(106.0, 40.0, true), (false, false), "bandeau et remarque : la liste des scènes reste");
        assert_eq!(side_fit(106.0, 40.0, false), (false, true), "sans scène, la remarque dit quoi faire");
        assert_eq!(side_fit(400.0, 40.0, true), (true, true));
    }
}
