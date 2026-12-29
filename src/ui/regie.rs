//! Familles de plugins, touches des pages (F1 à F7, Ctrl+Z) et menu d'un plugin.

use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText};

use super::{Action, App, View};
use crate::control::Target;
use crate::rack::Gain;
use crate::session::TEXT_SIZES;
use crate::ui::widgets::Hint;

// ---------------------------------------------------------------------------
// Familles de plugins
// ---------------------------------------------------------------------------

/// Famille d'un plugin d'après ses catégories VST3 (et son nom en dernier recours) :
/// code court pour l'étiquette, puis libellé.
pub(super) fn family(sub: &str, name: &str) -> (&'static str, &'static str) {
    let s = sub.to_lowercase();
    let n = name.to_lowercase();
    let has = |k: &str| s.contains(k);
    if has("instrument") || has("synth") || has("sampler") || has("drum") {
        ("INS", "Instruments")
    } else if has("pitch") {
        ("VOX", "Voix et hauteur")
    } else if has("reverb") {
        ("REV", "Réverbes")
    } else if has("delay") {
        ("DLY", "Délais")
    } else if has("eq") {
        ("EQ", "Égaliseurs")
    } else if has("dynamics") {
        ("DYN", "Dynamique")
    } else if has("distortion") {
        ("SAT", "Saturation")
    } else if has("modulation") {
        ("MOD", "Modulation")
    } else if has("filter") {
        ("FLT", "Filtres")
    } else if has("restoration") {
        ("RES", "Restauration")
    } else if has("spatial") || has("surround") {
        ("SPA", "Espace")
    } else if has("analyzer") {
        ("ANA", "Analyse")
    } else if n.contains("verb") || n.contains("raum") {
        ("REV", "Réverbes")
    } else if n.contains("delay") || n.contains("echo") {
        ("DLY", "Délais")
    } else if n.contains("comp") || n.contains("limit") || n.contains("gate") || n.contains("de-ess") || n.contains("deess") {
        ("DYN", "Dynamique")
    } else if n.contains("eq") || n.contains("-q") {
        ("EQ", "Égaliseurs")
    } else if has("tools") || has("mastering") || has("generator") || has("network") {
        ("UTL", "Utilitaires")
    } else {
        ("FX", "Autres effets")
    }
}

const FAMILY_ORDER: [&str; 15] = ["EQ", "DYN", "REV", "DLY", "MOD", "VOX", "SAT", "FLT", "SPA", "RES", "ANA", "UTL", "INS", "FX", ""];

pub(super) fn family_rank(code: &str) -> usize {
    FAMILY_ORDER.iter().position(|c| *c == code).unwrap_or(FAMILY_ORDER.len())
}

// ---------------------------------------------------------------------------
// Petits dessins
// ---------------------------------------------------------------------------

impl App {
    // -----------------------------------------------------------------------
    // Barre du haut
    // -----------------------------------------------------------------------
    /// F1 à F7 : les pages. Ctrl+S enregistre, Suppr retire le plugin choisi. Ctrl+Z annule, Ctrl+Y (ou Ctrl+Maj+Z) rétablit, sauf dans un champ de
    /// texte, qui a son propre Ctrl+Z, et derrière une fenêtre ouverte.
    pub(super) fn set_text_size(&mut self, i: usize, win: egui::Vec2) {
        if !fits(TEXT_SIZES[i], win) {
            self.rack.status("Pas la place dans cette fenêtre : agrandis-la d'abord");
        } else if self.rack.session.text_size != i {
            self.rack.session.text_size = i;
            self.rack.status(format!("Taille du texte : {} %", (TEXT_SIZES[i] * 100.0).round()));
            self.rack.mark_dirty();
        }
    }

