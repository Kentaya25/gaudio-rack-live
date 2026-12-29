//! Plusieurs racks : outils communs (durées, couleurs, canaux) et menu d'un rack.


use eframe::egui::{self, vec2, Rect, Color32, FontId, Frame, Margin, RichText, Sense, Stroke};

use super::{Action, App, View};
use crate::control::Target;
use crate::rack::{pair_label, Place, RACK_COLORS};
use crate::ui::theme::*;
use super::baie::regular;
use super::console::LIT_INK;
use super::ua::{self, Label};

pub(super) fn ms(samples: u32, sr: f32) -> String {
    format!("{:.1} ms", samples as f32 * 1000.0 / sr).replace('.', ",")
}

/// Raccourcit un texte pour qu'il tienne dans `max_w`.
pub(super) fn fit(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let mut shown = text.to_string();
    while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), TEXT).size().x > max_w {
        if shown.ends_with('…') {
            shown.pop();
        }
        shown.pop();
        shown = shown.trim_end().to_string();
        shown.push('…');
    }
    shown
}

impl App {
    pub(super) fn sample_rate(&self) -> f32 {
        self.rack.engine.running.as_ref().map(|n| n.sample_rate as f32).unwrap_or(48_000.0)
    }

    /// Nombre de canaux d'entrée et de sortie proposés dans les listes.
    pub(super) fn channel_counts(&self) -> (usize, usize) {
        let need_in = self.rack.session.racks.iter().filter(|r| r.has_input()).map(|r| r.in_l.max(r.in_r) + 1).max().unwrap_or(1);
        let need_out = self.rack.session.racks.iter().flat_map(|r| r.outs.iter().filter(|o| o.micro_place().is_none()).map(|o| o.l.max(o.r) + 1)).max().unwrap_or(2).next_multiple_of(2);
        match &self.rack.engine.running {
            Some(n) => {
                let i = if n.in_device.is_some() { n.in_channels as usize } else { need_in.max(2) };
                (i.max(1), (n.out_channels as usize).max(1))
            }
            None => (need_in.max(8).max(self.card_channels.0), need_out.max(8).max(self.card_channels.1)),
        }
    }

    /// Texte des branchements d'un rack : « Entrée 1 → 3-4 ».
    pub(super) fn route_text(&self, k: usize) -> String {
        let cfg = &self.rack.session.racks[k];
        let outs: Vec<String> = cfg.outs.iter().map(|o| self.rack.out_label(o)).collect();
        format!(
            "{} · {}",
            if cfg.has_input() { format!("Entrée {}", pair_label(cfg.in_l, cfg.in_r)) } else { "Sans entrée".to_string() },
            if outs.is_empty() { "aucune sortie".to_string() } else { format!("sortie {}", outs.join(", ")) }
        )
    }

    // -----------------------------------------------------------------------
    // Onglets
    // -----------------------------------------------------------------------
    /// Menu d'un rack (clic droit sur son onglet ou sa carte).
    pub(super) fn rack_menu(&mut self, ui: &mut egui::Ui, k: usize, actions: &mut Vec<Action>) {
        let cfg = self.rack.session.racks[k].face();
        let n = self.rack.chains.len();
        let id = self.rack.chains[k].id;
        if ui.button("Renommer").clicked() {
            // Le nom se tape sur place : au pied de sa tranche, ou dans l'en-tête de la page Rack.
            self.renaming_rack = Some((k, cfg.name.clone()));
            if self.view == View::Overview {
                self.rack.set_current(k);
            } else {
                actions.push(Action::SelectRack(k));
            }
            ui.close();
        }
        ui.menu_button("Couleur", |ui| {
            for c in 0..RACK_COLORS {
                // La place de la pastille, dessinée ensuite.
                let resp = ui.selectable_label(cfg.color == c, format!("        {}", RACK_COLOR_NAMES[c]));
                let dot = Rect::from_center_size(resp.rect.left_center() + vec2(20.0, 0.0), vec2(14.0, 14.0));
                ui.painter().rect_filled(dot, 3.0, rack_color(c));
                if resp.clicked() {
                    self.rack.set_rack_color(k, c);
                    ui.close();
                }
            }
        });
        if ui.button("Dupliquer (mêmes plugins et réglages)").clicked() {
            actions.push(Action::DuplicateRack(k));
            ui.close();
        }
        ui.separator();
        if ui.button(if cfg.on { "Bypass (le son passe, sans les plugins)" } else { "Rallumer" }).clicked() {
            actions.push(Action::RackOn(k, !cfg.on));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : bypass").clicked() {
            actions.push(Action::Learn(Target::RackOn(id)));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : muet").clicked() {
            actions.push(Action::Learn(Target::RackMute(id)));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : solo").clicked() {
            actions.push(Action::Learn(Target::RackSolo(id)));
            ui.close();
        }
        ui.separator();
        if ui.add_enabled(k > 0, egui::Button::new("Déplacer à gauche")).clicked() {
            actions.push(Action::MoveRack(k, k - 1));
            ui.close();
        }
        if ui.add_enabled(k + 1 < n, egui::Button::new("Déplacer à droite")).clicked() {
            actions.push(Action::MoveRack(k, k + 1));
            ui.close();
        }
        ui.separator();
        if ui.add_enabled(n > 1, egui::Button::new(RichText::new("Retirer le rack…").color(super::scenes::REMOVE_INK))).clicked() {
            self.confirm_remove_rack = Some(k);
            ui.close();
        }
    }

