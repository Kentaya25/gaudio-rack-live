//! Projets : le nom dans la barre du haut et son panneau (A), la page PROJETS (B), et leurs fenêtres
//! (planches validées le 22/12). La vie du projet ouvert est dans `rack/projets.rs`.

use crate::rack::Cure;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Painter, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder};

use super::baie::{dark_button, draw_look, look_w, panel_title, rack_plate, regular, Look, HEAD};
use super::console::{Menu, LIT, LIT_INK, NAV_W};
use super::racks::fit;
use super::reglages::show_file;
use super::routage::para;
use super::scenes::REMOVE_INK;
use super::ua::{self, caps, hex, Label};
use super::{Action, App, View};
use crate::journal::{a_quand, quand};
use crate::projet::{self, Fiche, Ligne, Lu};
use crate::session::{OutPair, Session};
use crate::ui::theme::{rack_color, strong};
use crate::ui::widgets::Hint;
use crate::vst::module::ClassEntry;

const GAP: f32 = 12.0;
/// Le projet ouvert, dans les deux listes.
const OPEN: Look = ("OUVERT", LIT, None, LIT_INK);
/// Largeur utile du panneau (620 points avec ses bords).
const PANEL_W: f32 = 588.0;
/// La liste se relit pendant qu'on la regarde.
const RELIRE: Duration = Duration::from_secs(3);

/// Ce que l'utilisateur demande sur les projets, appliqué en fin d'image.
pub(super) enum Geste {
    Nouveau { nom: String, copie: bool },
    Ouvrir(Box<Lu>),
    Renommer(String),
    EnregistrerSous(PathBuf),
    Exporter(PathBuf),
    Retirer(PathBuf),
    Revenir,
}

/// À quoi sert la fenêtre de fichiers du système.
#[derive(Clone, Copy, PartialEq)]
enum Choix {
    Ouvrir,
    EnregistrerSous,
    Exporter,
    /// Un dossier de plugins (page Réglages).
    Plugins,
}

type Dialogue = Pin<Box<dyn Future<Output = Option<PathBuf>>>>;

struct Nouveau {
    nom: String,
    copie: bool,
    /// Première image : le nom proposé est sélectionné, on tape par-dessus.
    neuf: bool,
}

#[derive(Default)]
pub(super) struct EtatProjets {
    liste: Vec<Ligne>,
    lecture: Option<Receiver<Vec<Ligne>>>,
    lue: Option<Instant>,
    /// La liste est à l'écran.
    vue: bool,
    /// Nom en cours de saisie, et son champ est à l'écran.
    nom: Option<String>,
    nom_vu: bool,
    nouveau: Option<Nouveau>,
    /// Projet en cours de lecture (dans un fil à part : une clé peut être lente).
    ouvre: Option<(String, Receiver<Result<Lu>>)>,
    /// Projet lu, qui attend l'accord de l'utilisateur.
    demande: Option<Box<Lu>>,
    retirer: Option<Ligne>,
    revenir: bool,
    choix: Option<Choix>,
    dialogue: Option<(Choix, Dialogue)>,
    /// Essais : réponse de la prochaine fenêtre de fichiers (celle du système ne s'ouvre pas).
    #[cfg(test)]
    pub(super) reponse: Option<PathBuf>,
}

// ---------------------------------------------------------------------------
// Textes
// ---------------------------------------------------------------------------

/// « 1 rack », « 16 racks », « aucune scène ».
fn compte(n: usize, mot: &str, aucun: &str) -> String {
    match n {
        0 => format!("{aucun} {mot}"),
        1 => format!("1 {mot}"),
        _ => format!("{n} {mot}s"),
    }
}

fn resume(f: Option<&Fiche>) -> String {
    f.map_or("fichier illisible".into(), |f| format!("{} · {}", compte(f.racks, "rack", "aucun"), compte(f.scenes, "scène", "aucune")))
}

fn assignations(n: usize) -> String {
    match n {
        0 => "aucune assignation".into(),
        1 => "1 assignation".into(),
        _ => format!("{n} assignations"),
    }
}

/// « Pro-G », « Pro-G et Saturn 2 », « A, B, C et 4 autres ».
fn enumere(noms: &[String]) -> String {
    let montres = if noms.len() > 4 { 3 } else { noms.len() };
    let reste = noms.len() - montres;
    let mut v: Vec<String> = noms[..montres].to_vec();
    if reste > 0 {
        v.push(format!("{reste} autres"));
    }
    match v.split_last() {
        Some((d, debut)) if !debut.is_empty() => format!("{} et {d}", debut.join(", ")),
        Some((d, _)) => d.clone(),
        None => String::new(),
    }
}

/// Canaux à partir de 0, écrits comme sur la carte : « 5 », « 5 et 6 », « 5 à 8 », « 3 et 5 à 8 ».
fn canaux(c: &BTreeSet<usize>) -> String {
    let mut plages: Vec<(usize, usize)> = Vec::new();
    for n in c.iter().map(|n| n + 1) {
        match plages.last_mut() {
            Some((_, b)) if *b + 1 == n => *b = n,
            _ => plages.push((n, n)),
        }
    }
    let mots: Vec<String> = plages
        .into_iter()
        .flat_map(|(a, b)| match b - a {
            0 => vec![a.to_string()],
            1 => vec![a.to_string(), b.to_string()],
            _ => vec![format!("{a} à {b}")],
        })
        .collect();
    match mots.split_last() {
        Some((d, debut)) if !debut.is_empty() => format!("{} et {d}", debut.join(", ")),
        Some((d, _)) => d.clone(),
        None => String::new(),
    }
}

/// « Documents › Gaudio Rack Live › Concert.racklive ».
fn chemin_lisible(f: &Path, documents: Option<&Path>) -> Vec<String> {
    let nom = |c: std::path::Component| match c {
        std::path::Component::RootDir => None,
        c => Some(c.as_os_str().to_string_lossy().into_owned()),
    };
    match documents.and_then(|d| f.strip_prefix(d).ok()) {
        Some(r) => std::iter::once("Documents".to_string()).chain(r.components().filter_map(nom)).collect(),
        None => f.components().filter_map(nom).collect(),
    }
}

/// Une ligne de la fenêtre « Ouvrir » : tout va bien (vert) ou à savoir (ambre).
struct Point {
    bon: bool,
    titre: String,
    detail: String,
}

/// Ce que cet ordinateur a pour jouer ce projet.
struct Ici<'a> {
    connus: Vec<&'a ClassEntry>,
    /// L'analyse des plugins n'est pas finie.
    analyse: bool,
    /// Canaux d'entrée et de sortie de la carte, si on les connaît.
    carte: Option<(usize, usize)>,
    /// Sorties Windows installées.
    windows: usize,
}