    pub(super) fn page_keys(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !ctx.text_edit_focused() && ctx.memory(|m| m.top_modal_layer()).is_none() && !egui::Popup::is_any_open(ctx) {
            use egui::{Key, Modifiers};
            let (undo, redo) = ctx.input_mut(|i| {
                let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y);
                (i.consume_key(Modifiers::COMMAND, Key::Z), redo)
            });
            if undo || redo {
                actions.push(Action::Step(undo));
            }
            // Suppr : retirer le plugin choisi, après la même question que le bouton.
            let pages = matches!(self.view, View::Overview | View::Rack);
            if let Some((k, _)) = self.unit_sel.filter(|_| pages && !self.learn_all && self.learning.is_none()).and_then(|u| self.rack.locate(u)) {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
                    self.confirm_remove = self.unit_sel.map(|u| (self.rack.chains[k].id, u));
                }
            }
        }
        // Taille du texte : Ctrl et +, −, 0, comme partout.
        let step = ctx.input_mut(|i| {
            use egui::{Key, Modifiers};
            let c = Modifiers::COMMAND;
            if i.consume_key(c, Key::Plus) || i.consume_key(c, Key::Equals) {
                Some(1)
            } else if i.consume_key(c, Key::Minus) {
                Some(-1)
            } else {
                i.consume_key(c, Key::Num0).then_some(-9)
            }
        });
        if let Some(d) = step {
            let win = ctx.content_rect().size() * ctx.zoom_factor();
            self.set_text_size((self.rack.session.text_size as i32 + d).clamp(0, TEXT_SIZES.len() as i32 - 1) as usize, win);
        }
        // Le geste de tout le monde, même si Rack Live enregistre déjà tout seul.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.rack.save_now();
        }
        // Une question est ouverte : la page ne change pas derrière elle.
        if ctx.memory(|m| m.top_modal_layer()).is_some() {
            return;
        }
        let keys = ctx.input_mut(|i| {
            [egui::Key::F1, egui::Key::F2, egui::Key::F3, egui::Key::F4, egui::Key::F5, egui::Key::F6, egui::Key::F7].map(|k| i.consume_key(egui::Modifiers::NONE, k))
        });
        if keys[0] {
            self.view = View::Overview;
        }
        if keys[1] {
            self.view = View::Rack;
        }
        if keys[2] {
            self.view = View::Show;
        }
        if keys[3] {
            self.view = View::Routing;
        }
        if keys[4] {
            self.view = View::Midi;
        }
        if keys[5] {
            self.view = View::Projects;
        }
        if keys[6] {
            self.open_settings();
        }
    }

    /// Menu d'une unité (clic droit).
    /// `at` : sa place parmi les `n` de la chaîne affichée, introuvables compris.
    pub(super) fn unit_menu(&mut self, ui: &mut egui::Ui, k: usize, i: usize, at: usize, n: usize, actions: &mut Vec<Action>) {
        let Some(plug) = self.rack.chains.get(k).and_then(|c| c.plugins.get(i)) else {
            ui.close();
            return;
        };
        let uid = plug.uid;
        let bypass = plug.flags.bypass.load(Ordering::Relaxed);
        let has_editor = plug.has_editor();
        let safe = self.rack.is_recall_safe(uid);
        if ui.button(if bypass { "Rallumer" } else { "Bypass" }).clicked() {
            actions.push(Action::Bypass(k, i, !bypass));
            ui.close();
        }
        if has_editor && ui.button("Ouvrir l'interface").clicked() {
            actions.push(Action::Editor(k, i));
            ui.close();
        }
        let mix = plug.mix();
        ui.menu_button("Mélange", |ui| {
            for v in [1.0, 0.75, 0.5, 0.25] {
                if ui.selectable_label((mix - v).abs() < 0.005, format!("{} %", (v * 100.0) as i32)).clicked() {
                    self.rack.set_gain(Gain::Mix(uid), v);
                    ui.close();
                }
            }
        });
        if self.view == View::Overview && ui.button("Voir dans le rack").clicked() {
            self.unit_sel = Some(uid);
            actions.push(Action::SelectRack(k));
            ui.close();
        }
        ui.separator();
        if ui.button(if safe { "Ne plus protéger des scènes" } else { "Protéger des scènes" }).hint("Protégé : aucune scène ne modifie ce plugin (pratique pour un limiteur de sortie)").clicked() {
            actions.push(Action::SetSafe(uid, !safe));
            ui.close();
        }
        if ui.button("Apprendre une commande MIDI : bypass").clicked() {
            actions.push(Action::Learn(Target::Bypass(uid)));
            ui.close();
        }
        ui.separator();
        self.unit_move_menu(ui, k, uid, at, n, actions);
    }

    /// Menu d'un plugin introuvable : sa place, et le retirer.
    pub(super) fn unit_move_menu(&mut self, ui: &mut egui::Ui, k: usize, uid: u64, at: usize, n: usize, actions: &mut Vec<Action>) {
        if ui.add_enabled(at > 0, egui::Button::new("Monter")).clicked() {
            actions.push(Action::MoveTo(k, uid, at - 1));
            ui.close();
        }
        if ui.add_enabled(at + 1 < n, egui::Button::new("Descendre")).clicked() {
            actions.push(Action::MoveTo(k, uid, at + 1));
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new("Retirer du rack…").color(super::scenes::REMOVE_INK)).clicked() {
            self.confirm_remove = Some((self.rack.chains[k].id, uid));
            ui.close();
        }
    }
}

