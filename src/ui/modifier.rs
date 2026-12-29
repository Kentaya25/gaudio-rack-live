//! « Modifier la scène », au centre de la page Scènes : nom, pense-bête, commande MIDI, et ce que la scène
//! modifie, rack par rack. Rien ne s'entend avant le prochain rappel ; GO et les racks restent autour.

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Painter, Rect, Response, Sense, Stroke, StrokeKind, UiBuilder};

use super::baie::{dark_button, regular};
use super::console::LIT;
use super::racks::fit;
use super::scenes::REMOVE_INK;
use super::stage::{one_line, DIM};
use super::ua::{self, caps, hex};
use super::{Action, App};
use crate::rack::Words;
use crate::control::{self, Target};
use crate::session::Scope;
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::Hint;

/// Les trois choix, dans l'ordre des colonnes : ce qu'ils disent, ce qu'ils font.
const SCOPES: [(Scope, [&str; 2], &str); 3] = [
    (Scope::Full, ["RÉGLAGES", "+ BYPASS"], "réglages et bypass"),
    (Scope::BypassOnly, ["BYPASS", "SEUL"], "bypass seul, réglages inchangés"),
    (Scope::Ignore, ["NE PAS", "TOUCHER"], "ne pas toucher"),
];
/// Largeur d'une colonne de cases, et d'une case.
const COL: f32 = 72.0;
const CELL: f32 = 60.0;
/// Hauteur des titres de colonnes.
const HEADS: f32 = 34.0;
/// Bande de couleur du rack, et début de son nom.
const BAND: f32 = 7.0;
const NAME_X: f32 = 16.0;
/// Une colonne de racks reste lisible à partir de là.
const MIN_COL: f32 = 380.0;
const COL_GAP: f32 = 16.0;

/// Un plugin dans la liste.
struct Line {
    uid: u64,
    name: String,
    /// `None` : protégé, aucune scène n'y touche.
    scope: Option<Scope>,
    /// La scène l'éteint.
    bypass: bool,
}

struct Block {
    rack: u64,
    name: String,
    color: Color32,
    lines: Vec<Line>,
}

/// Case du rack : tous ses plugins font ce choix, certains seulement, ou aucun.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whole {
    All,
    Some,
    None,
}

/// État de la case `of` du rack, d'après le choix de ses plugins (les protégés ne comptent pas).
fn whole(scopes: &[Option<Scope>], of: Scope) -> Whole {
    let with = scopes.iter().flatten().filter(|s| **s == of).count();
    match with {
        0 => Whole::None,
        n if n == scopes.iter().flatten().count() => Whole::All,
        _ => Whole::Some,
    }
}

/// Répartit des racks de ces hauteurs en `n` colonnes, sans changer leur ordre, la plus haute colonne
/// restant la plus basse possible. Rend où commence chaque colonne.
fn balance(heights: &[f32], n: usize, gap: f32) -> Vec<usize> {
    let cut = |most: f32| {
        let (mut starts, mut used) = (vec![0], 0.0);
        for (i, h) in heights.iter().enumerate() {
            if used > 0.0 && used + gap + h > most {
                starts.push(i);
                used = *h;
            } else {
                used += h + if used > 0.0 { gap } else { 0.0 };
            }
        }
        starts
    };
    // Hauteurs possibles d'une colonne : celles d'une suite de racks.
    let mut tries: Vec<f32> = (0..heights.len()).flat_map(|a| (a..heights.len()).map(move |b| (a, b))).map(|(a, b)| heights[a..=b].iter().sum::<f32>() + (b - a) as f32 * gap).collect();
    tries.sort_by(f32::total_cmp);
    let tallest = heights.iter().copied().fold(0.0, f32::max);
    tries.into_iter().filter(|m| *m >= tallest).map(|m| cut(m + 0.01)).find(|s| s.len() <= n.max(1)).unwrap_or_else(|| vec![0])
}

/// Hauteur de la plus haute colonne.
fn tallest(heights: &[f32], starts: &[usize], gap: f32) -> f32 {
    (0..starts.len())
        .map(|c| {
            let part = &heights[starts[c]..starts.get(c + 1).copied().unwrap_or(heights.len())];
            part.iter().sum::<f32>() + part.len().saturating_sub(1) as f32 * gap
        })
        .fold(0.0, f32::max)
}

