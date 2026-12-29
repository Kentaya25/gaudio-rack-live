//! Sortie Windows : une sortie que Discord, OBS ou un jeu choisissent comme un micro.
//! Facultatif : tant qu'aucune n'est installée, Windows n'est pas modifié.
//! Le panneau est en bas de la page Routing ; installer et retirer passent par une fenêtre.

use crate::rack::Cure;
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke};

use super::baie::{dark_button, regular, SEC_INK};
use super::console::LIT_INK;
use super::racks::fit;
use super::routage::{tick_box, SOFT};
use super::ua::{self, caps, Label};
use super::{Action, App};
use crate::engine::MAX_MICROS;
use crate::ui::theme::strong;
use crate::ui::widgets::Hint;
use gaudio_micro::installation::{self, Demande, Entree, EtatMicro};

/// État de cette partie de la page.
#[derive(Default)]
pub(super) struct EtatPage {
    formulaire: Option<Formulaire>,
    /// Retrait à confirmer : l'identifiant de la sortie, ou vide pour choisir parmi plusieurs.
    retirer: Option<String>,
    /// Demande en cours : Windows attend la réponse de l'utilisateur, ou l'installation travaille.
    travail: Option<(Demande, Receiver<Result<(), String>>)>,
}

struct Formulaire {
    entrees: Vec<Entree>,
    choix: usize,
    nom: String,
}

/// Hauteur d'une sortie installée dans le panneau.
pub(super) const LIGNE: f32 = 28.0;

/// Place des sorties en plus de la première.
pub(super) fn n_extra(n: usize) -> f32 {
    n.saturating_sub(1) as f32 * LIGNE
}

const NOM_PAR_DEFAUT: &str = "Gaudio Rack Live";

/// Bouton d'une fenêtre, posé dans le flux.
fn bouton(ui: &mut egui::Ui, id: &str, texte: &str, allume: Option<Color32>, encre: Color32, w: f32) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
    ua::button(ui, r, egui::Id::unique(("micro_btn", id)), Label::Text(texte), allume, encre, true, 13.0)
}

impl App {
    /// Identifiant de l'entrée Windows que Rack Live écoute lui-même (jamais en ASIO).
    fn entree_ecoutee(&self) -> Option<&str> {
        self.rack.engine.running.as_ref().and_then(|n| n.in_endpoint.as_deref())
    }