/// Ce qui viendra, et ce qui manque, si on ouvre ce projet ici.
fn bilan(f: &Fiche, s: &Session, ici: &Ici) -> Vec<Point> {
    let mut v = vec![Point {
        bon: true,
        titre: format!(
            "{}, {}, {} MIDI",
            compte(f.racks, "rack", "aucun"),
            compte(f.scenes, "scène", "aucune"),
            assignations(f.midi)
        ),
        detail: String::new(),
    }];
    let (mut total, mut absents) = (0, Vec::<(String, usize)>::new());
    for x in s.racks.iter().flat_map(|r| &r.slots) {
        total += 1;
        if !ici.connus.iter().any(|c| projet::meme_plugin(&x.entry, c)) {
            match absents.iter_mut().find(|(n, _)| *n == x.entry.name) {
                Some((_, k)) => *k += 1,
                None => absents.push((x.entry.name.clone(), 1)),
            }
        }
    }
    let manque: usize = absents.iter().map(|(_, k)| k).sum();
    if total > 0 {
        v.push(Point { bon: true, titre: format!("{} sur {total}", compte(total - manque, "plugin", "aucun")), detail: String::new() });
        v[1].bon = total > manque;
    }
    if manque > 0 {
        let noms: Vec<String> = absents.into_iter().map(|(n, k)| if k > 1 { format!("{n} (×{k})") } else { n }).collect();
        let noms = enumere(&noms);
        let un = manque == 1;
        v.push(if ici.analyse {
            Point {
                bon: false,
                titre: if un { "1 plugin pas encore trouvé".into() } else { format!("{manque} plugins pas encore trouvés") },
                detail: format!("{noms}. L'analyse des plugins est en cours : {}", if un { "il prendra sa place s'il est trouvé." } else { "ils prendront leur place s'ils sont trouvés." }),
            }
        } else {
            Point {
                bon: false,
                titre: if un { "1 plugin absent ici".into() } else { format!("{manque} plugins absents ici") },
                detail: format!(
                    "{noms}. {}",
                    if un { "Sa place et ses réglages sont gardés : il revient dès qu'il est installé." } else { "Leur place et leurs réglages sont gardés : ils reviennent dès qu'ils sont installés." }
                ),
            }
        });
    }
    let outs: Vec<&OutPair> = s.racks.iter().flat_map(|r| &r.outs).collect();
    if let Some((ne, ns)) = ici.carte {
        let entrees: BTreeSet<usize> = s.racks.iter().filter(|r| r.has_input()).flat_map(|r| [r.in_l, r.in_r]).filter(|c| *c >= ne).collect();
        let sorties: BTreeSet<usize> = outs.iter().filter(|o| o.micro_place().is_none()).flat_map(|o| [o.l, o.r]).filter(|c| *c >= ns).collect();
        for (c, mot, verbe, autre) in [(entrees, "Entrée", "écoutent", "une autre entrée"), (sorties, "Sortie", "vont", "une autre sortie")] {
            if c.is_empty() {
                continue;
            }
            let s = if c.len() > 1 { "s" } else { "" };
            let y = match (mot, c.len()) {
                ("Sortie", _) => "y ",
                (_, 1) => "l'",
                _ => "les ",
            };
            v.push(Point {
                bon: false,
                titre: format!("{mot}{s} {} absente{s} de ta carte", canaux(&c)),
                detail: format!("Les racks qui {y}{verbe} restent muets. Choisis-leur {autre} dans Routing."),
            });
        }
    }
    if outs.iter().any(|o| o.micro_place().is_some_and(|k| k >= ici.windows)) {
        v.push(Point { bon: false, titre: "Sortie Windows absente ici".into(), detail: "Les racks qui y vont ne passent pas dans les applis. Tu peux l'installer dans Routing.".into() });
    }
    v
}

// ---------------------------------------------------------------------------
// Dessin
// ---------------------------------------------------------------------------

fn cap(p: &Painter, r: Rect, gauche: &str, droite: &str) {
    p.text(r.left_center(), Align2::LEFT_CENTER, gauche, caps(13.0), ua::INK_D2);
    p.text(r.right_center(), Align2::RIGHT_CENTER, droite, FontId::new(13.0, strong()), ua::INK_D2);
}

/// « OUVERT », contre le bord droit.
fn ouvert_tag(p: &Painter, droite: f32, cy: f32) {
    let w = look_w(p, OPEN, 13.0, 8.0);
    draw_look(p, Rect::from_min_size(pos2(droite - w, cy - 11.0), vec2(w, 22.0)), OPEN, 13.0);
}

/// Racks et scènes du projet ouvert, sur deux colonnes : hauteur d'une ligne, lignes montrées.
#[derive(Clone, Copy, Debug)]
struct Contenu {
    rack: (f32, usize),
    scene: (f32, usize),
}

/// Titre d'une partie du contenu, et l'écart entre les deux.
const TITRE: f32 = 26.0;
const ENTRE: f32 = 10.0;

fn contenu(place: f32, racks: usize, scenes: usize) -> Contenu {
    const RACK: f32 = 32.0;
    const SCENE: f32 = 24.0;
    let libre = place - 2.0 * TITRE - ENTRE;
    let (lr, ls) = (racks.div_ceil(2), scenes.div_ceil(2).max(1));
    let voulu = lr as f32 * RACK + ls as f32 * SCENE;
    if voulu <= libre {
        // Tout tient : les lignes prennent un peu de hauteur, sans s'étirer.
        let k = (libre / voulu).min(1.4);
        return Contenu { rack: ((RACK * k).floor(), lr), scene: ((SCENE * k).floor().min(30.0), ls) };
    }
    // Trop de monde : deux tiers de la place aux racks, ce qu'ils laissent aux scènes, et l'inverse.
    let tient = |h: f32, pas: f32| (h / pas).max(0.0) as usize;
    let r = lr.min(tient(libre * 0.66, RACK).max(4)).min(tient(libre - SCENE, RACK));
    let s = ls.min(tient(libre - r as f32 * RACK, SCENE)).max(1);
    let r = lr.min(tient(libre - s as f32 * SCENE, RACK));
    Contenu { rack: (RACK, r), scene: (SCENE, s) }
}

fn largeur(p: &Painter, t: &str, f: &FontId) -> f32 {
    p.layout_no_wrap(t.to_string(), f.clone(), LIT).size().x
}

/// Cadenas du mode Jouer. `k` = 1 : 10 px de large.
pub(super) fn cadenas(p: &Painter, c: egui::Pos2, k: f32, col: Color32) {
    p.rect_filled(Rect::from_min_size(c + vec2(-5.0, -1.0) * k, vec2(10.0, 7.0) * k), 1.5 * k, col);
    let anse: Vec<egui::Pos2> = std::iter::once(c + vec2(-2.7, -1.0) * k)
        .chain((0..=8).map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 8.0);
            c + (vec2(0.0, -2.8) + vec2(a.cos(), a.sin()) * 2.7) * k
        }))
        .chain([c + vec2(2.7, -1.0) * k])
        .collect();
    p.add(egui::Shape::line(anse, Stroke::new(1.5 * k, col)));
}

/// Ligne d'action en texte (« Montrer le dossier › »).
fn lien(ui: &mut egui::Ui, ancre: Align2, at: egui::Pos2, id: &str, texte: &str, aide: &str) -> bool {
    let f = FontId::new(14.0, strong());
    let r = ancre.anchor_size(at, vec2(largeur(ui.painter(), texte, &f), 20.0));
    let resp = ui.interact(r.expand2(vec2(6.0, 3.0)), egui::Id::unique(("projet_lien", id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, texte));
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, texte, f, if resp.hovered() { LIT } else { ua::PALE_TOP });
    resp.hint(aide).clicked()
}

/// Le bouton de droite d'une fenêtre : son texte, sa couleur et son encre, sa largeur.
struct Oui<'a>(&'a str, Color32, Color32, f32);

const ROUGE: (Color32, Color32) = (ua::RED, ua::INK);

/// Fenêtre des projets. `contenu` rend vrai pour valider au clavier. `Some(true)` : oui ;
/// `Some(false)` : annulé (Annuler, Échap ou clic à côté) ; `None` : encore ouverte.
fn fenetre(ctx: &egui::Context, id: &str, titre: &str, oui: Oui, permis: bool, contenu: impl FnOnce(&mut egui::Ui) -> bool) -> Option<bool> {
    let cadre = Frame::NONE.fill(ua::TILE).stroke(Stroke::new(1.0, ua::EDGE)).corner_radius(8).inner_margin(Margin::same(22));
    let mut res = None;
    let rep = egui::Modal::new(egui::Id::unique(("projet_fenetre", id))).frame(cadre).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        let f = FontId::new(22.0, strong());
        let t = fit(ui.painter(), titre, &f, 480.0);
        ui.label(RichText::new(t).font(f).color(ua::INK_D));
        if contenu(ui) && permis {
            res = Some(true);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let Oui(texte, couleur, encre, l) = oui;
            let l = l.max(largeur(ui.painter(), texte, &caps(14.0)) + 36.0);
            let (a, _) = ui.allocate_exact_size(vec2(l, 38.0), Sense::hover());
            let go = ua::button(ui, a, egui::Id::unique(("projet_oui", id)), Label::Text(texte), Some(couleur), encre, true, 14.0);
            if !permis {
                ua::dim(ui, a.expand(3.0), &go, texte);
            }
            if go.clicked() && permis {
                res = Some(true);
            }
            let (b, _) = ui.allocate_exact_size(vec2(130.0, 38.0), Sense::hover());
            let non = ua::button(ui, b, egui::Id::unique(("projet_non", id)), Label::Text("ANNULER"), None, LIT_INK, true, 14.0);
            // Au clavier, une question arrive sur ANNULER ; un nom à taper garde la main.
            if ui.memory(|m| m.focused()).is_none() {
                non.request_focus();
            }
            if non.clicked() {
                res = Some(false);
            }
        });
    });
    if res.is_none() && rep.should_close() {
        res = Some(false);
    }
    res
}