/// Champ de texte posé dans un puits, sans cadre à lui.
pub(super) fn text_field(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &mut String, font: FontId, ink: Color32, empty: &str) -> Response {
    ui.scope_builder(UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.add(
            egui::TextEdit::singleline(text)
                .id(id)
                .frame(Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(font.clone())
                .text_color(ink)
                .hint_text(egui::RichText::new(empty).font(font).color(ua::SOFT))
                .desired_width(r.width())
                .char_limit(200)
                .align(Align2::LEFT_CENTER),
        )
    })
    .inner
}

/// Un champ de l'éditeur : son titre, son puits, et le texte dedans.
fn field(ui: &mut egui::Ui, title: &str, well: Rect, id: egui::Id, text: &mut String, font: FontId, empty: &str) -> bool {
    let p = ui.painter().clone();
    p.text(pos2(well.left(), well.top() - 11.0), Align2::LEFT_CENTER, title, caps(13.0), DIM);
    ua::well(&p, well, false);
    let resp = text_field(ui, well.shrink2(vec2(12.0, 0.0)), id, text, font, LIT, empty);
    // Tout le puits répond, pas seulement le texte.
    if ui.interact(well, id.with("well"), Sense::click()).clicked() {
        resp.request_focus();
    }
    if resp.has_focus() {
        p.rect_stroke(well, 3.0, Stroke::new(2.0, LIT), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_stroke(well, 3.0, Stroke::new(1.0, Color32::from_white_alpha(70)), StrokeKind::Inside);
    }
    resp.changed()
}

/// Une case. `strong` : celle du rack, plus claire que celles des plugins.
fn cell(ui: &mut egui::Ui, r: Rect, id: egui::Id, state: Whole, strong: bool, on: bool, name: &str) -> Response {
    let resp = ui.interact(r, id, if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, on, state == Whole::All, name));
    let p = ui.painter();
    if state == Whole::All {
        let (a, b) = if strong { (hex(0xFFFFFF), ua::PALE_TOP) } else { (hex(0xB9BDC3), ua::INK_D2) };
        ua::vgrad_rounded(p, r, a, b);
        p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_black_alpha(150)), StrokeKind::Inside);
        let (c, s) = (r.center(), (r.height() / 26.0).clamp(0.7, 1.1));
        p.add(egui::Shape::line(vec![c + vec2(-6.0, 0.5) * s, c + vec2(-2.0, 4.5) * s, c + vec2(6.5, -5.0) * s], Stroke::new(2.4, ua::INK)));
        return resp;
    }
    let hot = on && resp.hovered();
    p.rect_filled(r, 3.0, if hot { ua::RULE_HI } else { ua::DEEP });
    let edge = if state == Whole::Some { Stroke::new(2.0, ua::INK_D3) } else { Stroke::new(1.0, if hot { ua::INK_D3 } else { ua::SEC_FADE }) };
    p.rect_stroke(r, 3.0, edge, StrokeKind::Inside);
    if state == Whole::Some {
        // Une partie des plugins du rack seulement : un trait, comme une case à moitié cochée.
        p.line_segment([r.center() - vec2(6.0, 0.0), r.center() + vec2(6.0, 0.0)], Stroke::new(2.4, ua::INK_D));
    }
    resp
}

/// Les trois titres de colonnes, calés à droite.
fn heads(p: &Painter, r: Rect) {
    for (i, (_, words, _)) in SCOPES.iter().enumerate() {
        let x = r.right() - (2 - i) as f32 * COL - COL / 2.0;
        for (j, t) in words.iter().enumerate() {
            p.text(pos2(x, r.bottom() - 25.0 + j as f32 * 15.0), Align2::CENTER_CENTER, t, caps(13.0), ua::INK_D);
        }
    }
}

/// Mesures d'un rack dans la liste : ligne de plugin, ligne du rack.
#[derive(Clone, Copy)]
struct Rows {
    line: f32,
    head: f32,
    state_w: f32,
}

impl Rows {
    fn height(&self, b: &Block) -> f32 {
        self.head + b.lines.len() as f32 * self.line
    }
}