    pub(super) fn lancer_micro(&mut self, d: Demande) {
        if self.micro.travail.is_some() {
            return;
        }
        if let Demande::Retirer { id } = &d {
            self.rack.liberer_micro(id);
        }
        let (tx, rx) = channel();
        let (d2, ctx) = (d.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(installation::demander(&d2));
            ctx.request_repaint();
        });
        self.micro.travail = Some((d, rx));
        self.micro.retirer = None;
    }

    /// Fin d'une installation ou d'un retrait : relit l'état et rebranche le son.
    pub(super) fn suivre_micro(&mut self) {
        let Some((d, rx)) = &self.micro.travail else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("l'installation s'est interrompue".into()),
        };
        let d = d.clone();
        self.micro.travail = None;
        let connus: Vec<usize> = self.rack.micros.iter().map(|m| m.info.place).collect();
        self.rack.relire_micros();
        match (&d, r) {
            (_, Err(e)) => {
                self.rack.fail_at(Cure::Outputs, format!("Sortie Windows : {e}"));
                return;
            }
            (Demande::Installer { id, .. }, Ok(())) => {
                self.micro.formulaire = None;
                let Some((place, nom)) = self.rack.micros.iter().find(|m| m.info.id == *id).map(|m| (m.info.place, m.info.nom.clone())) else { return };
                // Nouvelle sortie : le rack affiché y va tout de suite (la case reste décochable).
                if !connus.contains(&place) {
                    let k = self.rack.cur();
                    self.rack.send_rack_to_micro(k, place);
                }
                self.rack.info(format!("Sortie Windows prête : choisis « {nom} » comme micro dans Discord, OBS ou ton jeu"));
            }
            (_, Ok(())) => self.rack.info("Sortie Windows retirée : l'entrée est revenue à son état d'origine"),
        }
        // Le son de Windows vient de redémarrer : hors ASIO, nos flux sont à rouvrir.
        let asio = self.rack.session.audio.host.eq_ignore_ascii_case("asio");
        if !asio && self.rack.engine.is_running() {
            if let Err(e) = self.rack.start_audio() {
                self.rack.fail_at(Cure::Audio, format!("Démarrage audio impossible : {}", crate::engine::plain(&e)));
                self.rack.schedule_restart();
            }
        }
    }

    /// Ouvre la fenêtre d'installation, avec une entrée et un nom déjà proposés.
    fn ouvrir_formulaire(&mut self) {
        let pris: Vec<&str> = self.rack.micros.iter().map(|m| m.info.id.as_str()).collect();
        let entrees: Vec<Entree> = installation::entrees().into_iter().filter(|e| !pris.contains(&e.id.as_str())).collect();
        let nom = (1..)
            .map(|n| if n == 1 { NOM_PAR_DEFAUT.to_string() } else { format!("{NOM_PAR_DEFAUT} {n}") })
            .find(|n| self.rack.micros.iter().all(|m| m.info.nom != *n))
            .unwrap_or_default();
        // Entrée proposée : la dernière de la carte, la plus souvent libre (jamais celle que Rack Live écoute, sauf si elle est seule).
        let ecoutee = self.entree_ecoutee().map(str::to_string);
        let choix = entrees.iter().rposition(|e| Some(&e.id) != ecoutee.as_ref()).unwrap_or(0);
        self.micro.formulaire = Some(Formulaire { entrees, choix, nom });
    }

    /// Panneau « Sortie Windows », en bas de la page Routing : le titre et ses boutons, puis une ligne
    /// par sortie installée.
    pub(super) fn micro_panel(&mut self, ui: &mut egui::Ui, r: Rect, actions: &mut Vec<Action>) {
        let p = ui.painter().with_clip_rect(r);
        ua::dark_panel(&p, r);
        let bas = r.height() < 110.0 + n_extra(self.rack.micros.len());
        let inner = r.shrink2(vec2(14.0, if bas { 10.0 } else { 14.0 }));
        let occupe = self.micro.travail.is_some();
        let marche = self.rack.engine.is_running();
        let n = self.rack.micros.len();
        let tete = Rect::from_min_size(inner.min, vec2(inner.width(), 30.0));
        let titre = "Sortie Windows pour Discord, OBS, jeux";
        let phrase = "Envoie un rack dans une entrée Windows : les applis la choisissent comme un micro.";
        if let Some((d, _)) = &self.micro.travail {
            // Windows attend une réponse : la consigne prend toute la ligne.
            let quoi = if matches!(d, Demande::Installer { .. }) { "Installation" } else { "Retrait" };
            let sp = Rect::from_center_size(pos2(tete.left() + 10.0, tete.center().y), vec2(18.0, 18.0));
            ui.put(sp, egui::Spinner::new().size(16.0).color(ua::AMBER));
            let f = FontId::new(16.0, strong());
            let t = format!("{quoi} en cours : réponds Oui à la demande de Windows");
            p.text(pos2(sp.right() + 8.0, tete.center().y), Align2::LEFT_CENTER, fit(&p, &t, &f, tete.right() - sp.right() - 8.0), f, ua::AMBER);
        } else {
            let rm = Rect::from_min_max(pos2(tete.right() - 96.0, tete.top()), tete.max);
            let add = Rect::from_min_max(pos2(rm.left() - 8.0 - 164.0, tete.top()), pos2(rm.left() - 8.0, tete.bottom()));
            let f = FontId::new(17.0, strong());
            p.text(tete.left_center(), Align2::LEFT_CENTER, fit(&p, titre, &f, add.left() - 12.0 - tete.left()), f, ua::INK_D);
            ui.interact(Rect::from_min_max(tete.min, pos2(add.left() - 12.0, tete.bottom())), egui::Id::unique("micro_titre"), Sense::hover()).hint(phrase);
            let plein = n >= MAX_MICROS;
            let aresp = dark_button(ui, add, egui::Id::unique("micro_add"), "+ SORTIE WINDOWS", !plein, 13.0);
            if plein {
                aresp.hint(format!("{MAX_MICROS} sorties Windows au maximum"));
            } else if aresp.hint("Choisir l'entrée Windows qui portera le son traité").clicked() {
                self.ouvrir_formulaire();
            }
            let rresp = dark_button(ui, rm, egui::Id::unique("micro_rm"), "RETIRER…", n > 0, 13.0);
            if rresp.hint(if n > 0 { "Rendre l'entrée à Windows comme avant" } else { "Aucune sortie Windows à retirer" }).clicked() && n > 0 {
                self.micro.retirer = Some(if n == 1 { self.rack.micros[0].info.id.clone() } else { String::new() });
            }
        }
        let mut y = tete.bottom() + if bas { 9.0 } else { 6.0 };
        // La phrase d'explication, s'il reste la place (sinon elle est au survol du titre).
        if y + 24.0 + n as f32 * LIGNE <= inner.bottom() + 4.0 {
            let f = regular(14.0);
            p.text(pos2(inner.left(), y + 10.0), Align2::LEFT_CENTER, fit(&p, phrase, &f, inner.width()), f, SOFT);
            y += 28.0;
        }

        for i in 0..n {
            let m = &self.rack.micros[i];
            let info = &m.info;
            let vise = self.rack.session.racks.iter().any(|r| r.outs.iter().any(|o| o.micro_place() == Some(info.place)));
            let (couleur, allume, court, etat) = match info.etat {
                EtatMicro::Debranche => (ua::AMBER, true, "débranchée", "entrée débranchée ou désactivée dans Windows".to_string()),
                EtatMicro::Efface => (ua::RED, true, "effacée par Windows", "effacée par une mise à jour de Windows ou du pilote".into()),
                EtatMicro::Ancien => (ua::AMBER, true, "à mettre à jour", "à mettre à jour avec cette version de Rack Live".into()),
                EtatMicro::Pret => match &m.erreur {
                    Some(e) => (ua::RED, true, "en panne", e.clone()),
                    None if !marche => (ua::GREEN, false, "audio arrêté", "audio arrêté".into()),
                    None if !vise => (ua::AMBER, true, "aucun rack n'y va", "aucun rack n'y est envoyé : branche-en un dans le routing".into()),
                    None if m.ecoute => (ua::GREEN, true, "en service", "en service, une appli l'écoute".into()),
                    None => (ua::GREEN, true, "prête", "prête, aucune appli ne l'écoute".into()),
                },
            };
            let (place, id, nom, carte) = (info.place, info.id.clone(), info.nom.clone(), info.carte.clone());
            let reparer = match info.etat {
                EtatMicro::Efface => Some("RÉPARER"),
                EtatMicro::Ancien => Some("METTRE À JOUR"),
                _ => None,
            };
            let silence = m.lien.as_ref().map(|l| l.secours_silence());

            let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 20.0));
            let cy = row.center().y;
            ua::led(&p, pos2(row.left() + 5.0, cy), 5.0, couleur, allume);
            let mut droite = row.right();
            // Réparer, mettre à jour : au bout de la ligne.
            if let (Some(t), false) = (reparer, occupe) {
                let br = Rect::from_min_max(pos2(droite - 136.0, cy - 12.0), pos2(droite, cy + 12.0));
                if ua::button(ui, br, egui::Id::unique(("micro_fix", place)), Label::Text(t), Some(ua::AMBER), ua::AMBER_INK, true, 13.0)
                    .hint("Windows demande ton accord, puis son audio se coupe environ une seconde")
                    .clicked()
                {
                    actions.push(Action::Micro(Demande::Installer { id: id.clone(), nom: None }));
                }
                droite = br.left() - 10.0;
            }
            let case_texte = "Silence quand Rack Live est fermé";
            let case = |ui: &mut egui::Ui, at: Rect| -> bool {
                let resp = ui.interact(at, egui::Id::unique(("micro_silence", place)), Sense::click());
                let b = Rect::from_min_size(pos2(at.left(), at.center().y - 7.0), vec2(14.0, 14.0));
                tick_box(&p, b, silence.unwrap_or(false), resp.hovered());
                let f = regular(13.0);
                p.text(pos2(b.right() + 8.0, at.center().y), Align2::LEFT_CENTER, fit(&p, case_texte, &f, at.width() - 22.0), f, ua::PALE);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, silence.unwrap_or(false), case_texte));
                resp.hint("Coché : les applis n'entendent rien sans Rack Live · décoché : elles entendent le micro brut, sans traitement").clicked()
            };
            let mut basculer = false;
            if silence.is_some() {
                let cw = 22.0 + p.layout_no_wrap(case_texte.to_string(), regular(13.0), Color32::WHITE).size().x;
                let at = Rect::from_min_max(pos2(droite - cw, cy - 10.0), pos2(droite, cy + 10.0));
                basculer = case(ui, at);
                droite = at.left() - 16.0;
            }
            let nf = FontId::new(14.0, strong());
            let x = row.left() + 18.0;
            let nr = p.text(pos2(x, cy), Align2::LEFT_CENTER, fit(&p, &nom, &nf, (droite - x).max(40.0)), nf, ua::INK_D);
            // Son état en mots, puis la carte s'il reste la place.
            let f = regular(13.0);
            let encre = if couleur == ua::RED { ua::RED_INK } else if couleur == ua::AMBER { ua::AMBER } else { ua::SOFT };
            let mut fin = nr.right() + 10.0;
            if fin < droite {
                fin = p.text(pos2(fin, cy), Align2::LEFT_CENTER, fit(&p, court, &f, droite - fin), f.clone(), encre).right() + 10.0;
            }
            if !carte.is_empty() && droite - fin > 60.0 {
                p.text(pos2(fin, cy), Align2::LEFT_CENTER, fit(&p, &carte, &f, droite - fin), f, SEC_INK);
            }
            ui.interact(Rect::from_min_max(row.min, pos2(droite, row.bottom())), egui::Id::unique(("micro_row", place)), Sense::hover()).hint(format!("{nom} : {etat}"));
            y += LIGNE;
            if basculer {
                if let (Some(l), Some(s)) = (&self.rack.micros[i].lien, silence) {
                    l.regler_secours(!s);
                }
            }
        }
    }

    /// Fenêtres d'installation et de retrait d'une sortie Windows.
    pub(super) fn micro_dialogs(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let cadre = Frame::NONE.fill(ua::TILE).stroke(Stroke::new(1.0, ua::EDGE)).corner_radius(8).inner_margin(Margin::same(22));
        if self.micro.formulaire.is_some() {
            let ecoutee = self.entree_ecoutee().map(str::to_string);
            let mut fermer = false;
            let mut installer: Option<Demande> = None;
            let rep = egui::Modal::new(egui::Id::unique("micro_formulaire")).frame(cadre).show(ctx, |ui| {
                let Some(f) = &mut self.micro.formulaire else { return };
                ui.set_width(540.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(RichText::new("Nouvelle sortie Windows").font(FontId::new(20.0, strong())).color(ua::INK_D));
                ui.add_space(4.0);
                if f.entrees.is_empty() {
                    ui.label(RichText::new("Windows n'a aucune entrée libre. Branche un micro ou une carte son, puis réessaie.").font(regular(14.0)).color(SOFT));
                    ui.add_space(8.0);
                    if bouton(ui, "fermer", "FERMER", None, LIT_INK, 130.0).clicked() {
                        fermer = true;
                    }
                    return;
                }
                let titre = |e: &Entree| if e.carte.is_empty() || e.nom.contains(&e.carte) { e.nom.clone() } else { format!("{} ({})", e.nom, e.carte) };
                ui.label(RichText::new("ENTRÉE WINDOWS À UTILISER").font(caps(13.0)).color(SEC_INK));
                egui::ComboBox::from_id_salt("micro_entree").selected_text(titre(&f.entrees[f.choix])).width(540.0).show_ui(ui, |ui| {
                    for (i, e) in f.entrees.iter().enumerate() {
                        ui.selectable_value(&mut f.choix, i, titre(e));
                    }
                });
                let e = &f.entrees[f.choix];
                let garde_son_nom = ecoutee.as_deref() == Some(&e.id);
                if garde_son_nom {
                    ui.label(RichText::new("C'est le micro que Rack Live écoute : il garde son nom, et les applis y entendront le son traité.").font(regular(14.0)).color(SOFT));
                } else {
                    ui.add_space(4.0);
                    ui.label(RichText::new("NOM DANS LES APPLIS").font(caps(13.0)).color(SEC_INK));
                    ui.add(egui::TextEdit::singleline(&mut f.nom).desired_width(300.0).char_limit(48).font(FontId::new(15.0, strong())));
                    ui.label(RichText::new("Choisis une entrée dont tu ne te sers pas dans Windows : ce qui y est branché ne sera plus entendu par les applis.").font(regular(13.0)).color(SOFT));
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Windows va demander ton accord, puis son audio se coupe environ une seconde. Ne le fais pas pendant un direct.").font(regular(13.0)).color(ua::AMBER));
                ui.label(RichText::new("Dans Discord, coupe ensuite la suppression de bruit : elle abîmerait le son déjà traité.").font(regular(13.0)).color(SOFT));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if bouton(ui, "installer", "INSTALLER", Some(ua::GREEN), ua::GO_INK, 150.0).clicked() {
                        let nom = Some(installation::nom_propre(&f.nom)).filter(|n| !garde_son_nom && !n.is_empty());
                        installer = Some(Demande::Installer { id: e.id.clone(), nom });
                    }
                    if bouton(ui, "annuler", "ANNULER", None, LIT_INK, 130.0).clicked() {
                        fermer = true;
                    }
                });
            });
            if let Some(d) = installer {
                actions.push(Action::Micro(d));
            } else if fermer || rep.should_close() {
                self.micro.formulaire = None;
            }
        }

        if let Some(id) = self.micro.retirer.clone() {
            let cibles: Vec<(String, String)> = self
                .rack
                .micros
                .iter()
                .filter(|m| id.is_empty() || m.info.id == id)
                .map(|m| (m.info.id.clone(), m.info.nom.clone()))
                .collect();
            let mut fermer = cibles.is_empty();
            let mut retirer: Option<String> = None;
            let rep = egui::Modal::new(egui::Id::unique("micro_retirer")).frame(cadre).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(RichText::new("Retirer une sortie Windows").font(FontId::new(20.0, strong())).color(ua::INK_D));
                ui.label(RichText::new("L'entrée revient à Windows comme avant. Windows demande ton accord, puis son audio se coupe environ une seconde.").font(regular(14.0)).color(SOFT));
                ui.add_space(6.0);
                for (cid, nom) in &cibles {
                    ui.horizontal(|ui| {
                        let (nr, _) = ui.allocate_exact_size(vec2(300.0, 34.0), Sense::hover());
                        let f = FontId::new(15.0, strong());
                        ui.painter().text(nr.left_center(), Align2::LEFT_CENTER, fit(ui.painter(), nom, &f, 290.0), f, ua::INK_D);
                        if bouton(ui, cid, "RETIRER", Some(ua::RED), ua::INK, 140.0).clicked() {
                            retirer = Some(cid.clone());
                        }
                    });
                }
                ui.add_space(4.0);
                let non = bouton(ui, "retirer_annuler", "ANNULER", None, LIT_INK, 130.0);
                // Au clavier, on arrive sur ANNULER.
                if ui.memory(|m| m.focused()).is_none() {
                    non.request_focus();
                }
                if non.clicked() {
                    fermer = true;
                }
            });
            if let Some(cid) = retirer {
                actions.push(Action::Micro(Demande::Retirer { id: cid }));
            } else if fermer || rep.should_close() {
                self.micro.retirer = None;
            }
        }
    }
}