fn phrase(ui: &mut egui::Ui, t: &str, c: Color32) {
    let g = para(ui.painter(), t, 15.0, c, ui.available_width());
    ui.label(g);
}

/// Une ligne du bilan : témoin, titre, détail.
fn point(ui: &mut egui::Ui, pt: &Point) {
    let w = ui.available_width();
    let p = ui.painter().clone();
    let t = p.layout(pt.titre.clone(), FontId::new(15.0, strong()), LIT, w - 45.0);
    let d = (!pt.detail.is_empty()).then(|| para(&p, &pt.detail, 13.0, ua::SILVER_LOW, w - 45.0));
    let h = 20.0 + t.size().y + d.as_ref().map_or(0.0, |d| d.size().y + 3.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    p.rect_filled(r, 5.0, ua::DARK);
    ua::led(&p, pos2(r.left() + 16.5, r.top() + 10.0 + t.size().y.min(20.0) / 2.0), 4.5, if pt.bon { ua::GREEN } else { ua::AMBER }, true);
    let y = r.top() + 10.0;
    let bas = y + t.size().y + 3.0;
    p.galley(pos2(r.left() + 33.0, y), t, LIT);
    if let Some(d) = d {
        p.galley(pos2(r.left() + 33.0, bas), d, ua::SILVER_LOW);
    }
}

/// Un des deux départs d'un nouveau projet.
fn depart(ui: &mut egui::Ui, id: &str, on: bool, titre: &str, detail: &str) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let resp = ui.interact(r, egui::Id::unique(("projet_depart", id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, titre));
    let p = ui.painter();
    p.rect_filled(r, 5.0, ua::DARK);
    let (e, c) = if on { (2.0, LIT) } else { (1.0, if resp.hovered() { ua::EDGE_DIM } else { ua::EDGE }) };
    p.rect_stroke(r, 5.0, Stroke::new(e, c), StrokeKind::Inside);
    let b = pos2(r.left() + 21.0, r.center().y);
    if on {
        p.circle_filled(b, 9.0, LIT);
        p.circle_filled(b, 3.0, LIT_INK);
    } else {
        p.circle_filled(b, 9.0, LIT_INK);
        p.circle_stroke(b, 8.0, Stroke::new(2.0, ua::INK_D3));
    }
    let x = r.left() + 42.0;
    p.text(pos2(x, r.top() + 20.0), Align2::LEFT_CENTER, titre, FontId::new(15.0, strong()), LIT);
    let f = regular(13.0);
    p.text(pos2(x, r.top() + 39.0), Align2::LEFT_CENTER, fit(p, detail, &f, r.right() - 12.0 - x), f, ua::SILVER_LOW);
    resp.clicked()
}

/// Champ de nom dans son puits noir.
fn champ(ui: &mut egui::Ui, r: Rect, t: &mut String, id: egui::Id) -> egui::Response {
    ua::well(ui.painter(), r, false);
    let dedans = Rect::from_center_size(r.center() + vec2(0.0, 1.5), vec2(r.width() - 24.0, 24.0));
    ui.scope_builder(UiBuilder::new().max_rect(dedans), |ui| {
        // Texte sélectionné : clair sur bleu, pas bleu sur bleu.
        ui.visuals_mut().selection.stroke.color = LIT;
        ui.add(
            egui::TextEdit::singleline(t)
                .id(id)
                .frame(Frame::NONE)
                .font(FontId::new(16.0, strong()))
                .text_color(ua::LCD)
                .desired_width(f32::INFINITY)
                .char_limit(80)
                .align(Align2::LEFT_CENTER),
        )
    })
    .inner
}

impl App {
    // -----------------------------------------------------------------------
    // Suivi, à chaque image
    // -----------------------------------------------------------------------
    pub(super) fn suivre_projets(&mut self, frame: &eframe::Frame, actions: &mut Vec<Action>) {
        // Le champ du nom a disparu pendant la saisie (panneau fermé, autre page) : le nom tapé compte.
        if !std::mem::take(&mut self.projets.nom_vu) {
            if let Some(n) = self.projets.nom.take() {
                actions.push(Action::Projet(Geste::Renommer(n)));
            }
        }
        let e = &mut self.projets;
        if let Some(rx) = &e.lecture {
            match rx.try_recv() {
                Ok(l) => {
                    e.liste = l;
                    e.lecture = None;
                }
                Err(TryRecvError::Disconnected) => e.lecture = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if std::mem::take(&mut e.vue) && e.lecture.is_none() && e.lue.is_none_or(|t| t.elapsed() > RELIRE) {
            e.lue = Some(Instant::now());
            let (tx, rx) = channel();
            e.lecture = Some(rx);
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                if tx.send(projet::lister(&projet::dossier())).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        if let Some(c) = self.projets.choix.take().filter(|_| self.projets.dialogue.is_none()) {
            let d = self.dialogue(c, frame);
            self.projets.dialogue = Some((c, d));
        }
        if let Some((c, d)) = &mut self.projets.dialogue {
            if let Poll::Ready(f) = d.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                let c = *c;
                self.projets.dialogue = None;
                match (c, f) {
                    (Choix::Ouvrir, Some(f)) => self.lire_projet(f),
                    (Choix::EnregistrerSous, Some(f)) => actions.push(Action::Projet(Geste::EnregistrerSous(f))),
                    (Choix::Exporter, Some(f)) => actions.push(Action::Projet(Geste::Exporter(f))),
                    (Choix::Plugins, Some(f)) => self.add_folder(f, actions),
                    (_, None) => {}
                }
            }
        }
        // En mode Jouer, le projet ne change pas : ce qui est lu attend la sortie du mode.
        if !self.stage {
            if let Some((nom, rx)) = &self.projets.ouvre {
                match rx.try_recv() {
                    Ok(lu) => {
                        let nom = nom.clone();
                        self.projets.ouvre = None;
                        match lu {
                            Ok(lu) => self.proposer(lu, actions),
                            Err(e) => self.rack.fail(format!("Impossible d'ouvrir « {nom} » : {e:#}")),
                        }
                    }
                    Err(TryRecvError::Disconnected) => self.projets.ouvre = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
    }

    /// PARCOURIR… de la page Réglages : la fenêtre de dossiers du système.
    pub(super) fn choisir_dossier(&mut self) {
        self.projets.choix = Some(Choix::Plugins);
    }

    /// Fenêtre de fichiers du système. Elle vit à part : pendant ce temps les pédales jouent toujours.
    fn dialogue(&mut self, c: Choix, frame: &eframe::Frame) -> Dialogue {
        #[cfg(test)]
        let essai = Some(self.projets.reponse.take());
        #[cfg(not(test))]
        let essai: Option<Option<PathBuf>> = None;
        if let Some(r) = essai {
            return Box::pin(std::future::ready(r));
        }
        let d = rfd::AsyncFileDialog::new().set_parent(frame);
        if c == Choix::Plugins {
            return Box::pin(async move { d.set_title("Dossier de plugins VST3").pick_folder().await.map(|h| h.path().to_path_buf()) });
        }
        let d = d.add_filter("Projet Rack Live", &[projet::EXTENSION]);
        let d = match c {
            Choix::Ouvrir => d.set_title("Ouvrir un projet"),
            Choix::EnregistrerSous => d.set_title("Enregistrer le projet sous"),
            Choix::Exporter | Choix::Plugins => d.set_title("Exporter une copie du projet"),
        };
        let dossier = projet::dossier();
        // Tout premier lancement : le dossier n'existe pas encore, le système ouvrirait n'importe où.
        let _ = std::fs::create_dir_all(&dossier);
        let d = if c == Choix::Exporter { d } else { d.set_directory(&dossier) };
        let nom = format!("{}.{}", projet::nom_de_fichier(self.rack.nom_projet()), projet::EXTENSION);
        Box::pin(async move {
            let f = if c == Choix::Ouvrir { d.pick_file().await } else { d.set_file_name(nom).save_file().await };
            f.map(|h| h.path().to_path_buf())
        })
    }

    fn lire_projet(&mut self, f: PathBuf) {
        let nom = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            if tx.send(projet::lire(&f)).is_ok() {
                ctx.request_repaint();
            }
        });
        self.rack.status(format!("Lecture de « {nom} »…"));
        self.projets.ouvre = Some((nom, rx));
    }

    /// Le son tourne, ou va repartir tout seul.
    fn sonne(&self) -> bool {
        self.rack.engine.running.is_some() || self.rack.audio_wanted
    }

    /// Projet lu : on l'ouvre, ou on demande d'abord.
    fn proposer(&mut self, lu: Lu, actions: &mut Vec<Action>) {
        let ouvert = self.rack.session.projet.as_ref().is_some_and(|p| meme(&p.fichier, &lu.fichier));
        if !ouvert && (self.sonne() || lu.fiche.poste != self.rack.session.poste) {
            self.projets.demande = Some(Box::new(lu));
        } else {
            actions.push(Action::Projet(Geste::Ouvrir(Box::new(lu))));
        }
    }

    pub(super) fn geste_projet(&mut self, g: Geste) {
        self.projets.lue = None;
        let mut change = false;
        let r = match g {
            Geste::Nouveau { nom, copie: true } => {
                self.rack.copier_sous(&nom);
                Ok(())
            }
            Geste::Nouveau { nom, copie: false } => self.rack.nouveau_projet(&nom).map(|()| change = true),
            Geste::Ouvrir(lu) => self.rack.ouvrir_projet(*lu, &self.classes).map(|c| change = c),
            Geste::Revenir => self.rack.revenir_a_l_ouverture(&self.classes).map(|()| change = true),
            Geste::Renommer(n) => self.rack.renommer_projet(&n),
            Geste::EnregistrerSous(f) => {
                self.rack.enregistrer_sous(f);
                Ok(())
            }
            Geste::Exporter(f) => {
                self.rack.exporter(f);
                Ok(())
            }
            Geste::Retirer(f) => projet::a_la_corbeille(&f).map(|()| {
                let nom = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                self.projets.liste.retain(|l| l.fichier != f);
                self.rack.info(format!("« {nom} » est dans la corbeille"));
            }),
        };
        if let Err(e) = r {
            self.rack.fail_at(Cure::Projects, format!("Projet : {e:#}"));
        }
        if change {
            self.projet_change();
        }
    }

    /// Un autre travail est à l'écran : rien de ce qui visait l'ancien ne doit rester en attente.
    fn projet_change(&mut self) {
        self.confirm_remove = None;
        self.confirm_remove_rack = None;
        self.confirm_scene_delete = None;
        self.confirm_scene_update = None;
        self.cues_seen = None;
        self.stage_seen = None;
        self.unit_sel = None;
        self.editing_scene = None;
        self.learning = None;
        self.learn_all = false;
        self.learn_done = None;
        self.midi_draft = None;
        self.midi_learn_draft = false;
        self.renaming = None;
        self.renaming_rack = None;
        self.route_drag = None;
        self.route_hold = None;
        self.confirm_tone = false;
        self.confirm_stop = false;
        self.route_sel = None;
        self.route_extra_in.clear();
        self.route_extra_out.clear();
        self.route_all = false;
        self.show_start = None;
        self.show_seen = None;
        self.scene_since = None;
        self.rack_meters.clear();
        self.plug_meters.clear();
        self.out_meters.clear();
        self.ua_scroll_to = Some(0.0);
        self.midi_sync(true);
        self.midi_sel = self.rack.session.midi_devices.first().map(|d| d.name.clone()).or_else(|| self.midi_ports.first().cloned());
        // Le son repart quand les plugins sont chargés (voir `ui`).
        self.pending_autostart = self.rack.audio_wanted;
    }

    // -----------------------------------------------------------------------
    // Morceaux communs
    // -----------------------------------------------------------------------

    /// Témoin et mot : « Enregistré », « Enregistré à 21:47 », « Non enregistré ».
    pub(super) fn etat_projet(&self, heure: bool) -> (Color32, Color32, String) {
        if self.rack.projet_en_panne() {
            return (ua::AMBER, ua::AMBER, "Non enregistré".into());
        }
        let t = self.rack.projet.enregistre.filter(|_| heure).map_or("Enregistré".into(), |t| format!("Enregistré {}", a_quand(t)));
        (ua::INK_D2, ua::INK_D2, t)
    }

    /// Dessine l'état à partir de `x`, centré en `cy` ; rend sa droite.
    fn etat_dessine(&self, p: &Painter, x: f32, cy: f32, heure: bool, alerte: Option<Color32>) -> f32 {
        let (led, encre, t) = self.etat_projet(heure);
        let (led, encre) = (alerte.unwrap_or(led), alerte.unwrap_or(encre));
        if self.rack.projet_en_panne() {
            ua::led(p, pos2(x + 5.0, cy), 3.5, led, true);
        } else {
            // Une coche, pas un voyant : le vert veut dire « ça tourne ».
            p.add(egui::Shape::line(vec![pos2(x, cy + 0.5), pos2(x + 3.5, cy + 4.0), pos2(x + 10.5, cy - 4.0)], Stroke::new(2.0, led)));
        }
        p.text(pos2(x + 18.0, cy), Align2::LEFT_CENTER, t, FontId::new(13.0, strong()), encre).right()
    }

    pub(super) fn etat_aide(&self) -> String {
        if self.rack.projet_en_panne() {
            "Le fichier du projet ne s'écrit pas (clé retirée, disque plein ?) : ton travail reste sur cet ordinateur, Rack Live réessaie".into()
        } else {
            "Le projet s'enregistre tout seul dans son fichier".into()
        }
    }

    /// Nom du projet, modifiable sur place : Entrée ou clic ailleurs pour valider, Échap pour annuler.
    fn champ_nom(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let mut t = self.projets.nom.clone().unwrap_or_else(|| self.rack.nom_projet().to_string());
        let resp = champ(ui, r, &mut t, egui::Id::unique("projet_nom_champ")).hint("Nom du projet, et de son fichier · Entrée : valider · Échap : annuler");
        self.projets.nom_vu = true;
        if resp.has_focus() {
            self.projets.nom = Some(t);
        } else if resp.lost_focus() {
            self.projets.nom = None;
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && t != self.rack.nom_projet() {
                actions.push(Action::Projet(Geste::Renommer(t)));
            }
        }
    }

    /// « Mes projets », le projet ouvert compris même s'il est ailleurs (clé USB). Vrai : c'est lui.
    fn mes_projets(&mut self) -> Vec<(Ligne, bool)> {
        self.projets.vue = true;
        let Some(o) = &self.rack.session.projet else { return Vec::new() };
        let ouvert = Ligne { fichier: o.fichier.clone(), nom: o.nom.clone(), fiche: Some(self.rack.fiche_projet()), date: self.rack.projet.enregistre.unwrap_or_else(SystemTime::now) };
        let mut v: Vec<(Ligne, bool)> = self.projets.liste.iter().filter(|l| !meme(&l.fichier, &o.fichier)).map(|l| (l.clone(), false)).collect();
        let ici = v.iter().position(|(l, _)| l.date <= ouvert.date).unwrap_or(v.len());
        v.insert(if projet::dossier() == ouvert.fichier.parent().unwrap_or(Path::new("")) { ici } else { 0 }, (ouvert, true));
        v
    }

    /// « Revenir à l'ouverture (20:02)… », si on peut.
    fn texte_retour(&self) -> Option<String> {
        self.rack.ouverture().map(|t| format!("Revenir à l'ouverture ({})…", quand(t).trim_start_matches("aujourd'hui ")))
    }

    fn montrer_projet(&self) {
        let Some(p) = &self.rack.session.projet else { return };
        if p.fichier.exists() {
            show_file(&p.fichier);
        } else {
            show_file(p.fichier.parent().unwrap_or(&p.fichier));
        }
    }

    fn demander_nouveau(&mut self) {
        let (nom, _) = projet::libre(&projet::dossier(), "Nouveau projet");
        self.projets.nouveau = Some(Nouveau { nom, copie: false, neuf: true });
    }

    // -----------------------------------------------------------------------
    // A : le nom dans la barre du haut, et son panneau
    // -----------------------------------------------------------------------
    /// `alerte` : l'encre à prendre quand la barre est rouge ou ambre. Renvoie le bord droit de l'état.
    pub(super) fn projet_barre(&mut self, ui: &mut egui::Ui, x: f32, alerte: Option<Color32>, actions: &mut Vec<Action>) -> f32 {
        let cy = ui.max_rect().center().y;
        let p = ui.painter().clone();
        let f = FontId::new(14.0, strong());
        let nom = fit(&p, self.rack.nom_projet(), &f, 360.0);
        let tw = largeur(&p, &nom, &f);
        let mut fin = x + tw;
        if self.view == View::Projects {
            p.text(pos2(x, cy), Align2::LEFT_CENTER, &nom, f, alerte.unwrap_or(LIT));
        } else {
            let r = Rect::from_min_size(pos2(x, cy - 14.0), vec2(tw + 43.0, 28.0));
            fin = r.right();
            let resp = ui.interact(r, egui::Id::unique("projet_nom"), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Projet {nom}")));
            let ouvert = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
            p.rect_filled(r, 4.0, if ouvert || resp.hovered() { ua::EDGE } else { ua::RAISED });
            p.rect_stroke(r, 4.0, Stroke::new(1.0, ua::EDGE), StrokeKind::Inside);
            p.text(pos2(x + 12.0, cy), Align2::LEFT_CENTER, &nom, f, LIT);
            ua::caret(&p, pos2(r.right() - 16.5, cy), ua::PALE);
            let resp = resp.hint("Le projet ouvert · clic : le renommer, en ouvrir un autre, l'exporter");
            let cadre = Frame::NONE.fill(ua::DEEP).stroke(Stroke::new(1.0, ua::EDGE)).corner_radius(8).inner_margin(Margin::same(15)).shadow(egui::Shadow {
                offset: [0, 14],
                blur: 40,
                spread: 0,
                color: Color32::from_black_alpha(170),
            });
            egui::Popup::from_toggle_button_response(&resp)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(cadre)
                .gap(4.0)
                .width(PANEL_W)
                .show(|ui| {
                    if self.projet_panneau(ui, actions) {
                        ui.close();
                    }
                });
        }
        let g = self.etat_dessine(&p, fin + 14.0, cy, false, alerte);
        ui.interact(Rect::from_min_max(pos2(fin + 10.0, cy - 12.0), pos2(g + 4.0, cy + 12.0)), egui::Id::unique("projet_etat"), Sense::hover()).hint(self.etat_aide());
        g
    }

    /// Contenu du panneau. Vrai : il se ferme.
    fn projet_panneau(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) -> bool {
        let mut fermer = false;
        let lignes = self.mes_projets();
        let retour = self.texte_retour();
        // Tout sauf la liste ; la liste prend la hauteur qui reste.
        const FIXE: f32 = 15.0 + GAP + 36.0 + GAP + 34.0 + GAP + 1.0 + GAP + 15.0 + GAP + GAP + 1.0 + GAP + 20.0;
        let voulu = lignes.len() as f32 * 42.0 - 2.0;
        let place = ui.ctx().content_rect().height() - 38.0 - 30.0 - 40.0 - FIXE;
        let lh = voulu.min(place).max(40.0);
        let (tout, _) = ui.allocate_exact_size(vec2(PANEL_W, FIXE + lh), Sense::hover());
        let p = ui.painter().clone();
        let bande = |y: f32, h: f32| Rect::from_min_size(pos2(tout.left(), y), vec2(PANEL_W, h));
        let mut y = tout.top();
        cap(&p, bande(y, 15.0), "PROJET OUVERT", "");
        y += 15.0 + GAP;
        let (_, _, etat) = self.etat_projet(true);
        let ew = largeur(&p, &etat, &FontId::new(13.0, strong())) + 18.0;
        self.champ_nom(ui, Rect::from_min_size(pos2(tout.left(), y), vec2(PANEL_W - ew - 14.0, 36.0)), actions);
        self.etat_dessine(&p, tout.right() - ew, y + 18.0, true, None);
        y += 36.0 + GAP;
        let l = (PANEL_W - 170.0 - 24.0) / 3.0;
        let mut x = tout.left();
        for (i, (t, w, aide)) in [
            ("NOUVEAU…", l, "Un projet vide, ou une copie de celui-ci"),
            ("OUVRIR…", l, "Ouvrir un fichier projet, sur une clé par exemple"),
            ("ENREGISTRER SOUS…", 170.0, "Continuer dans un autre fichier ; celui-ci reste comme il est"),
            ("EXPORTER…", l, "Donner une copie : ton projet ouvert ne change pas"),
        ]
        .into_iter()
        .enumerate()
        {
            if dark_button(ui, Rect::from_min_size(pos2(x, y), vec2(w, 34.0)), egui::Id::unique(("projet_a", i)), t, true, 13.0).hint(aide).clicked() {
                self.bouton_projet(i);
                fermer = true;
            }
            x += w + 8.0;
        }
        y += 34.0 + GAP;
        p.rect_filled(bande(y, 1.0), 0.0, ua::RULE);
        y += 1.0 + GAP;
        cap(&p, bande(y, 15.0), "MES PROJETS", &lignes.len().to_string());
        y += 15.0 + GAP;
        ui.scope_builder(UiBuilder::new().max_rect(bande(y, lh)), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let vu = egui::ScrollArea::vertical().id_salt("projet_liste_a").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).max_height(lh).show(ui, |ui| {
                let (z, _) = ui.allocate_exact_size(vec2(ui.available_width(), voulu), Sense::hover());
                for (i, (l, ouvert)) in lignes.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(z.left(), z.top() + i as f32 * 42.0), vec2(z.width(), 40.0));
                    fermer |= self.ligne_a(ui, r, l, *ouvert);
                }
            });
            let piste = Rect::from_min_max(pos2(tout.right() + 4.0, vu.inner_rect.top()), pos2(tout.right() + 7.0, vu.inner_rect.bottom()));
            ua::scroll_mark(&ui.painter().with_clip_rect(piste.expand(1.0)), piste, vu.state.clamped_offset().y, vu.inner_rect.height(), voulu);
        });
        y += lh + GAP;
        p.rect_filled(bande(y, 1.0), 0.0, ua::RULE);
        y += 1.0 + GAP;
        if let Some(t) = &retour {
            if lien(ui, Align2::LEFT_CENTER, pos2(tout.left(), y + 10.0), "retour", t, "Le projet redevient comme quand tu l'as ouvert (une confirmation est demandée)") {
                self.projets.revenir = true;
                fermer = true;
            }
        }
        if lien(ui, Align2::RIGHT_CENTER, pos2(tout.right(), y + 10.0), "dossier", "Montrer le dossier ›", "Montrer le fichier du projet ouvert") {
            self.montrer_projet();
            fermer = true;
        }
        fermer
    }

    fn bouton_projet(&mut self, i: usize) {
        match i {
            0 => self.demander_nouveau(),
            1 => self.projets.choix = Some(Choix::Ouvrir),
            2 => self.projets.choix = Some(Choix::EnregistrerSous),
            _ => self.projets.choix = Some(Choix::Exporter),
        }
    }

    /// Une ligne du panneau. Vrai : le panneau se ferme.
    fn ligne_a(&mut self, ui: &mut egui::Ui, r: Rect, l: &Ligne, ouvert: bool) -> bool {
        let id = l.fichier.to_string_lossy().into_owned();
        let resp = ui.interact(r, egui::Id::unique(("projet_ligne", &id)), Sense::click());
        let zone = Rect::from_min_max(pos2(r.right() - 84.0, r.top()), r.max);
        let rr = (!ouvert).then(|| ui.interact(zone, egui::Id::unique(("projet_oter", &id)), Sense::click()));
        let dit = if ouvert { format!("{}, projet ouvert", l.nom) } else { format!("Ouvrir {}", l.nom) };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !ouvert, &dit));
        if let Some(rr) = &rr {
            rr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("RETIRER… {}", l.nom)));
        }
        let p = ui.painter().clone();
        if ouvert {
            p.rect_filled(r, 4.0, ua::RULE);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, ua::INK_S2), StrokeKind::Inside);
        } else if resp.contains_pointer() {
            p.rect_filled(r, 4.0, ua::RAISED);
        }
        let cy = r.center().y;
        let droite = r.right() - 10.0;
        let date = droite - 72.0 - 14.0 - 126.0;
        let contenu = date - 14.0 - 150.0;
        let (f, g) = (FontId::new(15.0, strong()), regular(13.0));
        p.text(pos2(r.left() + 12.0, cy), Align2::LEFT_CENTER, fit(&p, &l.nom, &f, contenu - 14.0 - r.left() - 12.0), f, LIT);
        p.text(pos2(contenu, cy), Align2::LEFT_CENTER, fit(&p, &resume(l.fiche.as_ref()), &g, 150.0), g.clone(), if l.fiche.is_some() { ua::SILVER_LOW } else { ua::AMBER });
        p.text(pos2(date, cy), Align2::LEFT_CENTER, quand(l.date), g, ua::SILVER_LOW);
        let mut fermer = false;
        match rr {
            None => {
                ouvert_tag(&p, droite, cy);
                resp.hint(format!("{} · c'est le projet ouvert", l.nom));
            }
            Some(rr) => {
                p.text(pos2(droite, cy), Align2::RIGHT_CENTER, "RETIRER…", caps(13.0), if rr.hovered() { hex(0xFFB4AE) } else { REMOVE_INK });
                if resp.hint(format!("{} · clic : ouvrir ce projet", l.nom)).clicked() {
                    self.lire_projet(l.fichier.clone());
                    fermer = true;
                }
                if rr.hint(format!("Retirer « {} » : son fichier part à la corbeille (une confirmation est demandée)", l.nom)).clicked() {
                    self.projets.retirer = Some(l.clone());
                    fermer = true;
                }
            }
        }
        fermer
    }

    // -----------------------------------------------------------------------
    // B : la page Projets
    // -----------------------------------------------------------------------
    pub(super) fn projets_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        self.ua_nav(ui, nav, actions, Menu::Pages);
        let rest = Rect::from_min_max(pos2(nav.right(), area.top()), area.max);
        let (marge, gap) = if rest.width() < 1282.0 || rest.height() < 730.0 { (10.0, 8.0) } else { (14.0, 12.0) };
        let body = rest.shrink(marge);
        let lw = (body.width() * 0.42).clamp(446.0, 640.0);
        let gauche = Rect::from_min_size(body.min, vec2(lw, body.height()));
        self.carte_ouvert(ui, gauche, actions);
        self.carte_liste(ui, Rect::from_min_max(pos2(gauche.right() + gap, body.top()), body.max));
    }

    fn carte_ouvert(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "PROJET OUVERT", "");
        let (x0, x1) = (r.left() + 14.0, r.right() - 14.0);
        let w = x1 - x0;
        let mut y = r.top() + HEAD - 2.0;
        let ew = largeur(&p, &self.etat_projet(true).2, &FontId::new(13.0, strong())) + 18.0;
        self.champ_nom(ui, Rect::from_min_size(pos2(x0, y), vec2(w - ew - 14.0, 40.0)), actions);
        let g = Rect::from_min_size(pos2(x1 - ew, y), vec2(ew, 40.0));
        self.etat_dessine(&p, g.left(), g.center().y, true, None);
        ui.interact(g, egui::Id::unique("projet_etat_b"), Sense::hover()).hint(self.etat_aide());
        y += 40.0 + 12.0;

        // Au pied : où est le fichier, et ce qu'on peut en faire.
        let demi = (w - 8.0) / 2.0;
        let bas = r.bottom() - 14.0;
        let deux = |ui: &mut egui::Ui, k: usize, l: usize, t: &str, aide: &str, on: bool| {
            let b = Rect::from_min_size(pos2(x0 + k as f32 * (demi + 8.0), bas - 34.0 - (1 - l) as f32 * 42.0), vec2(demi, 34.0));
            dark_button(ui, b, egui::Id::unique(("projet_b", t.split(' ').next().unwrap_or(t).to_string())), t, on, 13.0).hint(aide).clicked() && on
        };
        if deux(ui, 0, 0, "ENREGISTRER SOUS…", "Continuer dans un autre fichier ; celui-ci reste comme il est", true) {
            self.bouton_projet(2);
        }
        if deux(ui, 1, 0, "EXPORTER…", "Donner une copie : ton projet ouvert ne change pas", true) {
            self.bouton_projet(3);
        }
        if deux(ui, 0, 1, "MONTRER LE DOSSIER", "Montrer le fichier du projet ouvert", true) {
            self.montrer_projet();
        }
        let retour = self.texte_retour();
        // L'heure, si elle tient dans le bouton ; elle est toujours dans l'aide et dans la question posée.
        let t = retour.as_ref().map(|t| t.to_uppercase()).filter(|t| largeur(&p, t, &caps(13.0)) < demi - 16.0).unwrap_or("REVENIR À L'OUVERTURE…".into());
        let aide = retour.as_ref().map_or("L'état de l'ouverture n'a pas pu être gardé".to_string(), |t| format!("{} Le projet redevient comme à ce moment-là (une confirmation est demandée)", t.replace('…', ".")));
        if deux(ui, 1, 1, &t, &aide, retour.is_some()) {
            self.projets.revenir = true;
        }
        let yf = bas - 76.0 - 10.0 - 20.0;
        if let Some(o) = &self.rack.session.projet {
            let f = regular(14.0);
            let mut m = chemin_lisible(&o.fichier, dirs::document_dir().as_deref());
            // Trop long : on garde le début et la fin, le nom du fichier surtout.
            while m.len() > 3 && largeur(&p, &m.join(" › "), &f) > w {
                m.remove(if m[1] == "…" { 2 } else { 1 });
                if m[1] != "…" {
                    m.insert(1, "…".into());
                }
            }
            p.text(pos2(x0, yf + 10.0), Align2::LEFT_CENTER, fit(&p, &m.join(" › "), &f, w), f, ua::PALE);
            ui.interact(Rect::from_min_size(pos2(x0, yf), vec2(w, 20.0)), egui::Id::unique("projet_chemin"), Sense::hover()).hint(o.fichier.display().to_string());
        }
        self.carte_contenu(ui, Rect::from_min_max(pos2(x0, y), pos2(x1, yf - 10.0)));
    }

    /// Les racks et les scènes du projet ouvert, par leur nom ; un clic sur un rack l'ouvre.
    fn carte_contenu(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().with_clip_rect(r.expand(2.0));
        let c = self.rack.fiche_projet();
        let (nr, ns) = (self.rack.session.racks.len(), self.rack.session.snapshots.len());
        let z = contenu(r.height(), nr, ns);
        let col = (r.width() - 8.0) / 2.0;
        let titre = |y: f32, t: &str, n: usize, droite: String| {
            let a = p.text(pos2(r.left(), y + TITRE / 2.0 - 2.0), Align2::LEFT_CENTER, t, caps(13.0), ua::SOFT);
            p.text(pos2(a.right() + 8.0, a.center().y), Align2::LEFT_CENTER, n.to_string(), caps(13.0), ua::SOFT);
            p.text(pos2(r.right(), a.center().y), Align2::RIGHT_CENTER, droite, regular(13.0), ua::SOFT);
        };
        // Place de la case `i` ; la dernière dit combien il en reste.
        let case = |y: f32, h: f32, i: usize| Rect::from_min_size(pos2(r.left() + (i % 2) as f32 * (col + 8.0), y + (i / 2) as f32 * h), vec2(col, h - 4.0));
        let montrees = |n: usize, lignes: usize| if n > lignes * 2 { (lignes * 2).saturating_sub(1) } else { n };

        titre(r.top(), "RACKS", nr, compte(c.plugins, "plugin", "aucun"));
        let y = r.top() + TITRE;
        let vus = montrees(nr, z.rack.1);
        let mut va = None;
        for k in 0..vus {
            let cfg = &self.rack.session.racks[k];
            let n = self.rack.chains[k].plugins.len();
            let b = case(y, z.rack.0, k);
            let resp = ui.interact(b, egui::Id::unique(("projet_rack", self.rack.chains[k].id)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Rack {}", cfg.name)));
            rack_plate(&p, b, &cfg.name, rack_color(cfg.color), &if n == 0 { "vide".into() } else { compte(n, "plugin", "") }, resp.hovered());
            if resp.hint(format!("{} · clic : ouvrir ce rack", cfg.name)).clicked() {
                va = Some(k);
            }
        }
        let reste = |b: Rect, n: usize| p.text(pos2(b.left() + 15.0, b.center().y), Align2::LEFT_CENTER, format!("+ {n} autres"), FontId::new(14.0, strong()), ua::SOFT);
        if vus < nr {
            reste(case(y, z.rack.0, vus), nr - vus);
        }

        let y = y + z.rack.0 * z.rack.1 as f32 + ENTRE;
        titre(y, "SCÈNES", ns, if c.midi > 0 { format!("MIDI : {}", assignations(c.midi)) } else { String::new() });
        let y = y + TITRE;
        if ns == 0 {
            p.text(pos2(r.left(), y + 11.0), Align2::LEFT_CENTER, "Aucune scène dans ce projet", regular(14.0), ua::PALE);
        }
        let vues = montrees(ns, z.scene.1);
        for (i, s) in self.rack.session.snapshots.iter().take(vues).enumerate() {
            let b = case(y, z.scene.0, i);
            p.text(pos2(b.left() + 22.0, b.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), FontId::new(14.0, strong()), ua::SOFT);
            let f = FontId::new(14.0, strong());
            p.text(pos2(b.left() + 32.0, b.center().y), Align2::LEFT_CENTER, fit(&p, &s.name, &f, b.width() - 36.0), f, ua::INK_D);
        }
        if vues < ns {
            reste(case(y, z.scene.0, vues), ns - vues);
        }
        if let Some(k) = va {
            self.rack.set_current(k);
            self.view = View::Rack;
        }
    }

    fn carte_liste(&mut self, ui: &mut egui::Ui, r: Rect) {
        let lignes = self.mes_projets();
        let p = ui.painter().clone();
        ua::dark_panel(&p, r);
        panel_title(&p, r, "MES PROJETS", &lignes.len().to_string());
        let mut x = r.right() - 10.0;
        for (i, t, w, id, aide) in [
            (1, "OUVRIR UN FICHIER…", 176.0, "projet_b_ouvrir", "Ouvrir un fichier projet, sur une clé par exemple"),
            (0, "NOUVEAU…", 108.0, "projet_b_nouveau", "Un projet vide, ou une copie de celui-ci"),
        ] {
            let b = Rect::from_min_size(pos2(x - w, r.top() + 8.0), vec2(w, 30.0));
            if dark_button(ui, b, egui::Id::unique(id), t, true, 13.0).hint(aide).clicked() {
                self.bouton_projet(i);
            }
            x -= w + 8.0;
        }
        let zone = Rect::from_min_max(pos2(r.left() + 10.0, r.top() + HEAD), pos2(r.right() - 10.0, r.bottom() - 10.0));
        const PAS: f32 = 64.0;
        let haut = lignes.len() as f32 * PAS - 6.0;
        let seul = lignes.len() < 2;
        let out = ui.scope_builder(UiBuilder::new().max_rect(zone), |ui| {
            egui::ScrollArea::vertical().id_salt("projet_liste_b").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let (z, _) = ui.allocate_exact_size(vec2(ui.available_width(), haut), Sense::hover());
                for (i, (l, ouvert)) in lignes.iter().enumerate() {
                    self.ligne_b(ui, Rect::from_min_size(pos2(z.left(), z.top() + i as f32 * PAS), vec2(z.width(), PAS - 6.0)), l, *ouvert);
                }
            })
        });
        let track = Rect::from_min_max(pos2(r.right() - 7.0, zone.top()), pos2(r.right() - 3.0, zone.bottom()));
        ua::scroll_mark(&p, track, out.inner.state.clamped_offset().y, zone.height(), haut);
        if seul {
            let c = pos2(zone.center().x, zone.top() + haut + (zone.height() - haut) * 0.45);
            p.text(c, Align2::CENTER_CENTER, "Un projet par concert, par groupe, par stream", FontId::new(18.0, strong()), ua::INK_D);
            p.text(c + vec2(0.0, 26.0), Align2::CENTER_CENTER, "NOUVEAU… en crée un autre : il s'ajoute à cette liste.", regular(14.0), ua::PALE);
        }
    }

    fn ligne_b(&mut self, ui: &mut egui::Ui, r: Rect, l: &Ligne, ouvert: bool) {
        let p = ui.painter().clone();
        p.rect_filled(r, 5.0, ua::INK_S);
        p.rect_stroke(r, 5.0, if ouvert { Stroke::new(2.0, LIT) } else { Stroke::new(1.0, ua::EDGE) }, StrokeKind::Inside);
        let id = l.fichier.to_string_lossy().into_owned();
        let cy = r.center().y;
        // Fenêtre étroite : la date passe sous le nom.
        let large = r.width() >= 640.0;
        let (bo, br) = if large { (120.0, 110.0) } else { (92.0, 96.0) };
        let droite = r.right() - 10.0;
        let gauche = droite - bo - br - 8.0;
        let mut fin = gauche - 16.0;
        let g = regular(13.0);
        if large {
            fin -= 130.0;
            p.text(pos2(fin, cy), Align2::LEFT_CENTER, quand(l.date), g.clone(), ua::SILVER_LOW);
            fin -= 16.0;
        }
        let x = r.left() + 14.0;
        let f = FontId::new(17.0, strong());
        p.text(pos2(x, r.top() + 19.0), Align2::LEFT_CENTER, fit(&p, &l.nom, &f, fin - x), f, LIT);
        let sous = if large { resume(l.fiche.as_ref()) } else { format!("{} · {}", resume(l.fiche.as_ref()), quand(l.date)) };
        p.text(pos2(x, r.bottom() - 17.0), Align2::LEFT_CENTER, fit(&p, &sous, &g, fin - x), g, if l.fiche.is_some() { ua::SILVER_LOW } else { ua::AMBER });
        if ouvert {
            ouvert_tag(&p, droite, cy);
            return;
        }
        let a = Rect::from_min_size(pos2(gauche, cy - 16.0), vec2(bo, 32.0));
        let b = Rect::from_min_size(pos2(droite - br, cy - 16.0), vec2(br, 32.0));
        if dark_button(ui, a, egui::Id::unique(("projet_ouvrir", &id)), "OUVRIR", true, 13.0).hint(format!("Ouvrir « {} »", l.nom)).clicked() {
            self.lire_projet(l.fichier.clone());
        }
        if ua::button_ink(ui, b, egui::Id::unique(("projet_retirer", &id)), "RETIRER…", REMOVE_INK, 13.0)
            .hint(format!("Retirer « {} » : son fichier part à la corbeille (une confirmation est demandée)", l.nom))
            .clicked()
        {
            self.projets.retirer = Some(l.clone());
        }
    }

    // -----------------------------------------------------------------------
    // Fenêtres
    // -----------------------------------------------------------------------
    pub(super) fn projet_fenetres(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let sonne = self.sonne();
        let ouvert = self.rack.nom_projet().to_string();
        const COUPE: &str = "Le son s'arrête pendant le chargement des plugins, puis il repart.";

        if let Some(mut n) = self.projets.nouveau.take() {
            let permis = !n.nom.trim().is_empty();
            let rep = fenetre(ctx, "nouveau", "Nouveau projet", Oui("CRÉER", LIT, LIT_INK, 130.0), permis, |ui| {
                ui.label(RichText::new("NOM").font(caps(13.0)).color(ua::INK_D2));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                let id = egui::Id::unique("projet_nouveau_nom");
                let resp = champ(ui, r, &mut n.nom, id);
                if std::mem::take(&mut n.neuf) {
                    resp.request_focus();
                    let mut s = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    s.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n.nom.chars().count()))));
                    s.store(ui.ctx(), id);
                }
                ui.add_space(4.0);
                ui.label(RichText::new("DÉPART").font(caps(13.0)).color(ua::INK_D2));
                if depart(ui, "vide", !n.copie, "Vide", "8 racks sans entrée, aucune scène") {
                    n.copie = false;
                }
                if depart(ui, "copie", n.copie, "Copie du projet ouvert", &format!("Tout « {ouvert} », sous un autre nom")) {
                    n.copie = true;
                }
                if sonne && !n.copie {
                    phrase(ui, &format!("« {ouvert} » s'arrête de jouer. Il reste enregistré."), ua::AMBER);
                }
                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            });
            match rep {
                Some(true) => actions.push(Action::Projet(Geste::Nouveau { nom: n.nom.trim().to_string(), copie: n.copie })),
                Some(false) => {}
                None => self.projets.nouveau = Some(n),
            }
        }

        if let Some(lu) = self.projets.demande.take() {
            let titre = format!("Ouvrir « {} » ?", lu.fiche.nom);
            let ailleurs = lu.fiche.poste != self.rack.session.poste;
            let points = if ailleurs { bilan(&lu.fiche, &lu.session, &self.ici()) } else { Vec::new() };
            let panne = self.rack.projet_en_panne();
            let oui = if sonne { Oui("COUPER ET OUVRIR", ROUGE.0, ROUGE.1, 190.0) } else { Oui("OUVRIR", LIT, LIT_INK, 130.0) };
            let rep = fenetre(ctx, "ouvrir", &titre, oui, true, |ui| {
                if ailleurs {
                    phrase(ui, "Ce projet vient d'un autre ordinateur.", ua::PALE);
                    points.iter().for_each(|pt| point(ui, pt));
                    phrase(ui, "La carte son reste celle de cet ordinateur.", ua::PALE);
                }
                if sonne {
                    phrase(ui, COUPE, ua::PALE);
                }
                if panne {
                    phrase(ui, &format!("« {ouvert} » ne s'enregistre pas dans son fichier : une copie sera gardée dans tes projets."), ua::AMBER);
                } else if sonne {
                    phrase(ui, &format!("« {ouvert} » est déjà enregistré."), ua::PALE);
                }
                false
            });
            match rep {
                Some(true) => actions.push(Action::Projet(Geste::Ouvrir(lu))),
                Some(false) => {}
                None => self.projets.demande = Some(lu),
            }
        }

        if let Some(l) = self.projets.retirer.take() {
            let rep = fenetre(ctx, "retirer", &format!("Retirer « {} » ?", l.nom), Oui("RETIRER LE PROJET", ROUGE.0, ROUGE.1, 190.0), true, |ui| {
                phrase(ui, "Son fichier part à la corbeille : tu peux encore l'y reprendre.", ua::PALE);
                false
            });
            match rep {
                Some(true) => actions.push(Action::Projet(Geste::Retirer(l.fichier))),
                Some(false) => {}
                None => self.projets.retirer = Some(l),
            }
        }

        if self.projets.revenir {
            let Some(t) = self.rack.ouverture() else {
                self.projets.revenir = false;
                return;
            };
            let q = a_quand(t);
            let oui = if q.starts_with('à') { format!("REVENIR {}", q.to_uppercase()) } else { "REVENIR À L'OUVERTURE".into() };
            let rep = fenetre(ctx, "revenir", "Revenir à l'ouverture ?", Oui(&oui, ROUGE.0, ROUGE.1, 190.0), true, |ui| {
                phrase(ui, &format!("« {ouvert} » redevient comme {q}. Ce que tu as changé depuis sera perdu."), ua::PALE);
                if sonne {
                    phrase(ui, COUPE, ua::PALE);
                }
                false
            });
            if let Some(oui) = rep {
                self.projets.revenir = false;
                if oui {
                    actions.push(Action::Projet(Geste::Revenir));
                }
            }
        }
    }

    fn ici(&self) -> Ici<'_> {
        Ici {
            connus: self.classes.iter().chain(self.rack.all_plugins().map(|p| &p.entry)).collect(),
            analyse: self.scan_rx.is_some(),
            carte: Some(self.card_channels).filter(|c| c.1 > 0),
            windows: self.rack.micros.len(),
        }
    }
}

