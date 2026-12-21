//! Page Routage, partie « Micro Windows » : une sortie que Discord, OBS ou un jeu choisissent
//! comme un micro. Facultatif : tant qu'aucun n'est installé, Windows n'est pas modifié.

use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, vec2, FontId, Frame, Margin, RichText, Sense};

use super::{Action, App};
use crate::engine::MAX_MICROS;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint};
use gaudio_micro::installation::{self, Demande, Entree, EtatMicro};

/// État de cette partie de la page.
#[derive(Default)]
pub(super) struct EtatPage {
    formulaire: Option<Formulaire>,
    retirer: Option<String>,
    /// Demande en cours : Windows attend la réponse de l'utilisateur, ou l'installation travaille.
    travail: Option<(Demande, Receiver<Result<(), String>>)>,
}

struct Formulaire {
    entrees: Vec<Entree>,
    choix: usize,
    nom: String,
}

const NOM_PAR_DEFAUT: &str = "Gaudio Rack Live";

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
                self.rack.info(format!("Sortie Windows : {e}"));
                return;
            }
            (Demande::Installer { id, .. }, Ok(())) => {
                self.micro.formulaire = None;
                let Some((place, nom)) = self.rack.micros.iter().find(|m| m.info.id == *id).map(|m| (m.info.place, m.info.nom.clone())) else { return };
                // Nouveau micro : le rack affiché y va tout de suite (la case reste décochable).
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
                self.rack.info(format!("Démarrage audio impossible : {e:#}"));
                self.rack.schedule_restart();
            }
        }
    }

    pub(super) fn micros_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.label(RichText::new("Sortie Windows pour Discord, OBS, jeux").font(FontId::new(15.0, strong())).color(INK));
        ui.add_space(2.0);
        ui.label(
            RichText::new("Facultatif. Envoie un rack dans une entrée Windows : les applis la choisissent comme un micro et reçoivent le son traité. Les sorties de la carte ne changent pas.")
                .color(INK_DIM),
        );
        ui.add_space(8.0);
        let occupe = self.micro.travail.is_some();
        let marche = self.rack.engine.is_running();

        for m in &self.rack.micros {
            let i = &m.info;
            let vise = self.rack.session.racks.iter().any(|r| r.outs.iter().any(|o| o.micro_place() == Some(i.place)));
            let (couleur, allume, etat) = match i.etat {
                EtatMicro::Debranche => (LED_AMBER, true, "entrée débranchée ou désactivée dans Windows".to_string()),
                EtatMicro::Efface => (LED_RED, true, "effacé par une mise à jour de Windows ou du pilote".into()),
                EtatMicro::Ancien => (LED_AMBER, true, "à mettre à jour avec cette version de Rack Live".into()),
                EtatMicro::Pret => match &m.erreur {
                    Some(e) => (LED_RED, true, e.clone()),
                    None if !marche => (LED_GREEN, false, "audio arrêté".into()),
                    None if !vise => (LED_AMBER, true, "aucun rack n'y est envoyé : coche sa case dans le tableau".into()),
                    None if m.ecoute => (LED_GREEN, true, "en service, une appli l'écoute".into()),
                    None => (LED_GREEN, true, "prêt, aucune appli ne l'écoute".into()),
                },
            };
            Frame::NONE.fill(PANEL_BOTTOM).corner_radius(3).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_min_width(ui.available_width().min(760.0));
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 22.0), Sense::hover());
                    widgets::led(ui.painter(), r.center(), 4.5, couleur, allume);
                    ui.label(RichText::new(&i.nom).strong().color(INK));
                    if !i.carte.is_empty() {
                        ui.label(RichText::new(format!("({})", i.carte)).color(INK_FAINT));
                    }
                    ui.label(RichText::new(format!("· {etat}")).color(INK_DIM));
                });
                ui.horizontal(|ui| {
                    if let Some(l) = &m.lien {
                        let mut silence = l.secours_silence();
                        if ui
                            .checkbox(&mut silence, "Silence quand Rack Live est fermé")
                            .hint("Coché : les applis n'entendent rien sans Rack Live · décoché : elles entendent le micro brut, sans traitement")
                            .changed()
                        {
                            l.regler_secours(silence);
                        }
                        ui.add_space(10.0);
                    }
                    if occupe {
                        return;
                    }
                    let reparer = match i.etat {
                        EtatMicro::Efface => Some("Réparer"),
                        EtatMicro::Ancien => Some("Mettre à jour"),
                        _ => None,
                    };
                    if let Some(t) = reparer {
                        if widgets::hw_button(ui, t, Some(LAMP)).hint("Windows demande ton accord, puis son audio se coupe environ une seconde").clicked() {
                            actions.push(Action::Micro(Demande::Installer { id: i.id.clone(), nom: None }));
                        }
                    }
                    if self.micro.retirer.as_deref() == Some(&i.id) {
                        ui.label(RichText::new("Rendre l'entrée à Windows ? Son audio se coupe environ une seconde.").color(INK));
                        if widgets::hw_button(ui, "Retirer", Some(LED_RED)).clicked() {
                            actions.push(Action::Micro(Demande::Retirer { id: i.id.clone() }));
                        }
                        if widgets::hw_button(ui, "Annuler", None).clicked() {
                            self.micro.retirer = None;
                        }
                    } else if widgets::hw_button(ui, "Retirer…", None).hint("Rend l'entrée à Windows comme avant").clicked() {
                        self.micro.retirer = Some(i.id.clone());
                    }
                });
            });
            ui.add_space(6.0);
        }

        if let Some((d, _)) = &self.micro.travail {
            let quoi = if matches!(d, Demande::Installer { .. }) { "Installation" } else { "Retrait" };
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("{quoi} en cours : réponds Oui à la demande de Windows.")).color(INK));
            });
            return;
        }
        if self.micro.formulaire.is_some() {
            self.formulaire_micro(ui, actions);
            return;
        }
        let plein = self.rack.micros.len() >= MAX_MICROS;
        if plein {
            ui.label(RichText::new(format!("{MAX_MICROS} sorties Windows au maximum.")).color(INK_FAINT));
        } else if widgets::hw_button(ui, "+ Sortie Windows", None).hint("Choisir l'entrée Windows qui portera le son traité").clicked() {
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
    }

    fn formulaire_micro(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let ecoutee = self.entree_ecoutee().map(str::to_string);
        let Some(f) = &mut self.micro.formulaire else { return };
        let mut fermer = false;
        Frame::NONE.fill(PANEL_BOTTOM).corner_radius(3).inner_margin(Margin::same(14)).show(ui, |ui| {
            if f.entrees.is_empty() {
                ui.label(RichText::new("Windows n'a aucune entrée libre. Branche un micro ou une carte son, puis réessaie.").color(INK));
                if widgets::hw_button(ui, "Fermer", None).clicked() {
                    fermer = true;
                }
                return;
            }
            let titre = |e: &Entree| if e.carte.is_empty() || e.nom.contains(&e.carte) { e.nom.clone() } else { format!("{} ({})", e.nom, e.carte) };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Entrée Windows à utiliser").color(INK_DIM));
                egui::ComboBox::from_id_salt("micro_entree").selected_text(titre(&f.entrees[f.choix])).width(380.0).show_ui(ui, |ui| {
                    for (i, e) in f.entrees.iter().enumerate() {
                        ui.selectable_value(&mut f.choix, i, titre(e));
                    }
                });
            });
            let e = &f.entrees[f.choix];
            let garde_son_nom = ecoutee.as_deref() == Some(&e.id);
            if garde_son_nom {
                ui.label(RichText::new("C'est le micro que Rack Live écoute : il garde son nom, et les applis y entendront le son traité.").color(INK));
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Nom dans les applis").color(INK_DIM));
                    ui.add(egui::TextEdit::singleline(&mut f.nom).desired_width(240.0).char_limit(48));
                });
                ui.label(RichText::new("Choisis une entrée dont tu ne te sers pas dans Windows : ce qui y est branché ne sera plus entendu par les applis.").color(INK_DIM));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Windows va demander ton accord, puis son audio se coupe environ une seconde. Ne le fais pas pendant un direct.").color(LED_AMBER));
            ui.label(RichText::new("Dans Discord, coupe ensuite la suppression de bruit : elle abîmerait le son déjà traité.").color(INK_DIM));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if widgets::hw_button(ui, "Installer", Some(LED_GREEN)).clicked() {
                    let nom = Some(installation::nom_propre(&f.nom)).filter(|n| !garde_son_nom && !n.is_empty());
                    actions.push(Action::Micro(Demande::Installer { id: e.id.clone(), nom }));
                }
                if widgets::hw_button(ui, "Annuler", None).clicked() {
                    fermer = true;
                }
            });
        });
        if fermer {
            self.micro.formulaire = None;
        }
    }
}