/// La plus grande taille de texte qui laisse la place aux pages dans une fenêtre de `win` points (à 100 %),
/// sans dépasser celle qui est choisie.
pub(super) fn text_zoom(choice: usize, win: egui::Vec2) -> f32 {
    let most = TEXT_SIZES[choice.min(TEXT_SIZES.len() - 1)];
    TEXT_SIZES.into_iter().rev().find(|z| *z <= most && fits(*z, win)).unwrap_or(1.0)
}

/// Les pages demandent 1200 × 640 points, une fois agrandies.
pub(super) fn fits(zoom: f32, win: egui::Vec2) -> bool {
    win.x + 0.5 >= 1200.0 * zoom && win.y + 0.5 >= 640.0 * zoom
}

#[cfg(test)]
mod tests {
    use super::{family, text_zoom};
    use eframe::egui::vec2;

    #[test]
    fn text_grows_only_when_the_pages_still_fit() {
        assert_eq!(text_zoom(0, vec2(3000.0, 2000.0)), 1.0, "rien de choisi, rien ne change");
        assert_eq!(text_zoom(2, vec2(1920.0, 1040.0)), 1.3);
        assert_eq!(text_zoom(2, vec2(1440.0, 900.0)), 1.15, "130 % ne tient pas : la taille d'en dessous");
        assert_eq!(text_zoom(2, vec2(1200.0, 640.0)), 1.0);
        assert_eq!(text_zoom(1, vec2(1920.0, 700.0)), 1.0, "la hauteur compte aussi");
        assert_eq!(text_zoom(9, vec2(1920.0, 1040.0)), 1.3, "un choix d'une autre version");
    }

    #[test]
    fn families_from_vst3_categories_then_names() {
        assert_eq!(family("Fx|EQ", "Pro-Q 3").0, "EQ");
        assert_eq!(family("Fx|Dynamics", "Pro-C 2").0, "DYN");
        assert_eq!(family("Fx|Reverb", "Pro-R 2").0, "REV");
        assert_eq!(family("Fx|Delay", "Timeless 3").0, "DLY");
        assert_eq!(family("Fx|Pitch Shift", "OVox").0, "VOX");
        assert_eq!(family("Instrument|Synth|Fx", "Twin 3").0, "INS");
        // Catégorie vide : on devine d'après le nom.
        assert_eq!(family("", "Raum").0, "REV");
        assert_eq!(family("Fx", "H-Delay").0, "DLY");
        assert_eq!(family("Fx", "Mystère").0, "FX");
    }
}