    pub(super) fn confirm_rack_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(k) = self.confirm_remove_rack else { return };
        if k >= self.rack.chains.len() {
            self.confirm_remove_rack = None;
            return;
        }
        let name = self.rack.session.racks[k].name.clone();
        let n = self.rack.chains[k].places().len();
        let texte = leaves_with(n, self.rack.midi_of_rack(k));
        match ua_confirm(ctx, "rack", &format!("Retirer « {name} » ?"), &texte, "RETIRER LE RACK") {
            Some(true) => actions.push(Action::RemoveRack(k)),
            Some(false) => self.confirm_remove_rack = None,
            None => {}
        }
    }

    /// Le signal de test remplace les entrées de tous les racks : pendant que l'audio tourne, on demande.
    pub(super) fn confirm_test_tone(&mut self, ctx: &egui::Context) {
        if !self.confirm_tone {
            return;
        }
        let ask = Ask { titre: "Lancer le signal de test ?", texte: "Un son continu à 440 Hz remplace les entrées, dans tous les racks à la fois. Tout le monde l'entendra.", oui: "LANCER LE TEST", lit: ua::AMBER };
        if let Some(yes) = ua_confirm_with(ctx, "tone", &ask) {
            self.confirm_tone = false;
            if yes {
                self.rack.engine.controls.test_tone.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// Arrêter l'audio fait taire tout ce qui passe par Rack Live : on demande.
    pub(super) fn confirm_audio_stop(&mut self, ctx: &egui::Context) {
        // Arrêté tout seul entre-temps : plus rien à demander.
        self.confirm_stop &= self.rack.engine.is_running();
        if !self.confirm_stop {
            return;
        }
        let ask = Ask { titre: "Arrêter l'audio ?", texte: "Plus rien ne sortira de Rack Live, et l'audio ne redémarrera pas tout seul, même au prochain lancement.", oui: "ARRÊTER L'AUDIO", lit: ua::RED };
        if let Some(yes) = ua_confirm_with(ctx, "stop", &ask) {
            self.confirm_stop = false;
            if yes {
                self.stop_audio();
            }
        }
    }

    /// Confirmation du retrait d'un plugin (clic droit › Retirer, ou bouton de la page Rack).
    pub(super) fn confirm_plugin_removal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some((rack_id, uid)) = self.confirm_remove else { return };
        let found = self.rack.rack_index(rack_id).and_then(|k| {
            let ch = &self.rack.chains[k];
            ch.places().into_iter().find(|p| ch.uid_at(*p) == uid).map(|p| (k, p))
        });
        let Some((k, place)) = found else {
            self.confirm_remove = None;
            return;
        };
        let ch = &self.rack.chains[k];
        let (name, texte, action) = match place {
            Place::Plugin(i) => (ch.plugins[i].entry.name.clone(), format!("Il ne traitera plus le son. {}+Z le remet, réglages compris.", super::CTRL), Action::Remove(k, i)),
            Place::Missing(j) => (ch.missing(j).entry.name.clone(), format!("Sa place et ses réglages ne seront plus gardés. {}+Z les remet.", super::CTRL), Action::RemoveMissing(k, uid)),
        };
        let rack = self.rack.session.racks[k].name.clone();
        match ua_confirm(ctx, "plugin", &format!("Retirer {name} de « {rack} » ?"), &texte, "RETIRER LE PLUGIN") {
            Some(true) => {
                actions.push(action);
                if self.unit_sel == Some(uid) {
                    self.unit_sel = None;
                }
            }
            Some(false) => self.confirm_remove = None,
            None => {}
        }
    }
}

/// Ce qui part avec un rack : ses plugins, ses commandes MIDI.
fn leaves_with(plugins: usize, midi: usize) -> String {
    let some = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(one.to_string()),
        _ => Some(format!("ses {n} {many}")),
    };
    let what: Vec<String> = [some(plugins, "son plugin", "plugins"), some(midi, "sa commande MIDI", "commandes MIDI")].into_iter().flatten().collect();
    if what.is_empty() {
        return "Le rack est vide : rien d'autre ne change.".into();
    }
    let t = what.join(" et ");
    let mut c = t.chars();
    let t: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    let many = what.len() > 1 || plugins + midi > 1;
    format!("{t} {} avec lui. {}+Z remet tout, réglages compris.", if many { "partent" } else { "part" }, super::CTRL)
}

