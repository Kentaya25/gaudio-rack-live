//! Jouer (F11) : la page du concert, en plein écran (planches validées le 28/12). Elle se lit à deux
//! mètres : la scène en cours, la suivante dans le GO, l'heure et le niveau du maître. Si le son est
//! coupé ou en panne, toute la barre du haut devient rouge et rien d'autre ne bouge. Aucune commande
//! de modification ici : les scènes se préparent dans la page Scènes. Un verrou bloque Échap, F11 et
//! la fermeture de la fenêtre.

use crate::rack::Cure;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Galley, Painter, Rect, Sense, Stroke, StrokeKind, UiBuilder};

use super::baie::regular;
use super::console::{duration_text, rack_tag, Fault, Tag, INFO_H, LIT};
use super::racks::fit;
use super::scenes::GoLine;
use super::ua::{self, caps, hex, Label};
use super::{Action, App};
use crate::control::{self, Target, Trigger};
use crate::ui::theme::rack_color;
use crate::ui::widgets::{self, Hint};

/// Petits textes sur le sombre.
pub(super) const DIM: Color32 = ua::SCALE_INK;
/// Scènes déjà passées.
pub(super) const PAST: Color32 = hex(0x9EA2A8);
/// Vert lisible sur le sombre.
pub(super) const GREEN_INK: Color32 = ua::GREEN_INK;
const GO_INK: Color32 = ua::GO_INK;
/// Aucun texte plus petit.
pub(super) const MIN_TEXT: f32 = 13.0;
/// Durée d'appui pour déverrouiller : on ne sort pas par un clic malheureux.
const HOLD: f32 = 1.5;

/// Mesures de la page : la planche de 1600 × 1000, ou celle du petit portable (1280 × 720), mise à
/// l'échelle de l'écran. Ce qui reste en hauteur va au GO et à la scène en cours.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fit {
    small: bool,
    s: f32,
    top: f32,
    left: f32,
    right: f32,
    pad: f32,
    gap: f32,
    display: f32,
    changes: f32,
    go: f32,
}

impl Fit {
    fn of(w: f32, h: f32) -> Self {
        let room = (w / 1600.0).min(h / 1000.0);
        let small = room < 0.86;
        let s = if !small {
            room.min(1.7)
        } else {
            let up = (w / 1280.0).min(h / 720.0);
            if up >= 1.0 { up.min(1.2) } else { (w / 1200.0).min(h / 640.0).clamp(0.75, 1.0) }
        };
        let d = |v: f32| (v * s).round();
        let mut z = if small {
            Fit { small, s, top: d(72.0), left: d(232.0), right: d(240.0), pad: d(12.0), gap: d(10.0), display: d(262.0), changes: d(52.0), go: d(260.0) }
        } else {
            Fit { small, s, top: d(92.0), left: d(320.0), right: d(320.0), pad: d(16.0), gap: d(12.0), display: d(348.0), changes: d(192.0), go: d(282.0) }
        };
        let rest = h - z.top - INFO_H - 2.0 * (z.pad + z.gap) - z.display - z.changes;
        let extra = rest - z.go;
        if extra > 0.0 {
            // Écran haut : la scène en cours et le GO grandissent ensemble.
            z.display += (extra * 0.45).round();
            z.go = rest - (extra * 0.45).round();
        } else {
            let least = d(150.0);
            z.display -= (least - rest).max(0.0);
            z.go = rest.max(least);
        }
        z
    }
    /// Mesures sans mise à l'échelle, pour les racks de la page Scènes.
    pub(super) fn plain(small: bool) -> Self {
        Fit { small, s: 1.0, top: 0.0, left: 0.0, right: 0.0, pad: 0.0, gap: 0.0, display: 0.0, changes: 0.0, go: 0.0 }
    }
    /// Une longueur, à l'échelle.
    fn d(&self, v: f32) -> f32 {
        (v * self.s).round()
    }
    /// Une taille de texte, à l'échelle.
    fn t(&self, v: f32) -> f32 {
        (v * self.s).round().max(MIN_TEXT)
    }
    /// La valeur de la grande planche ou de la petite.
    fn or(&self, big: f32, small: f32) -> f32 {
        if self.small { small } else { big }
    }
}

/// Forme des cartes des racks, de la plus grande à la plus serrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Card {
    /// Nom, étiquette et niveau l'un sous l'autre.
    Full,
    /// L'étiquette et le niveau partagent une ligne.
    Row,
    /// Le nom et l'étiquette sur une ligne, le niveau dessous.
    Line,
    /// Le nom, puis l'étiquette ou le niveau dessous (page Scènes).
    Tight,
}

/// Forme, hauteur et écart des cartes pour que tous les racks se voient d'un coup ; au-delà, la
/// liste défile.
pub(super) fn cards(room: f32, n: usize, z: &Fit) -> (Card, f32, f32) {
    let n = n.max(1) as f32;
    let share = |gap: f32| ((room - (n - 1.0) * gap) / n).floor();
    let gap = z.d(z.or(8.0, 6.0));
    let h = share(gap);
    if !z.small && h >= z.d(80.0) {
        return (Card::Full, h.min(z.d(92.0)), gap);
    }
    if h >= z.d(47.0) {
        return (Card::Row, h.min(z.d(72.0)), gap);
    }
    let gap = z.d(5.0);
    (Card::Line, share(gap).clamp(z.d(38.0), z.d(46.0)), gap)
}

/// Mesures de l'afficheur de la scène en cours.
pub(super) struct DisplayLook {
    pub(super) pad: f32,
    pub(super) top: f32,
    pub(super) bottom: f32,
    /// Ligne du haut : sa hauteur, « En cours », l'heure et « depuis ».
    pub(super) head_h: f32,
    pub(super) head: f32,
    pub(super) clock: f32,
    pub(super) since: f32,
    pub(super) since_gap: f32,
    pub(super) since_dy: f32,
    /// Pense-bête, sur une ligne puis sur deux.
    pub(super) note_one: [f32; 3],
    pub(super) note_two: [f32; 2],
    /// Le nom, au plus, et l'air autour de lui (hauteur libre / taille).
    pub(super) name: f32,
    pub(super) air: f32,
    /// Quand aucune scène n'est en cours.
    pub(super) idle: f32,
    pub(super) idle_dy: f32,
    pub(super) idle_gap: f32,
    pub(super) idle_sub: [f32; 2],
}

/// Mesures de Précédente et du GO.
pub(super) struct GoLook {
    pub(super) prev_w: f32,
    pub(super) gap: f32,
    pub(super) prev_pad: f32,
    pub(super) chevron: egui::Vec2,
    pub(super) stroke: f32,
    pub(super) label: f32,
    pub(super) label_gap: f32,
    pub(super) label_low: f32,
    pub(super) prev_one: [f32; 2],
    pub(super) prev_two: [f32; 2],
    /// « Fin du conducteur ».
    pub(super) off: f32,
    pub(super) go: f32,
    pub(super) go_gap: f32,
    pub(super) pad: egui::Vec2,
    pub(super) next: f32,
    pub(super) keys: f32,
    pub(super) name: f32,
    /// Bloc bas : le nom seul, sans les commandes.
    pub(super) slim: bool,
    /// Sans scène d'avant : à plat avec « Aucune » (Scènes), ou assombri (Jouer).
    pub(super) plain_off: bool,
}

/// Fond de l'afficheur : un puits noir, un peu chaud en haut.
pub(super) fn now_well(p: &Painter, r: Rect) {
    ua::round_grad(p, r, 8.0, hex(0x17170F), hex(0x0A0B0C));
    p.rect_stroke(r, 8.0, Stroke::new(1.0, Color32::from_white_alpha(16)), StrokeKind::Inside);
}

