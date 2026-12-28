//! Fenêtre de modification d'une scène (nom, note, ce qu'elle modifie).

use eframe::egui::{self, RichText};

use super::{Action, App};
use crate::control::{self, Target};
use crate::session::Scope;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint};

fn scope_label(s: Scope) -> &'static str {
    match s {
        Scope::Full => "Réglages et bypass",
        Scope::BypassOnly => "Bypass seulement",
        Scope::Ignore => "Ne pas toucher",
    }
}

impl App {
    pub(super) fn scene_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(idx) = self.editing_scene else { return };
        if idx >= self.rack.session.snapshots.len() {
            self.editing_scene = None;
            return;
        }
        // Ce que la scène fait de chaque plugin de la chaîne.
        let several = self.rack.chains.len() > 1;
        let rows: Vec<(u64, String, bool, Scope)> = self
            .rack
            .chains
            .iter()
            .zip(&self.rack.session.racks)
            .flat_map(|(ch, cfg)| ch.plugins.iter().map(move |p| (cfg, p)))
            .map(|(cfg, p)| {
                let scope = self.rack.session.snapshots[idx].entries.iter().find(|e| e.uid == p.uid).map(|e| e.scope).unwrap_or(Scope::Ignore);
                let name = if several { format!("{} · {}", cfg.name, p.entry.name) } else { p.entry.name.clone() };
                (p.uid, name, self.rack.session.recall_safe.contains(&p.uid), scope)
            })
            .collect();
        let trigger = control::trigger_of(&self.rack.session.midi_bindings, Target::Scene(idx)).map(|t| t.label());
        let mut open = true;
        let mut dirty = false;
        egui::Window::new("Modifier la scène")
            .open(&mut open)
            .default_width(540.0)
            .show(ctx, |ui| {
                let snap = &mut self.rack.session.snapshots[idx];
                egui::Grid::new("scene_meta").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Position");
                    ui.label(RichText::new(format!("Scène {}", idx + 1)).color(LAMP));
                    ui.end_row();
                    ui.label("Nom");
                    dirty |= ui.add(egui::TextEdit::singleline(&mut snap.name).desired_width(320.0)).changed();
                    ui.end_row();
                    ui.label("Note");
                    dirty |= ui
                        .add(egui::TextEdit::multiline(&mut snap.note).desired_rows(3).desired_width(320.0).hint_text("Pense-bête affiché en mode scène (couplet 2 : reverb longue…)"))
                        .changed();
                    ui.end_row();
                });
                ui.separator();
                ui.label(RichText::new("Ce que la scène modifie").font(egui::FontId::new(15.0, strong())).color(INK));
                ui.add_space(4.0);
                if rows.is_empty() {
                    ui.label(RichText::new("Aucun plugin dans la chaîne.").color(INK_FAINT));
                }
                egui::Grid::new("scene_scope").num_columns(2).spacing([16.0, 6.0]).striped(true).show(ui, |ui| {
                    for (uid, name, safe, scope) in &rows {
                        ui.label(name);
                        if *safe {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("protégé : aucune scène ne le modifie").color(LAMP));
                                if ui.small_button("Ne plus protéger").clicked() {
                                    actions.push(Action::SetSafe(*uid, false));
                                }
                            });
                        } else {
                            let mut s = *scope;
                            egui::ComboBox::from_id_salt(("scope", *uid)).selected_text(scope_label(s)).width(190.0).show_ui(ui, |ui| {
                                for o in [Scope::Full, Scope::BypassOnly, Scope::Ignore] {
                                    let help = match o {
                                        Scope::Full => "Tout le plugin : ses réglages et son bypass",
                                        Scope::BypassOnly => "Allumé ou contourné seulement, réglages inchangés : rappel instantané",
                                        Scope::Ignore => "La scène laisse ce plugin tel quel",
                                    };
                                    ui.selectable_value(&mut s, o, scope_label(o)).hint(help);
                                }
                            })
                            .response
                            .hint("Ce que la scène change sur ce plugin");
                            if s != *scope {
                                actions.push(Action::SetScope(idx, *uid, s));
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if widgets::hw_button(ui, "Rappeler", Some(LAMP)).clicked() {
                        actions.push(Action::SnapRecall(idx));
                    }
                    if widgets::hw_button(ui, "Remplacer par les réglages actuels", None)
                        .hint("Capture à nouveau les plugins ; la portée choisie ci-dessus est gardée")
                        .clicked()
                    {
                        actions.push(Action::SnapUpdate(idx));
                    }
                    let midi = match &trigger {
                        Some(t) => format!("MIDI : {t}"),
                        None => "Apprendre une commande MIDI".into(),
                    };
                    if widgets::hw_button(ui, &midi, None).clicked() {
                        actions.push(Action::Learn(Target::Scene(idx)));
                    }
                });
            });
        if dirty {
            self.rack.mark_dirty();
        }
        if !open {
            self.close_scene_window();
        }
    }

    /// Ferme la fenêtre « Modifier la scène » ; une scène garde toujours un nom.
    pub(super) fn close_scene_window(&mut self) {
        let Some(idx) = self.editing_scene.take() else { return };
        if let Some(s) = self.rack.session.snapshots.get_mut(idx) {
            if s.name.trim().is_empty() {
                s.name = format!("Scène {}", idx + 1);
            }
        }
    }
}