#[cfg(test)]
mod tests {
    use super::leaves_with;

    #[test]
    fn removing_a_rack_says_what_leaves_with_it() {
        assert_eq!(leaves_with(0, 0), "Le rack est vide : rien d'autre ne change.");
        assert!(leaves_with(1, 0).starts_with("Son plugin part avec lui."));
        assert!(leaves_with(5, 0).starts_with("Ses 5 plugins partent avec lui."));
        assert!(leaves_with(5, 2).starts_with("Ses 5 plugins et ses 2 commandes MIDI partent avec lui."));
        assert!(leaves_with(0, 1).starts_with("Sa commande MIDI part avec lui."));
        assert!(leaves_with(1, 1).starts_with("Son plugin et sa commande MIDI partent avec lui."));
    }
}

/// Une question avant un geste sans retour : titre, phrase, et le bouton qui le fait.
pub(super) struct Ask<'a> {
    pub(super) titre: &'a str,
    pub(super) texte: &'a str,
    pub(super) oui: &'a str,
    /// Rouge : quelque chose disparaît ; blanc : quelque chose est remplacé.
    pub(super) lit: Color32,
}

/// Confirmation avant de retirer un rack ou un plugin : bouton rouge.
fn ua_confirm(ctx: &egui::Context, id: &str, titre: &str, texte: &str, oui: &str) -> Option<bool> {
    ua_confirm_with(ctx, id, &Ask { titre, texte, oui, lit: ua::RED })
}

/// Fenêtre de confirmation façon console : titre, phrase, le bouton du geste et Annuler.
/// `Some(true)` : confirmé ; `Some(false)` : annulé (Annuler, Échap ou clic à côté) ; `None` : encore ouverte.
pub(super) fn ua_confirm_with(ctx: &egui::Context, id: &str, ask: &Ask) -> Option<bool> {
    let button = vec2(150.0, 38.0);
    let cadre = Frame::NONE.fill(ua::TILE).stroke(Stroke::new(1.0, ua::EDGE)).corner_radius(8).inner_margin(Margin::same(22));
    let mut res = None;
    let rep = egui::Modal::new(egui::Id::unique(("ua_confirm", id))).frame(cadre).show(ctx, |ui| {
        ui.set_width(512.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new(ask.titre).font(FontId::new(22.0, strong())).color(ua::INK_D));
        ui.label(RichText::new(ask.texte).font(regular(17.0)).color(ua::PALE));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let w = ui.painter().layout_no_wrap(ask.oui.to_string(), ua::caps(14.0), Color32::WHITE).size().x + 44.0;
            let (a, _) = ui.allocate_exact_size(vec2(w.max(button.x), button.y), Sense::hover());
            let yes = ua::button(ui, a, egui::Id::unique(("ua_confirm_oui", id)), Label::Text(ask.oui), Some(ask.lit), ua::INK, true, 14.0);
            if yes.clicked() {
                res = Some(true);
            }
            let (b, _) = ui.allocate_exact_size(button, Sense::hover());
            let no = ua::button(ui, b, egui::Id::unique(("ua_confirm_non", id)), Label::Text("ANNULER"), None, LIT_INK, true, 14.0);
            if no.clicked() {
                res = Some(false);
            }
            // Au clavier : on arrive sur ANNULER, Tab passe à l'autre, Entrée ou Espace choisit.
            if !yes.has_focus() && !no.has_focus() {
                no.request_focus();
            }
            for b in [&yes, &no] {
                if b.has_focus() {
                    crate::ui::widgets::focus_ring(b);
                }
            }
        });
    });
    if res.is_none() && rep.should_close() {
        res = Some(false);
    }
    res
}