/// Un pense-bête sur une seule ligne.
pub(super) fn one_line(note: &str) -> String {
    note.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Un titre d'alerte sur deux lignes : « AUDIO / ARRÊTÉ », « AUCUN SON / D'ENTRÉE ».
fn two_lines(t: &str) -> String {
    match t.rsplit_once(' ') {
        Some((a, b)) => format!("{a}\n{b}"),
        None => t.to_string(),
    }
}

/// Commandes du GO, sous le nom de la scène ; la version courte quand la place manque.
fn go_keys(midi: Option<Trigger>, short: bool) -> String {
    let mut t = if short { "Espace".to_string() } else { "Espace · Page suivante".to_string() };
    match midi {
        Some(Trigger::Note { note, .. }) => t += &format!(" · MIDI note {note}"),
        Some(Trigger::Cc { cc, .. }) => t += &format!(" · MIDI CC {cc}"),
        Some(Trigger::Key(c)) => t += &format!(" · touche {c}"),
        None => {}
    }
    t
}

/// Texte à la plus grande taille qui tient dans `w` : sur une ligne (`one`), sinon sur deux (`two`),
/// de longueurs voisines, sinon coupé par « … ». Un mot seul rétrécit au lieu d'être coupé en deux.
pub(super) fn grand(p: &Painter, text: &str, w: f32, one: &[f32], two: &[f32], font: fn(f32) -> FontId, ink: Color32) -> Arc<Galley> {
    let single = |s: f32| p.layout_no_wrap(text.to_string(), font(s), ink);
    let lonely = !text.trim().contains(' ');
    for s in one.iter().chain(two.iter().filter(|_| lonely)) {
        let g = single(*s);
        if g.size().x <= w {
            return g;
        }
    }
    let wrapped = |s: f32, w: f32| {
        let mut job = LayoutJob::simple(text.to_string(), font(s), ink, w);
        job.wrap.max_rows = 2;
        p.layout_job(job)
    };
    let mut last = None;
    for s in two {
        let g = wrapped(*s, w);
        if !g.elided {
            // La largeur la plus étroite qui tient encore sur deux lignes : pas de mot seul dessous.
            let (mut lo, mut hi, mut best) = (w * 0.5, w, g);
            for _ in 0..7 {
                let mid = (lo + hi) / 2.0;
                let g = wrapped(*s, mid);
                if g.elided || g.size().x > mid + 0.5 {
                    lo = mid;
                } else {
                    hi = mid;
                    best = g;
                }
            }
            return best;
        }
        last = Some(g);
    }
    last.unwrap_or_else(|| {
        let f = font(one.last().copied().unwrap_or(MIN_TEXT));
        p.layout_no_wrap(fit(p, text, &f, w), f, ink)
    })
}

/// Pose un texte par sa gauche, centré sur `y`.
pub(super) fn put(p: &Painter, x: f32, y: f32, g: Arc<Galley>) -> Rect {
    let r = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
    p.galley(r.min, g, LIT);
    r
}

pub(super) fn heading(p: &Painter, r: Rect, size: f32, left: &str, right: &str) {
    p.text(r.left_center(), Align2::LEFT_CENTER, left, caps(size), DIM);
    if !right.is_empty() {
        p.text(r.right_center(), Align2::RIGHT_CENTER, right, caps(size), DIM);
    }
}

/// Bouton gris foncé en relief, à grand rayon.
fn face(p: &Painter, r: Rect, radius: f32, resp: &egui::Response) {
    let (a, b) = if resp.is_pointer_button_down_on() {
        (ua::RULE, ua::EDGE)
    } else if resp.hovered() {
        (hex(0x64676C), ua::INK_S2)
    } else {
        (hex(0x54575C), ua::EDGE)
    };
    ua::round_grad(p, r, radius, a, b);
    p.rect_stroke(r, radius, Stroke::new(1.0, ua::DEEP), StrokeKind::Inside);
}

impl App {
    pub(super) fn set_stage(&mut self, ctx: &egui::Context, on: bool) {
        self.stage = on;
        if on {
            self.view = super::View::Show;
            self.learn_all = false;
            self.learning = None;
            // Rien d'ouvert derrière : une fenêtre de modification bloquerait Espace et la pédale.
            self.close_scene_editor();
            self.renaming = None;
            self.stage_seen = None;
            self.banner_details = false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        if !on {
            return;
        }
        self.rack.info("Mode Jouer : Échap pour en sortir, sauf si tu verrouilles");
        // Une pédale éteinte se découvre avant le premier GO, pas pendant.
        let deaf: Vec<_> = self.midi_deaf().into_iter().filter(|(b, _)| matches!(b.target, Target::Next | Target::Previous | Target::Mute | Target::Scene(_))).collect();
        if let Some((b, e)) = deaf.iter().find(|(b, _)| b.target == Target::Next).or(deaf.first()) {
            let more = if deaf.len() > 1 { format!(" (et {} de plus)", deaf.len() - 1) } else { String::new() };
            self.rack.warn_at(Cure::Midi, format!("{} pas écouté{more} : {}", self.target_short(b.target), e.brief()));
        }
    }

    pub(super) fn stage_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let z = Fit::of(area.width(), area.height());
        let alert = self.fault();
        egui::Panel::top("stage_top")
            .exact_size(z.top)
            .frame(Frame::NONE.fill(if alert.is_some() { ua::RED } else { ua::BAR_BG }))
            .show_separator_line(false)
            .show(ui, |ui| self.st_top(ui, &z, alert.as_ref(), actions));
        egui::Panel::bottom("stage_info")
            .exact_size(INFO_H)
            .frame(Frame::NONE.fill(ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| self.ua_info(ui));
        egui::CentralPanel::default().frame(Frame::NONE.fill(ua::DEEPER)).show(ui, |ui| {
            let r = ui.max_rect();
            let left = Rect::from_min_size(r.min, vec2(z.left, r.height()));
            let right = Rect::from_min_max(pos2(r.right() - z.right, r.top()), r.max);
            self.st_cues(ui, left, &z, actions);
            self.st_center(ui, Rect::from_min_max(left.right_top(), right.left_bottom()), &z, actions);
            self.st_racks(ui, right, &z, actions);
        });
    }

    // -----------------------------------------------------------------------
    // Barre du haut
    // -----------------------------------------------------------------------
    fn st_top(&mut self, ui: &mut egui::Ui, z: &Fit, alert: Option<&Fault>, actions: &mut Vec<Action>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let red = alert.is_some();
        let cy = r.center().y;
        let x0 = r.left() + z.d(z.or(16.0, 12.0));
        let mid = Rect::from_min_max(pos2(r.left() + z.left + z.pad, r.top()), pos2(r.right() - z.right - z.d(12.0), r.bottom()));

        // À gauche : le projet ouvert, ou l'alerte.
        match alert {
            Some(a) => {
                let size = z.t(z.or(40.0, 29.0));
                let w = z.left - (x0 - r.left()) - 4.0;
                let title = |s: f32| {
                    let format = egui::TextFormat { line_height: Some((s * 1.1).round()), ..egui::TextFormat::simple(caps(s), ua::INK) };
                    p.layout_job(LayoutJob::single_section(two_lines(a.title), format))
                };
                let g = [1.0, 0.92, 0.84].map(|k| size * k).into_iter().map(title).find(|g| g.size().x <= w).unwrap_or_else(|| title(size * 0.76));
                put(&p, x0, cy, g);
            }
            None => {
                let k = z.d(30.0) / 21.0;
                ua::logo(&p, pos2(x0 + z.d(15.0), cy), k);
                let x = x0 + z.d(30.0) + z.d(11.0);
                let w = r.left() + z.left - 8.0 - x;
                let nf = caps(z.t(z.or(20.0, 17.0)));
                let (_, ink, state) = self.etat_projet(false);
                p.text(pos2(x, cy - z.d(11.0)), Align2::LEFT_CENTER, fit(&p, self.rack.nom_projet(), &nf, w), nf, LIT);
                let sf = caps(z.t(z.or(15.0, 14.0)));
                let ink = if self.rack.projet_en_panne() { ink } else { DIM };
                p.text(pos2(x, cy + z.d(11.0)), Align2::LEFT_CENTER, fit(&p, &state, &sf, w), sf, ink);
                let pr = Rect::from_min_max(pos2(x0, r.top()), pos2(r.left() + z.left, r.bottom()));
                let aide = if self.rack.projet_en_panne() { self.etat_aide() } else { "En mode Jouer, le projet ne se change pas".into() };
                ui.interact(pr, egui::Id::unique("st_projet"), Sense::hover()).hint(aide);
            }
        }

        // L'heure, la durée du concert : toujours à la même place.
        let big = z.t(z.or(48.0, 38.0));
        let (lf, bf) = (caps(z.t(z.or(16.0, 14.0))), caps(big));
        let (y1, y2) = (cy - big * 0.48, cy + big * 0.26);
        let label = if red { ua::INK } else { DIM };
        let value = |x: f32, name: &str, text: &str, template: &str, ink: Color32| {
            let a = p.text(pos2(x, y1), Align2::LEFT_CENTER, name, lf.clone(), label);
            p.text(pos2(x, y2), Align2::LEFT_CENTER, text, bf.clone(), ink);
            // Largeur prise sur un modèle : rien ne bouge quand les chiffres changent.
            a.right().max(x + p.layout_no_wrap(template.to_string(), bf.clone(), ink).size().x)
        };
        let clock = crate::journal::now().1.chars().take(5).collect::<String>();
        let since = self.show_start.map(|t| duration_text(t.elapsed())).unwrap_or_else(|| "—".into());
        let gap = z.d(z.or(36.0, 24.0));
        let e1 = value(mid.left(), "Heure", &clock, "00:00", if red { ua::INK } else { LIT });
        let model = if since.len() > 5 { "0:00:00" } else { "00:00" };
        let e2 = value(e1 + gap, "Depuis le début", &since, model, if red { ua::INK } else { ua::YELLOW });
        self.clock_spot(ui, Rect::from_min_max(pos2(mid.left(), r.top()), pos2(e2, r.bottom())), egui::Id::unique("st_clock"));

        let x = e2 + gap;
        match alert {
            Some(a) => {
                let (t, hint) = (a.fix.label(), a.fix.hint());
                let f = caps(z.t(z.or(19.0, 16.0)));
                let w = p.layout_no_wrap(t.to_string(), f.clone(), LIT).size().x.round() + 2.0 * z.d(z.or(22.0, 16.0));
                let br = Rect::from_min_size(pos2(mid.right() - w, (cy - z.d(z.or(26.0, 23.0))).round()), vec2(w, z.d(z.or(52.0, 46.0))));
                let resp = ui.interact(br, egui::Id::unique("st_alert"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), t));
                p.rect_filled(br, 5.0, if resp.is_pointer_button_down_on() { Color32::BLACK } else if resp.hovered() { ua::RULE_HI } else { ua::INK });
                p.text(br.center(), Align2::CENTER_CENTER, t, f, Color32::WHITE);
                if resp.hint(hint).clicked() {
                    self.remedy(a.fix, actions);
                }
                let w = br.left() - z.d(16.0) - x;
                if w > 60.0 {
                    let mut size = z.t(z.or(20.0, 16.0));
                    let mut g = p.layout(a.text.to_string(), caps(size), ua::INK, w);
                    while g.size().y > r.height() - 8.0 && size > MIN_TEXT {
                        size -= 1.0;
                        g = p.layout(a.text.to_string(), caps(size), ua::INK, w);
                    }
                    put(&p, x, cy, g);
                }
            }
            None => {
                let right = self.watch_pills(ui, mid.right(), x + z.d(z.or(250.0, 230.0)), z.d(z.or(46.0, 40.0)), z.t(z.or(16.0, 14.0)));
                self.st_level(ui, x, right, (y1, y2), z, (&lf, &bf))
            }
        }
        self.st_lock(ui, Rect::from_min_max(pos2(r.right() - z.right + z.d(12.0), r.top()), pos2(r.right() - z.d(12.0), r.bottom())), z, red);
    }

    /// Niveau du maître : la crête en chiffres, puis gauche et droite.
    fn st_level(&mut self, ui: &mut egui::Ui, x: f32, x1: f32, (y1, y2): (f32, f32), z: &Fit, (lf, bf): (&FontId, &FontId)) {
        let p = ui.painter().clone();
        let live = self.rack.engine.running.is_some();
        let [a, b] = &self.master_meters;
        let clip = live && (a.clip || b.clip);
        let hold = if live { a.digits.max(b.digits) } else { -120.0 };
        let nw = p.layout_no_wrap("−00,0".into(), bf.clone(), LIT).size().x;
        p.text(pos2(x, y1), Align2::LEFT_CENTER, "Maître", lf.clone(), if clip { Color32::TRANSPARENT } else { DIM });
        if clip {
            // Mémorisé : la croix dit qu'un clic l'efface. Le chiffre, lui, reste la crête du moment.
            let g = p.layout_no_wrap("SATURE".into(), caps(lf.size.min(15.0)), ua::INK);
            let b = Rect::from_center_size(pos2(x + (g.size().x + 24.0) / 2.0 - 4.0, y1), g.size() + vec2(28.0, 4.0));
            p.rect_filled(b, 4.0, ua::RED);
            ua::cross(&p, pos2(b.right() - 11.0, b.center().y), 3.6, ua::INK);
            p.galley(pos2(b.left() + 7.0, b.center().y - g.size().y / 2.0), g, ua::INK);
        }
        let digits = p.layout_no_wrap(ua::peak_text(hold), bf.clone(), LIT);
        put(&p, x, y2, digits);

        let bx = x + nw + z.d(z.or(20.0, 14.0));
        let w = x1 - bx;
        if w > 80.0 {
            let h = z.d(z.or(17.0, 13.0));
            let block = 18.0 + 3.0 + 2.0 * h + 3.0;
            let top = ((y1 + y2) / 2.0 + bf.size * 0.11 - block / 2.0).round();
            let bars = Rect::from_min_size(pos2(bx, top + 21.0), vec2(w, 2.0 * h + 3.0));
            ua::level_scale(&p, bars.left(), top + 9.0, w, z.t(14.0));
            let quiet = widgets::NO_LEVEL;
            ua::level_bars(&p, bars, &[if live { a.bar() } else { quiet }, if live { b.bar() } else { quiet }], z.d(4.0).max(3.0));
        }
        let resp = ui.interact(Rect::from_min_max(pos2(x, y1 - 10.0), pos2(x1, y2 + bf.size * 0.4)), egui::Id::unique("st_level"), Sense::click());
        if resp.hint(if clip { "Saturation détectée sur une sortie · clic : effacer" } else { "La plus forte des sorties, gauche et droite · le chiffre : la crête" }).clicked() {
            self.master_meters[0].clip = false;
            self.master_meters[1].clip = false;
        }
    }

    /// Verrouiller et Réglages ; verrouillé, un seul bouton à maintenir.
    fn st_lock(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, red: bool) {
        let p = ui.painter().clone();
        let h = z.d(z.or(46.0, 40.0));
        let row = Rect::from_min_size(pos2(r.left(), (r.center().y - h / 2.0).round()), vec2(r.width(), h));
        let ink = if red { ua::INK } else { LIT };
        // La plus grande taille où tout tient.
        let size_for = |texts: &[&str], room: f32, most: f32| {
            let mut s = z.t(most);
            while s > MIN_TEXT && texts.iter().map(|t| p.layout_no_wrap(t.to_string(), caps(s), ink).size().x).sum::<f32>() > room {
                s -= 0.5;
            }
            s
        };
        if self.stage_locked {
            let text = "Maintenir pour déverrouiller";
            let resp = ui.interact(row, egui::Id::unique("st_unlock"), Sense::click_and_drag());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
            let frac = if resp.is_pointer_button_down_on() || resp.has_focus() && ui.input(|i| i.key_down(egui::Key::Enter)) {
                let t0 = *self.unlock_since.get_or_insert_with(Instant::now);
                ui.ctx().request_repaint();
                (t0.elapsed().as_secs_f32() / HOLD).min(1.0)
            } else {
                self.unlock_since = None;
                0.0
            };
            let c = if red { ua::INK } else { ua::YELLOW };
            if frac > 0.0 {
                p.rect_filled(Rect::from_min_size(row.min, vec2(row.width() * frac, h)), 5.0, c);
            } else if resp.hovered() {
                p.rect_filled(row, 5.0, c.gamma_multiply(0.12));
            }
            p.rect_stroke(row, 5.0, Stroke::new(2.0, c), StrokeKind::Inside);
            let icon = z.d(z.or(17.0, 14.0));
            let gap = z.d(z.or(9.0, 6.0));
            let s = size_for(&[text], row.width() - icon - gap - 12.0, z.or(16.0, 14.0));
            let draw = |p: &Painter, ink: Color32, lock: Color32| {
                let g = p.layout_no_wrap(text.to_string(), caps(s), ink);
                let x = row.center().x - (icon + gap + g.size().x) / 2.0;
                super::projets::cadenas(p, pos2(x + icon / 2.0, row.center().y), icon / 10.0, lock);
                put(p, x + icon + gap, row.center().y, g);
            };
            draw(&p, ink, c);
            if frac > 0.0 {
                // La partie remplie garde un texte lisible.
                let done = Rect::from_min_size(row.min, vec2(row.width() * frac, h));
                let over = if red { Color32::WHITE } else { ua::INK };
                draw(&p.with_clip_rect(done), over, over);
            }
            resp.hint("Garde le bouton enfoncé une seconde et demie pour déverrouiller · au clavier : Tab, puis Entrée tenue");
            if frac >= 1.0 {
                self.stage_locked = false;
                self.unlock_since = None;
                self.rack.info("Mode Jouer déverrouillé");
            }
            return;
        }
        let texts = ["Verrouiller", "Quitter · Échap"];
        let gap = z.d(8.0);
        let s = size_for(&texts, row.width() - gap - 24.0, z.or(15.0, 14.0));
        let ws = texts.map(|t| p.layout_no_wrap(t.to_string(), caps(s), ink).size().x);
        let slack = (row.width() - gap - ws[0] - ws[1]) / 2.0;
        let a = Rect::from_min_size(row.min, vec2((ws[0] + slack).round(), h));
        let b = Rect::from_min_max(pos2(a.right() + gap, row.top()), row.max);
        let button = |ui: &mut egui::Ui, r: Rect, id: &str, t: &str| {
            let resp = ui.interact(r, egui::Id::unique(("st_top", id)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), t));
            if red {
                p.rect_filled(r, 5.0, Color32::from_black_alpha(if resp.is_pointer_button_down_on() { 70 } else if resp.hovered() { 34 } else { 0 }));
                p.rect_stroke(r, 5.0, Stroke::new(2.0, ua::INK), StrokeKind::Inside);
            } else {
                face(&p, r, 5.0, &resp);
            }
            p.text(r.center(), Align2::CENTER_CENTER, t, caps(s), ink);
            resp
        };
        if button(ui, a, "lock", texts[0])
            .hint("Bloque Échap, F11 et la fermeture de la fenêtre pendant le concert. Les scènes, GO et la coupure restent actifs.")
            .clicked()
        {
            self.stage_locked = true;
            self.rack.info("Mode Jouer verrouillé");
        }
        if button(ui, b, "back", texts[1]).hint("Quitter le mode Jouer (Échap ou F11) : le son continue").clicked() {
            let ctx = ui.ctx().clone();
            self.set_stage(&ctx, false);
        }
    }

    // -----------------------------------------------------------------------
    // Conducteur
    // -----------------------------------------------------------------------
    fn st_cues(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, ua::DARK);
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let n = self.rack.session.snapshots.len();
        let active = self.rack.current_scene();
        let next = self.rack.next_scene();
        let pad = z.d(z.or(12.0, 10.0));
        let gap = z.d(z.or(8.0, 6.0));
        let inner = r.shrink(pad);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), z.d(z.or(24.0, 20.0))));
        let count = if n == 0 { String::new() } else { format!("{n} scène{}", if n > 1 { "s" } else { "" }) };
        heading(&p, head, z.t(z.or(15.0, 14.0)), "CONDUCTEUR", &count);
        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + gap), inner.max);
        if n == 0 {
            p.text(pos2(list.left(), list.top() + z.d(14.0)), Align2::LEFT_CENTER, "Aucune scène", caps(z.t(z.or(19.0, 16.0))), DIM);
            return;
        }
        // Beaucoup de scènes : les lignes se serrent avant de défiler.
        let most = z.d(z.or(72.0, 56.0));
        let h = ((list.height() + gap) / n as f32 - gap).floor().clamp(z.d(z.or(56.0, 48.0)), most);
        let moved = self.stage_seen != Some(active);
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(list), |ui| {
                egui::ScrollArea::vertical().id_salt("st_list").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for i in 0..n {
                        let cr = self.st_cue(ui, i, h, active, next, z, actions);
                        // La scène en cours et la suivante restent en vue, sans toucher à la liste.
                        if moved && active.unwrap_or(0) == i {
                            ui.scroll_to_rect(cr.expand2(vec2(0.0, h + gap)), Some(egui::Align::Center));
                        }
                    }
                })
            })
            .inner;
        self.stage_seen = Some(active);
        let track = Rect::from_min_max(pos2(inner.right() + pad / 2.0 - 2.0, list.top()), pos2(inner.right() + pad / 2.0 + 1.0, list.bottom()));
        ua::scroll_mark(&p, track, out.state.clamped_offset().y, list.height(), out.content_size.y);
    }

    /// Une scène : jaune en cours, cerclée de vert si c'est la suivante, éteinte une fois passée.
    #[allow(clippy::too_many_arguments)]
    fn st_cue(&mut self, ui: &mut egui::Ui, i: usize, h: f32, active: Option<usize>, next: Option<usize>, z: &Fit, actions: &mut Vec<Action>) -> Rect {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        let s = &self.rack.session.snapshots[i];
        let cur = active == Some(i);
        let nxt = next == Some(i);
        let past = active.is_some_and(|a| i < a);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), cur, &s.name));
        let p = ui.painter();
        let (fill, edge, ink, num) = if cur {
            (ua::YELLOW, ua::YELLOW, ua::INK, ua::INK)
        } else if nxt {
            (ua::GREEN_BG, ua::GREEN, LIT, GREEN_INK)
        } else if past {
            (Color32::TRANSPARENT, ua::RULE, PAST, PAST)
        } else {
            (ua::TILE, ua::KEY, LIT, DIM)
        };
        p.rect_filled(r, 6.0, fill);
        if resp.is_pointer_button_down_on() {
            p.rect_filled(r, 6.0, Color32::from_black_alpha(60));
        } else if resp.hovered() {
            p.rect_filled(r, 6.0, Color32::from_white_alpha(if cur { 50 } else { 14 }));
        }
        p.rect_stroke(r, 6.0, Stroke::new(if cur || nxt { 2.0 } else { 1.0 }, edge), StrokeKind::Inside);
        let nw = z.d(z.or(28.0, 22.0));
        let nx = r.left() + z.d(12.0);
        let nf = caps(z.t(z.or(26.0, 20.0)));
        p.text(pos2(nx + nw / 2.0, r.center().y), Align2::CENTER_CENTER, (i + 1).to_string(), nf, num);
        let x = nx + nw + z.d(z.or(14.0, 10.0));
        let w = r.right() - z.d(10.0) - x;
        let note = s.note.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        let (sub, sub_ink) = if cur {
            ("En cours", ua::INK)
        } else if nxt {
            ("Suivante", GREEN_INK)
        } else {
            (note, if past { PAST } else { DIM })
        };
        let f = caps(z.t(z.or(23.0, 19.0)));
        let name = fit(p, &s.name, &f, w);
        if sub.is_empty() {
            p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, name, f, ink);
        } else {
            let sf = z.t(z.or(15.0, 14.0));
            let sf = if cur || nxt { caps(sf) } else { regular(sf) };
            p.text(pos2(x, r.center().y - z.d(z.or(11.0, 9.0))), Align2::LEFT_CENTER, name, f, ink);
            p.text(pos2(x, r.center().y + z.d(z.or(13.0, 12.0))), Align2::LEFT_CENTER, fit(p, sub, &sf, w), sf, sub_ink);
        }
        let mut hint = format!("Scène {} « {} » · clic : la rappeler", i + 1, s.name);
        if let Some(t) = control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(i)) {
            hint += &format!(" · {}", t.label());
        }
        if resp.hint(hint).clicked() {
            actions.push(Action::SnapRecall(i));
        }
        r
    }

    // -----------------------------------------------------------------------
    // Centre
    // -----------------------------------------------------------------------
    fn st_center(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let n = self.rack.session.snapshots.len();
        let next = self.rack.next_scene();
        let (x, w) = (r.left() + z.pad, r.width() - 2.0 * z.pad);
        let disp = Rect::from_min_size(pos2(x, r.top() + z.pad), vec2(w, z.display));
        let ch = Rect::from_min_size(pos2(x, disp.bottom() + z.gap), vec2(w, z.changes));
        let go = Rect::from_min_size(pos2(x, ch.bottom() + z.gap), vec2(w, z.go));
        self.st_display(ui, disp, z);
        self.st_changes(ui, ch, next, n, z);
        self.st_go(ui, go, z, actions);
    }

    /// La scène en cours : son nom aussi grand que possible, depuis quand, et le pense-bête.
    fn st_display(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit) {
        let q = |v: f32| z.t(v);
        let look = DisplayLook {
            pad: z.d(z.or(30.0, 20.0)),
            top: z.d(z.or(22.0, 14.0)),
            bottom: z.d(z.or(24.0, 16.0)),
            head_h: z.d(z.or(40.0, 28.0)),
            head: q(z.or(26.0, 20.0)),
            clock: q(z.or(40.0, 28.0)),
            since: q(z.or(24.0, 18.0)),
            since_gap: z.d(9.0),
            since_dy: z.d(z.or(3.0, 2.0)),
            note_one: if z.small { [q(22.0), q(19.0), q(17.0)] } else { [q(30.0), q(26.0), q(23.0)] },
            note_two: if z.small { [q(17.0), q(15.0)] } else { [q(23.0), q(20.0)] },
            name: q(z.or(164.0, 118.0)) * 1.6,
            air: 1.34,
            idle: q(z.or(64.0, 44.0)),
            idle_dy: z.d(20.0),
            idle_gap: z.d(z.or(24.0, 18.0)),
            idle_sub: [q(z.or(26.0, 20.0)), q(z.or(20.0, 16.0))],
        };
        self.now_display(ui, r, &look);
    }

    /// Afficheur de la scène en cours, sur Jouer et sur Scènes. Rend la place du pense-bête.
    pub(super) fn now_display(&self, ui: &egui::Ui, r: Rect, z: &DisplayLook) -> Option<Rect> {
        let n = self.rack.session.snapshots.len();
        let active = self.rack.current_scene();
        let p = ui.painter().clone();
        now_well(&p, r);
        let x = r.left() + z.pad;
        let w = r.right() - z.pad - x;
        let hh = z.head_h;
        let hy = r.top() + z.top + hh / 2.0;
        let bottom = r.bottom() - z.bottom;
        let Some(k) = active else {
            let resume = self.rack.session.resume_snapshot.is_some();
            let (a, b) = match self.rack.next_scene() {
                _ if n == 0 => ("Aucune scène", "Crée-les dans la page Scènes : Échap, puis F3".to_string()),
                None => ("Aucune scène en cours", "La dernière est passée".to_string()),
                Some(k) if resume => ("Aucune scène en cours", format!("GO reprend à « {} »", self.rack.session.snapshots[k].name)),
                Some(_) => ("Aucune scène rappelée", "GO lance la première".to_string()),
            };
            let s = z.idle;
            let g = grand(&p, a, w, &[s, s * 0.8, s * 0.65], &[], caps, ua::INK_D2);
            let gr = put(&p, x, r.center().y - z.idle_dy, g);
            put(&p, x, gr.bottom() + z.idle_gap, grand(&p, &b, w, &z.idle_sub, &[], regular, DIM));
            return None;
        };
        let (name, note) = (self.rack.session.snapshots[k].name.clone(), one_line(&self.rack.session.snapshots[k].note));
        p.text(pos2(x, hy), Align2::LEFT_CENTER, format!("En cours · {} / {n}{}", k + 1, if self.scene_moved.0 { " · modifiée" } else { "" }), caps(z.head), ua::YELLOW);
        if let Some((_, t0)) = self.scene_since {
            let t = p.text(pos2(x + w, hy), Align2::RIGHT_CENTER, duration_text(t0.elapsed()), caps(z.clock), LIT);
            p.text(pos2(t.left() - z.since_gap, hy + z.since_dy), Align2::RIGHT_CENTER, "depuis", caps(z.since), DIM);
        }
        let mut floor = bottom;
        let mut place = None;
        if !note.is_empty() {
            let g = grand(&p, &note, w, &z.note_one, &z.note_two, regular, ua::INK_D);
            let y = bottom - g.size().y / 2.0;
            let at = put(&p, x, y, g);
            floor = at.top();
            place = Some(at);
        }
        // Le nom prend ce qui reste, à la taille de l'écran.
        let ceil = hy + hh / 2.0;
        let room = floor - ceil;
        let most = (room / z.air).min(z.name);
        let one = [1.0, 0.92, 0.84, 0.76, 0.68, 0.6].map(|f| most * f);
        let two = [0.56, 0.5, 0.44, 0.38, 0.32].map(|f| most * f);
        let g = grand(&p, &name, w, &one, &two, caps, ua::YELLOW_PALE);
        // La lettre, et non son blanc, s'aligne sur le reste.
        let at = pos2(x - g.size().y / g.rows.len().max(1) as f32 * 0.035, (ceil + floor) / 2.0 - g.size().y / 2.0);
        // Halo jaune discret, comme un afficheur lumineux.
        let o = (most / 60.0).max(1.0);
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7)] {
            p.galley_with_override_text_color(at + vec2(dx, dy) * o, g.clone(), Color32::from_rgba_unmultiplied(0xFF, 0xE5, 0x00, 10));
        }
        p.galley(at, g, LIT);
        place
    }

    /// « Au GO, ça change » : les plugins un par un ; sur un petit écran, les racks concernés.
    fn st_changes(&mut self, ui: &mut egui::Ui, r: Rect, next: Option<usize>, n: usize, z: &Fit) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        let (lines, safe) = next.map(|k| self.go_lines(k)).unwrap_or_default();
        let empty = match next {
            Some(_) => "Aucun plugin ne change.",
            None if n == 0 => "Pas encore de scène.",
            None => "Plus rien : c'est la dernière scène.",
        };
        let x = r.left() + z.d(16.0);
        let w = r.width() - 2.0 * z.d(16.0);
        let resp = ui.interact(r, egui::Id::unique("st_changes"), Sense::hover());
        if !safe.is_empty() {
            let s = if safe.len() > 1 { "s" } else { "" };
            resp.hint(format!("Protégé{s}, aucune scène n'y touche : {}", safe.join(", ")));
        } else {
            resp.hint("Ce que GO va changer dans les racks en passant à la scène suivante");
        }
        if z.small {
            let t = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "AU GO, ÇA CHANGE", caps(z.t(14.0)), DIM);
            let mut cx = t.right() + z.d(20.0);
            let f = caps(z.t(17.0));
            if lines.is_empty() {
                p.text(pos2(cx, r.center().y), Align2::LEFT_CENTER, fit(&p, empty, &f, x + w - cx), f, DIM);
                return;
            }
            let mut racks: Vec<&GoLine> = Vec::new();
            for l in &lines {
                if !racks.iter().any(|m| m.rack_id == l.rack_id) {
                    racks.push(l);
                }
            }
            // Tout tient : les noms en entier. Sinon chacun a sa part, et un nom long se raccourcit.
            let (dot, gap) = (z.d(14.0), z.d(20.0));
            let whole: f32 = racks.iter().map(|l| dot + p.layout_no_wrap(l.rack.clone(), f.clone(), LIT).size().x + gap).sum::<f32>() - gap;
            let all = cx + whole <= x + w;
            for (j, l) in racks.iter().enumerate() {
                let left = racks.len() - j;
                let share = if all { f32::INFINITY } else { ((x + w - cx) / left as f32 - dot - gap).max(z.d(110.0)) };
                let g = p.layout_no_wrap(if all { l.rack.clone() } else { fit(&p, &l.rack, &f, share) }, f.clone(), LIT);
                let end = cx + dot + g.size().x;
                // Garder la place de « + 3 » si tout ne tient pas.
                let keep = if left > 1 { z.d(44.0) } else { 0.0 };
                if end + keep > x + w {
                    p.text(pos2(cx, r.center().y), Align2::LEFT_CENTER, format!("+ {}", racks.len() - j), f.clone(), DIM);
                    break;
                }
                p.rect_filled(Rect::from_center_size(pos2(cx + 3.5, r.center().y), vec2(7.0, z.d(20.0))), 2.0, l.color);
                put(&p, cx + dot, r.center().y, g);
                cx = end + gap;
            }
            return;
        }
        let head = Rect::from_min_size(pos2(x, r.top() + z.d(12.0)), vec2(w, z.d(24.0)));
        let mut count = if lines.is_empty() { String::new() } else { format!("{} plugin{}", lines.len(), if lines.len() > 1 { "s" } else { "" }) };
        if !safe.is_empty() {
            count += &format!("{}{} protégé{}", if count.is_empty() { "" } else { " · " }, safe.len(), if safe.len() > 1 { "s" } else { "" });
        }
        heading(&p, head, z.t(15.0), "AU GO, ÇA CHANGE", &count);
        let top = head.bottom() + z.d(8.0);
        if lines.is_empty() {
            p.text(pos2(x, (top + r.bottom() - z.d(12.0)) / 2.0), Align2::LEFT_CENTER, empty, regular(z.t(20.0)), DIM);
            return;
        }
        let (rh, gy, gx) = (z.d(40.0), z.d(8.0), z.d(12.0));
        let rows = (((r.bottom() - z.d(12.0) - top + gy) / (rh + gy)).floor().max(1.0)) as usize;
        let cw = (w - gx) / 2.0;
        let shown = if lines.len() > rows * 2 { rows * 2 - 1 } else { lines.len() };
        let cell = |j: usize| Rect::from_min_size(pos2(x + (j % 2) as f32 * (cw + gx), top + (j / 2) as f32 * (rh + gy)), vec2(cw, rh));
        for (j, l) in lines.iter().take(shown).enumerate() {
            let c = cell(j);
            let cy = c.center().y;
            p.rect_filled(c, 4.0, ua::TILE);
            p.rect_filled(Rect::from_min_size(pos2(c.left() + z.d(10.0), cy - z.d(11.0)), vec2(z.d(7.0), z.d(22.0))), 2.0, l.color);
            let (word, ink) = l.change.look();
            let word = p.text(pos2(c.right() - z.d(12.0), cy), Align2::RIGHT_CENTER, word, caps(z.t(15.0)), ink);
            let x = c.left() + z.d(27.0);
            let col = (z.d(122.0)).max((word.left() - x) * 0.42);
            let rf = caps(z.t(17.0));
            p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &l.rack, &rf, col - 10.0), rf, LIT);
            let pf = regular(z.t(17.0));
            p.text(pos2(x + col, cy), Align2::LEFT_CENTER, fit(&p, &l.plugin, &pf, word.left() - 12.0 - x - col), pf, ua::PALE_HI);
        }
        if shown < lines.len() {
            let more = lines.len() - shown;
            let c = cell(shown);
            p.text(pos2(c.left() + z.d(10.0), c.center().y), Align2::LEFT_CENTER, format!("et {more} autre{}…", if more > 1 { "s" } else { "" }), regular(z.t(17.0)), DIM);
            // Pas de menu en mode Jouer (il retiendrait GO) : la suite se lit en bas.
            let rest: Vec<String> = lines.iter().skip(shown).map(|l| format!("{} · {} : {}", l.rack, l.plugin, l.change.look().0.to_lowercase())).collect();
            ui.interact(c, egui::Id::unique("st_more"), Sense::hover()).hint(rest.join(", "));
        }
    }

    /// Précédente, puis GO avec le nom de la scène suivante.
    fn st_go(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let grow = (r.height() / z.d(z.or(282.0, 260.0))).clamp(0.7, 1.4);
        let q = |v: f32| z.t(v);
        let look = GoLook {
            prev_w: z.d(z.or(190.0, 150.0)),
            gap: 12.0,
            prev_pad: z.d(z.or(20.0, 14.0)),
            chevron: vec2(z.d(z.or(24.0, 16.0)), z.d(z.or(40.0, 27.0))),
            stroke: z.d(z.or(6.0, 4.0)),
            label: q(z.or(18.0, 15.0)),
            label_gap: z.d(z.or(12.0, 10.0)),
            label_low: z.d(9.0),
            prev_one: if z.small { [q(22.0), q(19.0)] } else { [q(30.0), q(26.0)] },
            prev_two: if z.small { [q(18.0), q(16.0)] } else { [q(24.0), q(20.0)] },
            off: q(z.or(56.0, 40.0)),
            go: q(z.or(168.0, 116.0)) * grow,
            go_gap: z.d(16.0),
            pad: vec2(z.d(z.or(28.0, 20.0)), z.d(z.or(20.0, 12.0))),
            next: q(z.or(26.0, 20.0)),
            keys: q(z.or(16.0, 14.0)),
            name: q(z.or(84.0, 66.0)) * grow.max(1.0),
            slim: false,
            plain_off: false,
        };
        self.go_block(ui, r, &look, actions);
    }

    /// Précédente et GO, sur Jouer et sur Scènes.
    pub(super) fn go_block(&mut self, ui: &mut egui::Ui, r: Rect, z: &GoLook, actions: &mut Vec<Action>) {
        let n = self.rack.session.snapshots.len();
        let (prev, next) = (self.rack.previous_scene(), self.rack.next_scene());
        let p = ui.painter().clone();
        let sense = |on: bool| if on || self.learn_all { Sense::click() } else { Sense::hover() };
        let pr = Rect::from_min_size(r.min, vec2(z.prev_w, r.height()));
        let resp = ui.interact(pr, egui::Id::unique("st_prev"), sense(prev.is_some()));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, prev.is_some(), "Précédente"));
        let learnt = self.learn_spot(&resp, Target::Previous, actions);
        face(&p, pr, 8.0, &resp);
        let m = z.prev_pad;
        let (cw, ch) = (z.chevron.x, z.chevron.y);
        let c = if z.slim { pos2(pr.left() + m + 2.0, pr.center().y - ch / 2.0) } else { pos2(pr.left() + m + 3.0, pr.top() + m + 2.0) };
        p.add(egui::Shape::line(vec![c + vec2(cw, 0.0), c + vec2(1.0, ch / 2.0), c + vec2(cw, ch)], Stroke::new(z.stroke, ua::TITLE)));
        let x = if z.slim { c.x + cw + 12.0 } else { pr.left() + m };
        let w = pr.right() - m - x;
        let label = |y: f32| p.text(pos2(x, y), Align2::LEFT_CENTER, "Précédente", caps(z.label), ua::PALE_HI);
        match prev {
            Some(k) => {
                let name = &self.rack.session.snapshots[k].name;
                let g = grand(&p, name, w, &z.prev_one, &z.prev_two, caps, ua::TITLE);
                let y = if z.slim { pr.center().y + z.label_gap } else { pr.bottom() - m - g.size().y / 2.0 };
                let t = put(&p, x, y, g);
                label(if z.slim { t.top() - z.label * 0.7 } else { t.top() - z.label_gap });
                if resp.hint(format!("Revenir à la scène {} « {name} » (Page précédente)", k + 1)).clicked() && !learnt {
                    actions.push(Action::Run(Target::Previous));
                }
            }
            None if z.plain_off => {
                // Page Scènes : à plat, et le mot « Aucune ».
                p.rect_filled(pr, 8.0, ua::INK_S);
                p.rect_stroke(pr, 8.0, Stroke::new(1.0, ua::KEY), StrokeKind::Inside);
                p.add(egui::Shape::line(vec![c + vec2(cw, 0.0), c + vec2(1.0, ch / 2.0), c + vec2(cw, ch)], Stroke::new(z.stroke, ua::INK_D3)));
                let g = grand(&p, "Aucune", w, &z.prev_one, &[], caps, ua::SOFT);
                let y = if z.slim { pr.center().y + z.label_gap } else { pr.bottom() - m - g.size().y / 2.0 };
                let t = put(&p, x, y, g);
                label(if z.slim { t.top() - z.label * 0.7 } else { t.top() - z.label_gap });
                resp.hint("Pas de scène avant celle-ci");
            }
            None => {
                label(if z.slim { pr.center().y } else { pr.bottom() - m - z.label_low });
                p.rect_filled(pr, 8.0, Color32::from_black_alpha(140));
                resp.hint("Pas de scène avant celle-ci");
            }
        }

        let gr = Rect::from_min_max(pos2(pr.right() + z.gap, r.top()), r.max);
        let running = self.rack.engine.running.is_some();
        let resp = ui.interact(gr, egui::Id::unique("st_go"), sense(next.is_some()));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, next.is_some(), "GO"));
        let learnt = self.learn_spot(&resp, Target::Next, actions);
        let Some(k) = next else {
            p.rect_filled(gr, 8.0, ua::INK_S);
            p.rect_stroke(gr, 8.0, Stroke::new(2.0, ua::EDGE_HOT), StrokeKind::Inside);
            let s = z.off;
            let g = grand(&p, if n == 0 { "Aucune scène" } else { "Fin du conducteur" }, gr.width() - 40.0, &[s, s * 0.8, s * 0.65], &[], caps, ua::PALE_HI);
            put(&p, gr.center().x - g.size().x / 2.0, gr.center().y, g);
            resp.hint(if n == 0 { "Pas encore de scène : crée-les dans la page Scènes" } else { "Dernière scène atteinte : GO ne repart pas au début" });
            return;
        };
        let (hot, down) = (resp.hovered(), resp.is_pointer_button_down_on());
        let ink = if running {
            let (a, b) = if down { (ua::GO_DOWN, ua::GO_DOWN_LOW) } else if hot { (ua::GREEN_INK, ua::GO_HOT_LOW) } else { (ua::GREEN_HOT, ua::GREEN_LOW) };
            let glow = egui::epaint::Shadow { offset: [0, 0], blur: 18, spread: 0, color: ua::GREEN.gamma_multiply(0.30) };
            p.add(glow.as_shape(gr, 8.0));
            ua::round_grad(&p, gr, 8.0, a, b);
            p.rect_stroke(gr, 8.0, Stroke::new(1.0, ua::GREEN_DEEP), StrokeKind::Inside);
            GO_INK
        } else {
            // Audio arrêté : sans courant, mais il rappelle quand même la scène.
            p.rect_filled(gr, 8.0, if down { ua::DEEPER } else if hot { ua::RULE_HI } else { ua::INK_S });
            p.rect_stroke(gr, 8.0, Stroke::new(3.0, ua::SEC_FADE), StrokeKind::Inside);
            ua::INK_D
        };
        let go = p.text(pos2(gr.right() - z.pad.x, gr.center().y), Align2::RIGHT_CENTER, "GO", caps(z.go.min(gr.width() * 0.26)), ink);
        let x = gr.left() + z.pad.x;
        let w = go.left() - z.go_gap - x;
        let name = &self.rack.session.snapshots[k].name;
        if z.slim {
            // Pendant qu'on modifie une scène : le nom seul, sur une ligne.
            let g = grand(&p, name, w, &[1.0, 0.86, 0.74, 0.62].map(|f| z.name * f), &[], caps, ink);
            let lf = caps(z.next);
            let lh = p.layout_no_wrap("Suivante".into(), lf.clone(), ink).size().y;
            let top = gr.center().y - (lh + g.size().y) / 2.0;
            let t = p.text(pos2(x, top), Align2::LEFT_TOP, "Suivante", lf, ink);
            // Les touches de jeu attendent : GO le dit, là où l'œil se pose.
            let f = caps(13.0);
            let note = p.layout_no_wrap("ESPACE EN PAUSE".into(), f, ua::AMBER);
            if t.right() + 12.0 + note.size().x + 18.0 <= go.left() - 8.0 {
                let b = Rect::from_min_size(pos2(t.right() + 12.0, t.center().y - note.size().y / 2.0 - 2.5), note.size() + vec2(18.0, 5.0));
                p.rect_filled(b, 4.0, ua::DEEPER);
                p.galley(b.min + vec2(9.0, 2.5), note, ua::AMBER);
            }
            put(&p, x, top + lh + g.size().y / 2.0, g);
        } else {
            let top = p.text(pos2(x, gr.top() + z.pad.y), Align2::LEFT_TOP, "Suivante", caps(z.next), ink);
            // Une commande que rien n'écoute n'est pas annoncée : un panneau sombre dit pourquoi.
            let deaf = self.go_deaf();
            let midi = control::trigger_of(&self.rack.session.midi_bindings, Target::Next).filter(|_| deaf.is_none());
            if let Some(deaf) = deaf {
                let f = caps((z.keys - 1.0).max(13.0));
                let t = fit(&p, &deaf, &f, gr.right() - z.pad.x - top.right() - 40.0);
                let g = p.layout_no_wrap(t, f, ua::AMBER);
                let r = Rect::from_min_size(pos2(top.right() + 14.0, top.center().y - g.size().y / 2.0 - 4.0), g.size() + vec2(18.0, 8.0));
                p.rect_filled(r, 4.0, ua::DEEPER);
                p.galley(r.min + vec2(9.0, 4.0), g, ua::AMBER);
            }
            let kf = caps(z.keys);
            let wide = |t: &str| p.layout_no_wrap(t.to_string(), kf.clone(), ink).size().x <= w;
            let keys = Some(go_keys(midi, false)).filter(|t| wide(t)).unwrap_or_else(|| go_keys(midi, true));
            let foot = p.text(pos2(x, gr.bottom() - z.pad.y), Align2::LEFT_BOTTOM, fit(&p, &keys, &kf, w), kf.clone(), ink);
            let most = z.name.min((foot.top() - top.bottom()) / 1.2);
            let one = [1.0, 0.88, 0.76, 0.66].map(|f| most * f);
            let two = [0.62, 0.54, 0.46, 0.38].map(|f| (most * f).min((foot.top() - top.bottom()) / 2.45));
            put(&p, x, (top.bottom() + foot.top()) / 2.0, grand(&p, name, w, &one, &two, caps, ink));
        }
        let keys = if z.slim { "les touches attendent que tu fermes la modification" } else { "Espace ou Page suivante" };
        if resp.hint(format!("Rappelle la scène {} « {name} » ({keys})", k + 1)).clicked() && !learnt {
            actions.push(Action::Run(Target::Next));
        }
    }

    // -----------------------------------------------------------------------
    // Racks en accès direct
    // -----------------------------------------------------------------------
    fn st_racks(&mut self, ui: &mut egui::Ui, r: Rect, z: &Fit, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::master_bg(&p, r);
        let pad = z.d(z.or(12.0, 10.0));
        let gap = z.d(z.or(8.0, 6.0));
        let inner = r.shrink(pad);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), z.d(z.or(24.0, 20.0))));
        heading(&p, head, z.t(z.or(15.0, 14.0)), "RACKS · ACCÈS DIRECT", "");
        let ch = z.d(z.or(92.0, 64.0));
        let cut = Rect::from_min_max(pos2(inner.left(), inner.bottom() - ch), inner.max);
        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + gap), pos2(inner.right(), cut.top() - gap - z.d(4.0)));
        let n = self.rack.chains.len();
        // L'ombre de la dernière carte reste dans la liste.
        let (form, h, g) = cards(list.height() - 2.0, n, z);
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(list), |ui| {
                egui::ScrollArea::vertical().id_salt("st_racks").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = g;
                    for k in 0..n {
                        self.st_card(ui, k, form, h, z, actions);
                    }
                })
            })
            .inner;
        let track = Rect::from_min_max(pos2(inner.right() + pad / 2.0 - 2.0, list.top()), pos2(inner.right() + pad / 2.0 + 1.0, list.bottom()));
        ua::scroll_mark(&p, track, out.state.clamped_offset().y, list.height(), out.content_size.y);

        self.cut_button(ui, cut, z.t(z.or(26.0, 20.0)), actions);
    }

    /// COUPER TOUT, sous les racks de Jouer et de Scènes.
    pub(super) fn cut_button(&mut self, ui: &mut egui::Ui, cut: Rect, s: f32, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
        let resp = ui.interact(cut, egui::Id::unique("st_cut"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), muted, "COUPER TOUT"));
        let down = resp.is_pointer_button_down_on();
        let text = if muted { "SORTIE COUPÉE" } else { "COUPER TOUT" };
        if muted {
            p.rect_filled(cut, 7.0, if down { ua::RED_DOWN } else { ua::RED });
        } else {
            p.rect_filled(cut, 7.0, ua::RED.gamma_multiply(if down { 0.34 } else if resp.hovered() { 0.18 } else { 0.10 }));
            p.rect_stroke(cut, 7.0, Stroke::new(3.0, ua::RED), StrokeKind::Inside);
        }
        let g = grand(&p, text, cut.width() - 16.0, &[s, s * 0.9, s * 0.8], &[], caps, if muted { ua::INK } else { ua::RED_SOFT });
        put(&p, cut.center().x - g.size().x / 2.0, cut.center().y, g);
        p.text(cut.right_bottom() - vec2(9.0, 7.0), Align2::RIGHT_BOTTOM, "F9", caps(13.0), if muted { ua::INK } else { ua::RED_SOFT });
        let resp = resp.hint(if muted { "Sortie coupée : clic, ou F9, pour rétablir le son" } else { "Coupe immédiatement tout le son de sortie (F9)" });
        if !self.learn_spot(&resp, Target::Mute, actions) && resp.clicked() {
            actions.push(Action::Run(Target::Mute));
        }
    }

    /// Un rack : sa couleur, son nom, ce qu'il faut en savoir (`Tag`), son niveau, et M.
    pub(super) fn st_card(&mut self, ui: &mut egui::Ui, k: usize, form: Card, h: f32, z: &Fit, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let id = self.rack.chains[k].id;
        let live = self.rack.engine.running.is_some();
        let any_solo = self.rack.session.racks.iter().any(|r| r.solo);
        let st = self.rack_meters.get(&id);
        let clip = live && st.is_some_and(|s| s[2].clip || s[3].clip);
        let tag = rack_tag(cfg.on, cfg.mute, cfg.solo, any_solo, clip);
        let silent = matches!(tag, Some(Tag::Muted | Tag::BySolo));
        // Éteint, le son passe sans les plugins : son vrai niveau reste affiché.
        let level = if live && !silent { st.map_or(widgets::NO_LEVEL, |s| widgets::loudest(s[2].bar(), s[3].bar())) } else { widgets::NO_LEVEL };

        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(110));
        ua::silver(&p, r);
        p.rect_filled(Rect::from_min_size(r.min, vec2(z.d(10.0), h)), CornerRadius { nw: 3, sw: 3, ne: 0, se: 0 }, rack_color(cfg.color));
        ua::round_off(&p, r, 4.0, ua::RAISED);
        resp.hint(format!("{} · {}", cfg.name, self.route_text(k)));

        let (mw, ms) = match form {
            Card::Full => (z.d(60.0), 26.0),
            Card::Row => (z.d(44.0), 20.0),
            Card::Line => (z.d(34.0).min(h - 4.0), 17.0),
            Card::Tight => (36.0_f32.min(h - 4.0), 17.0),
        };
        let mr = Rect::from_center_size(pos2(r.right() - z.d(12.0) - mw / 2.0, r.center().y), vec2(mw, mw));
        let mresp = ua::button(ui, mr, egui::Id::unique(("st_m", id)), Label::Text(if tag == Some(Tag::BySolo) { "" } else { "M" }), cfg.mute.then_some(ua::RED), ua::INK, false, z.t(ms));
        if tag == Some(Tag::BySolo) {
            // Coupé par le solo d'un autre : cerclé, pas allumé.
            p.rect_stroke(mr, 4.0, Stroke::new(2.0, ua::RED), StrokeKind::Inside);
            p.text(mr.center(), Align2::CENTER_CENTER, "M", caps(z.t(ms)), ua::REMOVE_SILVER);
        }
        let mresp = mresp.hint(if cfg.mute { "Rack coupé · clic : rétablir" } else { "Couper ce rack" });
        ua::tell(ui, &mresp, cfg.mute, format!("Muet · {}", cfg.name));
        if !self.learn_spot(&mresp, Target::RackMute(id), actions) && mresp.clicked() {
            actions.push(Action::RackMute(k, !cfg.mute));
        }

        let x = r.left() + z.d(10.0) + z.d(if form == Card::Full { 14.0 } else { 10.0 });
        let w = mr.left() - z.d(10.0) - x;
        let (nf, th, tf) = match form {
            Card::Full => (caps(z.t(21.0)), z.d(26.0), z.t(16.0)),
            _ => (caps(z.t(17.0)), z.d(20.0), z.t(14.0)),
        };
        let name = |y: f32, w: f32| {
            p.text(pos2(x, y), Align2::LEFT_CENTER, fit(&p, &cfg.name, &nf, w), nf.clone(), ua::INK);
        };
        let bar = |y: f32, x0: f32, h: f32| ua::hmeter(&p, Rect::from_min_max(pos2(x0, y - h / 2.0), pos2(x + w, y + h / 2.0)), &[level], true);
        let mut tr = None;
        match form {
            Card::Full => {
                let (nh, bh) = (z.d(23.0), z.d(14.0));
                let full = tag.is_some() && !silent;
                let gap = if full { ((h - nh - th - bh) / 4.0).clamp(2.0, z.d(6.0)) } else { z.d(if tag.is_some() { 6.0 } else { 9.0 }) };
                let total = nh + tag.map_or(0.0, |_| gap + th) + if silent { 0.0 } else { gap + bh };
                let mut y = r.center().y - total / 2.0;
                name(y + nh / 2.0, w);
                y += nh + gap;
                if let Some(t) = tag {
                    tr = Some(self.st_tag(ui, t, pos2(x, y), th, tf, w, &cfg.name, id));
                    y += th + gap;
                }
                if !silent {
                    bar(y + bh / 2.0, x, bh);
                }
            }
            Card::Row => {
                let gap = z.d(4.0);
                let top = r.center().y - (z.d(20.0) + gap + th) / 2.0;
                name(top + z.d(10.0), w);
                let y = top + z.d(20.0) + gap;
                if let Some(t) = tag {
                    tr = Some(self.st_tag(ui, t, pos2(x, y), th, tf, w, &cfg.name, id));
                }
                let x0 = tr.map_or(x, |t: (Rect, bool)| t.0.right() + z.d(6.0));
                if !silent && x + w - x0 > 30.0 {
                    bar(y + th / 2.0, x0, z.d(12.0));
                }
            }
            Card::Line | Card::Tight => {
                // Un nom de rack se lit toujours en entier : l'étiquette passe dessous s'il le faut.
                let name_w = p.layout_no_wrap(cfg.name.clone(), nf.clone(), ua::INK).size().x;
                let tw = tag.map_or(0.0, |t| self.tag_width(ui, t, tf, w));
                let below = tag.is_some() && (form == Card::Tight || name_w + z.d(8.0) + tw > w);
                let y = if silent && !below { r.center().y } else { r.top() + h * if below { 0.29 } else { 0.38 } };
                let (y2, mut x0) = (r.top() + h * if below { 0.74 } else { 0.80 }, x);
                if let Some(t) = tag {
                    if below {
                        let th = (h * 0.42).round();
                        let d = self.st_tag(ui, t, pos2(x, y2 - th / 2.0), th, MIN_TEXT, w, &cfg.name, id);
                        x0 = d.0.right() + z.d(6.0);
                        tr = Some(d);
                    } else {
                        tr = Some(self.st_tag(ui, t, pos2(x + w - tw, y - th / 2.0), th, tf, w, &cfg.name, id));
                    }
                }
                name(y, if below || tag.is_none() { w } else { w - tw - z.d(8.0) });
                if !silent && x + w - x0 > 30.0 {
                    bar(y2, x0, z.d(9.0));
                }
            }
        }
        if tr.is_some_and(|t| t.1) {
            if clip {
                if let Some(s) = self.rack_meters.get_mut(&id) {
                    s[2].clip = false;
                    s[3].clip = false;
                }
            } else if cfg.solo {
                actions.push(Action::RackSolo(k, false));
            }
        }
    }

    fn tag_width(&self, ui: &egui::Ui, tag: Tag, size: f32, most: f32) -> f32 {
        (ui.painter().layout_no_wrap(tag.look().0.to_string(), caps(size), LIT).size().x + size * 1.3).min(most)
    }

    /// Étiquette d'un rack, avec les mots de la Console. SATURE et SOLO s'effacent d'un clic.
    #[allow(clippy::too_many_arguments)]
    fn st_tag(&self, ui: &mut egui::Ui, tag: Tag, at: egui::Pos2, h: f32, size: f32, most: f32, rack: &str, id: u64) -> (Rect, bool) {
        let (text, fill, edge, ink) = tag.look();
        let r = Rect::from_min_size(at, vec2(self.tag_width(ui, tag, size, most), h));
        let click = matches!(tag, Tag::Clip | Tag::Solo);
        // Un peu plus large que le dessin : c'est une cible, parfois au doigt.
        let resp = ui.interact(r.expand2(vec2(6.0, 4.0)), egui::Id::unique(("st_tag", id)), if click { Sense::click() } else { Sense::hover() });
        let p = ui.painter();
        p.rect_filled(r, 3.0, fill);
        if click && resp.hovered() {
            p.rect_filled(r, 3.0, Color32::from_white_alpha(70));
        }
        if let Some(c) = edge {
            p.rect_stroke(r, 3.0, Stroke::new(2.0, c), StrokeKind::Inside);
        }
        let g = grand(p, text, r.width() - 10.0, &[size, size - 1.0, size - 2.0, MIN_TEXT], &[], caps, ink);
        put(p, r.center().x - g.size().x / 2.0, r.center().y, g);
        if click {
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("{text} : {rack}")));
        }
        let resp = resp.hint(match tag {
            Tag::Clip => "Saturation détectée à la sortie de ce rack · clic : effacer",
            Tag::Solo => "En solo : seuls les racks en solo s'entendent · clic : annuler le solo",
            _ => tag.hint(),
        });
        (r, click && resp.clicked())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [(f32, f32); 12] = [
        (1093.0, 614.0),
        (1200.0, 640.0),
        (1280.0, 720.0),
        (1366.0, 768.0),
        (1440.0, 900.0),
        (1512.0, 982.0),
        (1536.0, 864.0),
        (1600.0, 1000.0),
        (1600.0, 1200.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3440.0, 1440.0),
    ];

    #[test]
    fn the_stage_page_fills_every_screen() {
        for (w, h) in SCREENS {
            let z = Fit::of(w, h);
            let used = z.top + INFO_H + 2.0 * (z.pad + z.gap) + z.display + z.changes + z.go;
            assert!((used - h).abs() < 1.5, "{w}x{h} : {used} {z:?}");
            assert!(z.go >= 150.0 * z.s - 1.0 && z.display >= 200.0, "{w}x{h} : {z:?}");
            assert!(w - z.left - z.right >= 600.0, "{w}x{h} : {z:?}");
            assert!(z.t(1.0) >= MIN_TEXT);
        }
        let z = Fit::of(1600.0, 1000.0);
        assert_eq!((z.top, z.left, z.display, z.changes, z.go), (92.0, 320.0, 348.0, 192.0, 282.0), "la planche validée");
        let z = Fit::of(1280.0, 720.0);
        assert_eq!((z.small, z.top, z.left, z.display, z.changes, z.go), (true, 72.0, 232.0, 262.0, 52.0, 260.0), "la planche du portable");
    }

    #[test]
    fn every_rack_is_visible_at_once_up_to_sixteen() {
        for (w, h) in SCREENS {
            let z = Fit::of(w, h);
            let used = 2.0 * z.or(12.0, 10.0) + z.or(24.0, 20.0) + z.or(92.0, 64.0) + 2.0 * z.or(8.0, 6.0) + 4.0;
            let room = h - z.top - INFO_H - used * z.s - 2.0;
            let mut last = f32::MAX;
            for n in 1..=16 {
                let (form, ch, gap) = cards(room, n, &z);
                assert!(ch <= last, "{w}x{h}, {n} racks");
                last = ch;
                // Seize racks tiennent sans défiler dès que l'écran a la hauteur de la planche.
                if n <= 8 || (!z.small && z.s >= 0.95) {
                    assert!(n as f32 * ch + (n - 1) as f32 * gap <= room + 1.0, "{w}x{h}, {n} racks : {form:?} {ch}");
                }
            }
        }
        let z = Fit::of(1600.0, 1000.0);
        assert_eq!(cards(664.0, 8, &z).0, Card::Row);
        assert_eq!(cards(710.0, 8, &z).0, Card::Full);
        assert_eq!(cards(710.0, 16, &z).0, Card::Line);
    }

    #[test]
    fn alert_titles_read_on_two_lines() {
        assert_eq!(two_lines("AUDIO ARRÊTÉ"), "AUDIO\nARRÊTÉ");
        assert_eq!(two_lines("AUCUN SON D'ENTRÉE"), "AUCUN SON\nD'ENTRÉE");
        assert_eq!(two_lines("SORTIE COUPÉE"), "SORTIE\nCOUPÉE");
    }

    #[test]
    fn go_says_which_keys_launch_it() {
        assert_eq!(go_keys(None, false), "Espace · Page suivante");
        assert_eq!(go_keys(Some(Trigger::Cc { ch: 0, cc: 80 }), false), "Espace · Page suivante · MIDI CC 80");
        assert_eq!(go_keys(Some(Trigger::Note { ch: 2, note: 36 }), true), "Espace · MIDI note 36");
        assert_eq!(go_keys(Some(Trigger::Key('g')), true), "Espace · touche g");
    }
}