impl App {
    /// Ce que la scène `idx` fait de chaque plugin, rack par rack.
    fn scene_blocks(&self, idx: usize) -> Vec<Block> {
        let s = &self.rack.session;
        let snap = &s.snapshots[idx];
        let mut out = Vec::new();
        for (ch, cfg) in self.rack.chains.iter().zip(&s.racks) {
            let lines: Vec<Line> = ch
                .plugins
                .iter()
                .map(|p| {
                    let e = snap.entries.iter().find(|e| e.uid == p.uid);
                    let scope = e.map_or(Scope::Ignore, |e| e.scope);
                    Line { uid: p.uid, name: p.entry.name.clone(), scope: (!s.recall_safe.contains(&p.uid)).then_some(scope), bypass: e.is_some_and(|e| e.bypass) }
                })
                .collect();
            if !lines.is_empty() {
                out.push(Block { rack: ch.id, name: cfg.name.clone(), color: rack_color(cfg.color), lines });
            }
        }
        out
    }

    pub(super) fn scene_editor(&mut self, ui: &mut egui::Ui, r: Rect, k: usize, small: bool, actions: &mut Vec<Action>) {
        let or = |big: f32, tiny: f32| if small { tiny } else { big };
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        p.rect_stroke(r, 6.0, Stroke::new(2.0, LIT), StrokeKind::Inside);
        let inner = r.shrink(or(14.0, 10.0));
        let gap = or(10.0, 7.0);

        // Titre et FERMER.
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), or(28.0, 24.0)));
        let cy = head.center().y;
        let close = Rect::from_min_size(pos2(inner.right() - or(104.0, 90.0), cy - or(16.0, 14.0)), vec2(or(104.0, 90.0), or(32.0, 28.0)));
        let t = p.text(pos2(inner.left(), cy), Align2::LEFT_CENTER, format!("Modifier la scène {}", k + 1), caps(or(20.0, 17.0)), LIT);
        let sf = regular(or(15.0, 14.0));
        // La phrase entière, ou la plus courte qui tient : jamais coupée au milieu.
        let room = close.left() - 12.0 - t.right() - 12.0;
        let says = ["Rien ne s'entend avant le prochain rappel · touches de jeu en pause", "Rien ne s'entend avant le prochain rappel", "Touches de jeu en pause"];
        if let Some(s) = says.into_iter().find(|s| p.layout_no_wrap(s.to_string(), sf.clone(), DIM).size().x <= room) {
            p.text(pos2(t.right() + 12.0, cy + 1.0), Align2::LEFT_CENTER, s, sf, DIM);
        }
        let closed = dark_button(ui, close, egui::Id::unique("sc_close"), "FERMER", true, 13.0).hint("Revenir à la scène en cours ; tout est déjà enregistré").clicked();

        // Nom, pense-bête, commande MIDI.
        let (fh, fg) = (or(44.0, 34.0), gap + 2.0);
        let top = head.bottom() + gap + 18.0 + or(4.0, 2.0);
        let (name_w, midi_w, learn_w) = (or(220.0, 150.0), or(218.0, 196.0), or(104.0, 96.0));
        let name_r = Rect::from_min_size(pos2(inner.left(), top), vec2(name_w, fh));
        let midi_r = Rect::from_min_size(pos2(inner.right() - midi_w, top), vec2(midi_w, fh));
        let note_r = Rect::from_min_max(pos2(name_r.right() + fg, top), pos2(midi_r.left() - fg, top + fh));
        let snap = &self.rack.session.snapshots[k];
        let mut name = snap.name.clone();
        // Le pense-bête tient sur une ligne, comme à l'écran.
        let mut note = if snap.note.contains('\n') { one_line(&snap.note) } else { snap.note.clone() };
        if field(ui, "NOM", name_r, egui::Id::unique(("sc_name", k)), &mut name, caps(or(21.0, 17.0)), "Nom de la scène") {
            self.rack.write(Words::Scene(k), &name);
        }
        if field(ui, "PENSE-BÊTE", note_r, egui::Id::unique(("sc_note", k)), &mut note, regular(or(17.0, 15.0)), "À lire en jouant…") {
            self.rack.write(Words::Note(k), &note);
        }
        p.text(pos2(midi_r.left(), midi_r.top() - 11.0), Align2::LEFT_CENTER, "COMMANDE MIDI", caps(13.0), DIM);
        let learn = Rect::from_min_max(pos2(midi_r.right() - learn_w, top), midi_r.max);
        let well = Rect::from_min_max(midi_r.min, pos2(learn.left() - 6.0, midi_r.bottom()));
        ua::well(&p, well, false);
        let waiting = self.learning == Some(Target::Scene(k));
        let (text, ink) = match control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(k)) {
            _ if waiting => ("En attente…".to_string(), ua::AMBER),
            Some(t) => (t.tag(), ua::AMBER),
            None => ("Aucune".to_string(), ua::SOFT),
        };
        let mf = caps(14.0);
        p.text(pos2(well.left() + 12.0, well.center().y), Align2::LEFT_CENTER, fit(&p, &text, &mf, well.width() - 18.0), mf, ink);
        if dark_button(ui, learn, egui::Id::unique("sc_learn"), "APPRENDRE", true, 13.0)
            .hint("Clique, puis touche ta pédale, ton contrôleur ou une touche du clavier : elle rappellera cette scène")
            .clicked()
        {
            actions.push(Action::Learn(Target::Scene(k)));
        }

        // Rappeler, remplacer, supprimer.
        let bh = or(40.0, 32.0);
        let (bw, bg, f) = (or(150.0, 110.0), or(10.0, 8.0), or(14.0, 13.0));
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - bh), inner.max);
        let recall = Rect::from_min_size(foot.min, vec2(bw, bh));
        let remove = Rect::from_min_size(pos2(foot.right() - bw, foot.top()), vec2(bw, bh));
        let update = Rect::from_min_max(pos2(recall.right() + bg, foot.top()), pos2(remove.left() - bg, foot.bottom()));
        if dark_button(ui, recall, egui::Id::unique("sc_recall"), "RAPPELER", true, f).hint("Rappelle cette scène tout de suite").clicked() {
            actions.push(Action::SnapRecall(k));
        }
        if dark_button(ui, update, egui::Id::unique("sc_update"), "REMPLACER PAR LES RÉGLAGES ACTUELS…", true, f)
            .hint("Enregistre les réglages de maintenant dans cette scène (une confirmation est demandée)")
            .clicked()
        {
            self.confirm_scene_update = Some(k);
        }
        if ua::button_ink(ui, remove, egui::Id::unique("sc_remove"), "SUPPRIMER…", REMOVE_INK, f).hint("Supprime cette scène (une confirmation est demandée)").clicked() {
            self.confirm_scene_delete = Some(k);
        }

        let list = Rect::from_min_max(pos2(inner.left(), top + fh + gap), pos2(inner.right(), foot.top() - gap));
        self.scene_matrix(ui, list, k, small, actions);
        if closed {
            self.close_scene_editor();
        }
    }

    /// « Ce que la scène modifie » : une ligne par plugin, une case par choix, et les cases du rack entier.
    fn scene_matrix(&self, ui: &mut egui::Ui, r: Rect, k: usize, small: bool, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let title = caps(if small { 14.0 } else { 15.0 });
        let blocks = self.scene_blocks(k);
        if blocks.is_empty() {
            p.text(pos2(r.left(), r.top() + 17.0), Align2::LEFT_CENTER, "CE QUE LA SCÈNE MODIFIE", title, DIM);
            p.text(pos2(r.left(), r.top() + 48.0), Align2::LEFT_CENTER, "Aucun plugin dans tes racks : monte-les dans la page Rack.", regular(16.0), ua::INK_D);
            return;
        }
        let rows = if small { Rows { line: 28.0, head: 32.0, state_w: 74.0 } } else { Rows { line: 30.0, head: 33.0, state_w: 68.0 } };
        let gap = if small { 6.0 } else { 5.0 };
        let view = Rect::from_min_max(pos2(r.left(), r.top() + HEADS + gap), r.max);
        let heights: Vec<f32> = blocks.iter().map(|b| rows.height(b)).collect();
        // Le moins de colonnes possible, tant que tout se voit sans défiler.
        let most = if small { 1 } else { (((r.width() + COL_GAP) / (MIN_COL + COL_GAP)).floor() as usize).clamp(1, blocks.len()) };
        let starts = (1..=most).map(|n| balance(&heights, n, gap)).find(|s| tallest(&heights, s, gap) <= view.height() + 0.5).unwrap_or_else(|| balance(&heights, most, gap));
        let cols = starts.len();
        let content = tallest(&heights, &starts, gap);
        let scrolls = content > view.height() + 0.5;
        let room = r.width() - if scrolls { 14.0 } else { 0.0 };
        let w = ((room - (cols - 1) as f32 * COL_GAP) / cols as f32).floor();
        for c in 0..cols {
            let x = r.left() + c as f32 * (w + COL_GAP);
            heads(&p, Rect::from_min_size(pos2(x, r.top()), vec2(w, HEADS)));
        }
        if w - 3.0 * COL > 230.0 {
            p.text(pos2(r.left(), r.top() + HEADS - 10.0), Align2::LEFT_CENTER, "CE QUE LA SCÈNE MODIFIE", title, DIM);
        } else {
            p.text(pos2(r.left(), r.top() + HEADS - 26.0), Align2::LEFT_CENTER, "CE QUE LA", title.clone(), DIM);
            p.text(pos2(r.left(), r.top() + HEADS - 9.0), Align2::LEFT_CENTER, "SCÈNE MODIFIE", title, DIM);
        }
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(view), |ui| {
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical().id_salt(("sc_matrix", k)).auto_shrink([false, false]).show(ui, |ui| {
                    let (all, _) = ui.allocate_exact_size(vec2(room, content), Sense::hover());
                    for c in 0..cols {
                        let mut at = pos2(all.left() + c as f32 * (w + COL_GAP), all.top());
                        for (b, h) in blocks.iter().zip(&heights).take(starts.get(c + 1).copied().unwrap_or(blocks.len())).skip(starts[c]) {
                            scene_block(ui, Rect::from_min_size(at, vec2(w, *h)), b, k, rows, actions);
                            at.y += h + gap;
                        }
                    }
                })
            })
            .inner;
        if scrolls {
            let track = Rect::from_min_max(pos2(r.right() - 6.0, view.top()), view.max);
            p.rect_filled(track, 3.0, ua::BAR_BG);
            ua::scroll_mark(&p, track, out.state.clamped_offset().y, view.height(), content);
        }
    }

    /// Referme « Modifier la scène » ; une scène garde toujours un nom.
    pub(super) fn close_scene_editor(&mut self) {
        let Some(idx) = self.editing_scene.take() else { return };
        if self.rack.session.snapshots.get(idx).is_some_and(|s| s.name.trim().is_empty()) {
            self.rack.write(Words::Scene(idx), &format!("Scène {}", idx + 1));
        }
    }
}