/// Même fichier, d'après son chemin (Windows et le Mac ne distinguent pas les majuscules).
fn meme(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{RackConfig, SlotConfig};
    use crate::vst::essai;

    /// Aux trois tailles, avec et sans bandeau : les racks et les scènes tiennent dans la carte ;
    /// huit racks et six scènes se lisent tous.
    #[test]
    fn the_open_project_shows_its_racks_and_scenes() {
        // Fenêtre 1200×640 avec le bandeau, puis de plus en plus grande.
        for place in [262.0f32, 322.0, 402.0, 602.0, 700.0] {
            for (racks, scenes) in [(1, 0), (8, 6), (8, 1), (16, 12), (32, 60), (2, 40)] {
                let c = contenu(place, racks, scenes);
                let pris = 2.0 * TITRE + ENTRE + c.rack.0 * c.rack.1 as f32 + c.scene.0 * c.scene.1 as f32;
                assert!(pris <= place + 0.5, "{place} {racks}/{scenes} : {c:?} prend {pris}");
                assert!(c.rack.0 >= 32.0 && c.rack.1 >= racks.div_ceil(2).min(4), "{place} {racks}/{scenes} : {c:?}");
                assert!(c.scene.0 >= 24.0 && c.scene.1 >= 1, "{place} {racks}/{scenes} : {c:?}");
                if racks <= 8 && scenes <= 6 {
                    assert!(c.rack.1 * 2 >= racks && c.scene.1 * 2 >= scenes, "{place} : tout se lit, {c:?}");
                }
            }
        }
    }

    #[test]
    fn counts_read_well() {
        let f = |racks, scenes| Fiche { racks, scenes, ..Default::default() };
        assert_eq!(resume(Some(&f(16, 4))), "16 racks · 4 scènes");
        assert_eq!(resume(Some(&f(1, 1))), "1 rack · 1 scène");
        assert_eq!(resume(Some(&f(8, 0))), "8 racks · aucune scène");
        assert_eq!(resume(None), "fichier illisible");
        let n = |v: &[&str]| enumere(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!((n(&["A"]), n(&["A", "B"]), n(&["A", "B", "C", "D"])), ("A".into(), "A et B".into(), "A, B, C et D".into()));
        assert_eq!(n(&["A", "B", "C", "D", "E"]), "A, B, C et 2 autres");
        let c = |v: &[usize]| canaux(&v.iter().copied().collect());
        assert_eq!((c(&[4]), c(&[4, 5]), c(&[4, 5, 6, 7]), c(&[2, 4, 5, 6, 7])), ("5".into(), "5 et 6".into(), "5 à 8".into(), "3 et 5 à 8".into()));
    }

    #[test]
    fn the_file_is_shown_like_a_path_to_follow() {
        let docs = Path::new("base").join("Documents");
        assert_eq!(chemin_lisible(&docs.join("Gaudio Rack Live").join("Concert.racklive"), Some(&docs)).join(" › "), "Documents › Gaudio Rack Live › Concert.racklive");
        assert_eq!(chemin_lisible(&Path::new("cle").join("Concert.racklive"), Some(&docs)).join(" › "), "cle › Concert.racklive");
    }

    /// Projet fait ailleurs : on dit ce qui manque ici, avant d'ouvrir.
    #[test]
    fn what_is_missing_here_is_told_before_opening() {
        let slot = |nom: &str, la: bool| {
            let mut e = essai::gain();
            e.path = PathBuf::new();
            e.name = nom.into();
            if !la {
                e.cid = "00000000000000000000000000000001".into();
            }
            SlotConfig { uid: 1, entry: e, bypass: false, comp: String::new(), ctrl: String::new(), mix: 1.0 }
        };
        let mut s = Session::default();
        let mut r: RackConfig = s.empty_rack();
        (r.in_l, r.in_r) = (0, 1);
        r.outs = vec![OutPair { l: 0, r: 1 }, OutPair { l: 4, r: 5 }, OutPair { l: 6, r: 7 }];
        r.slots = vec![slot("Gain", true), slot("Pro-G", false), slot("Saturn 2", false)];
        s.racks = vec![r];
        let f = Fiche { racks: 1, scenes: 12, midi: 6, ..Default::default() };
        let g = essai::gain();
        let ici = |analyse, carte| Ici { connus: vec![&g], analyse, carte, windows: 0 };
        let dit = |i: &Ici, s: &Session| bilan(&f, s, i).into_iter().map(|p| (p.bon, p.titre, p.detail)).collect::<Vec<_>>();
        let v = dit(&ici(false, Some((2, 4))), &s);
        assert_eq!(v[0], (true, "1 rack, 12 scènes, 6 assignations MIDI".into(), String::new()));
        assert_eq!(v[1].1, "1 plugin sur 3");
        assert_eq!(v[2], (false, "2 plugins absents ici".into(), "Pro-G et Saturn 2. Leur place et leurs réglages sont gardés : ils reviennent dès qu'ils sont installés.".into()));
        assert_eq!(v[3], (false, "Sorties 5 à 8 absentes de ta carte".into(), "Les racks qui y vont restent muets. Choisis-leur une autre sortie dans Routing.".into()));
        assert_eq!(v.len(), 4);
        // Carte jamais ouverte : on n'invente rien. Analyse en cours : ils peuvent encore venir.
        let v = dit(&ici(true, None), &s);
        assert_eq!((v.len(), v[2].1.as_str()), (3, "2 plugins pas encore trouvés"));
        s.racks[0].slots.truncate(1);
        s.racks[0].outs = vec![OutPair::micro(0)];
        s.racks[0].in_l = 3;
        s.racks[0].in_r = 3;
        let v = dit(&ici(false, Some((2, 4))), &s);
        assert_eq!(v.iter().map(|x| x.1.as_str()).collect::<Vec<_>>()[1..], ["1 plugin sur 1", "Entrée 4 absente de ta carte", "Sortie Windows absente ici"]);
        assert!(v[2].2.starts_with("Les racks qui l'écoutent restent muets."), "{}", v[2].2);
    }
}