/// Un rack : sa ligne, avec une case par choix pour tous ses plugins, puis ses plugins.
fn scene_block(ui: &mut egui::Ui, r: Rect, b: &Block, scene: usize, rows: Rows, actions: &mut Vec<Action>) {
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter().clone();
    p.rect_filled(r, 4.0, ua::TILE);
    let head = Rect::from_min_size(r.min, vec2(r.width(), rows.head));
    p.rect_filled(head, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, ua::EDGE);
    p.rect_filled(Rect::from_min_size(r.min, vec2(BAND, r.height())), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, b.color);
    let x = r.left() + NAME_X;
    let cells = r.right() - 3.0 * COL;
    let place = |i: usize, cy: f32, h: f32| Rect::from_center_size(pos2(cells + (i as f32 + 0.5) * COL, cy), vec2(CELL, h));
    let nf = caps(16.0);
    p.text(pos2(x, head.center().y), Align2::LEFT_CENTER, fit(&p, &b.name, &nf, cells - 6.0 - x), nf, LIT);
    let scopes: Vec<Option<Scope>> = b.lines.iter().map(|l| l.scope).collect();
    let free = scopes.iter().any(Option::is_some);
    for (i, (s, _, what)) in SCOPES.iter().enumerate() {
        let resp = cell(ui, place(i, head.center().y, rows.head - 8.0), egui::Id::unique(("sc_rack_scope", b.rack, i)), whole(&scopes, *s), true, free, &format!("{} : {what}", b.name));
        let hint = if free { format!("Tout le rack « {} » : {what}", b.name) } else { "Tous les plugins de ce rack sont protégés".to_string() };
        if resp.hint(hint).clicked() {
            actions.push(Action::SetRackScope(scene, b.rack, *s));
        }
    }
    for (j, l) in b.lines.iter().enumerate() {
        let lr = Rect::from_min_size(pos2(r.left(), head.bottom() + j as f32 * rows.line), vec2(r.width(), rows.line));
        let cy = lr.center().y;
        if j > 0 {
            p.line_segment([pos2(lr.left() + BAND, lr.top()), pos2(lr.right(), lr.top())], Stroke::new(1.0, ua::RULE));
        }
        let name_font = FontId::new(15.0, strong());
        let mut ink = LIT;
        let right = match l.scope {
            None => {
                // Protégé : aucune scène n'y touche ; il se libère d'ici.
                let br = Rect::from_min_size(pos2(lr.right() - 6.0 - 154.0, cy - (rows.line - 4.0) / 2.0), vec2(154.0, rows.line - 4.0));
                if dark_button(ui, br, egui::Id::unique(("sc_unsafe", l.uid)), "NE PLUS PROTÉGER", true, 13.0).hint(format!("Les scènes pourront de nouveau modifier {}", l.name)).clicked() {
                    actions.push(Action::SetSafe(l.uid, false));
                }
                let tf = caps(13.0);
                let tw = p.layout_no_wrap("PROTÉGÉ".into(), tf.clone(), ua::INK).size().x + 14.0;
                let tr = Rect::from_min_size(pos2(br.left() - 8.0 - tw, cy - 10.0), vec2(tw, 20.0));
                p.rect_filled(tr, 3.0, ua::AMBER);
                p.text(tr.center(), Align2::CENTER_CENTER, "PROTÉGÉ", tf, ua::INK);
                tr.left()
            }
            Some(scope) => {
                for (i, (s, _, what)) in SCOPES.iter().enumerate() {
                    let state = if scope == *s { Whole::All } else { Whole::None };
                    let resp = cell(ui, place(i, cy, rows.line - 4.0), egui::Id::unique(("sc_scope", l.uid, i)), state, false, true, &format!("{} · {} : {what}", b.name, l.name));
                    if resp.hint(format!("{} : {what}", l.name)).clicked() && scope != *s {
                        actions.push(Action::SetScope(scene, l.uid, *s));
                    }
                }
                if scope == Scope::Ignore {
                    ink = DIM;
                    cells
                } else {
                    // Ce que la scène fera du plugin.
                    let sx = cells - rows.state_w;
                    let (word, ink) = if l.bypass { ("Bypass", DIM) } else { ("Allumé", ua::TITLE) };
                    if l.bypass {
                        p.circle_stroke(pos2(sx + 4.0, cy), 3.3, Stroke::new(1.2, ua::INK_D3));
                    } else {
                        ua::led(&p, pos2(sx + 4.0, cy), 4.0, ua::GREEN, true);
                    }
                    p.text(pos2(sx + 14.0, cy), Align2::LEFT_CENTER, word, regular(13.0), ink);
                    sx
                }
            }
        };
        p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &l.name, &name_font, right - 8.0 - x), name_font, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rack_cell_sums_up_its_plugins() {
        let (f, b, n) = (Some(Scope::Full), Some(Scope::BypassOnly), Some(Scope::Ignore));
        assert_eq!(whole(&[f, f, None], Scope::Full), Whole::All, "un plugin protégé ne compte pas");
        assert_eq!(whole(&[f, f, None], Scope::Ignore), Whole::None);
        assert_eq!((whole(&[f, b], Scope::Full), whole(&[f, b], Scope::BypassOnly), whole(&[f, b], Scope::Ignore)), (Whole::Some, Whole::Some, Whole::None));
        assert_eq!(whole(&[n], Scope::Ignore), Whole::All);
        assert_eq!(whole(&[None], Scope::Full), Whole::None, "tout est protégé");
    }

    #[test]
    fn racks_share_the_columns_in_order() {
        // Planche « Modifier la scène » : trois racks à gauche, cinq à droite.
        let h = [183.0, 123.0, 123.0, 123.0, 93.0, 93.0, 123.0, 93.0];
        assert_eq!(balance(&h, 2, 5.0), vec![0, 3]);
        assert_eq!(balance(&h, 1, 5.0), vec![0]);
        for n in 1..=8 {
            let s = balance(&h, n, 5.0);
            assert!(s.len() <= n && s[0] == 0 && s.windows(2).all(|w| w[0] < w[1]), "{n} : {s:?}");
        }
        assert!(tallest(&h, &balance(&h, 3, 5.0), 5.0) < tallest(&h, &balance(&h, 2, 5.0), 5.0));
        assert_eq!(balance(&[50.0], 3, 5.0), vec![0], "un seul rack : une colonne");
    }
}
