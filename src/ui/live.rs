//! Fenêtres du compagnon de scène : commandes MIDI apprises et modification
//! d'une scène (nom, note, ce qu'elle modifie).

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
    pub(super) fn midi_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut learn: Option<Target> = None;
        let mut clear: Option<Target> = None;
        let mut cancel = false;
        let mut pc_changed = false;

        // Toutes les commandes possibles, par groupe.
        let mut groups: Vec<(&str, Vec<Target>)> = vec![("Jeu", vec![Target::Next, Target::Previous, Target::Mute])];
        groups.push(("Scènes", (0..self.rack.session.snapshots.len()).map(Target::Scene).collect()));
        groups.push(("Racks : allumer, couper", self.rack.chains.iter().flat_map(|c| [Target::RackOn(c.id), Target::RackMute(c.id)]).collect()));
        groups.push(("Bypass des plugins", self.rack.all_plugins().map(|p| Target::Bypass(p.uid)).collect()));
        let labels: Vec<Vec<(Target, String, Option<String>)>> = groups
            .iter()
            .map(|(_, ts)| {
                ts.iter()
                    .map(|t| (*t, self.target_label(*t), control::trigger_of(&self.rack.session.midi_bindings, *t).map(|x| x.label())))
                    .collect()
            })
            .collect();

        egui::Window::new("Commandes MIDI").open(&mut open).default_width(560.0).show(ctx, |ui| {
            match &self.midi {
                Some(m) => ui.label(format!("Contrôleur : {}", m.port_name)),
                None => ui.label(RichText::new("Aucun contrôleur MIDI : choisis-le dans Réglages audio.").color(LED_AMBER)),
            };
            if let Some(t) = self.learning {
                ui.add_space(4.0);
                egui::Frame::NONE
                    .fill(LAMP.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0, LAMP))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("En attente : appuie sur la commande MIDI pour « {} »", self.target_label(t))).color(INK));
                            if ui.button("Annuler").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for ((title, _), rows) in groups.iter().zip(&labels) {
                    if rows.is_empty() {
                        continue;
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(*title).font(egui::FontId::new(15.0, strong())).color(INK))
                        .hint("Au clavier : Espace, Page suivante ou flèche droite = suivante · Page précédente ou flèche gauche = précédente · 1 à 9 = scène");
                    egui::Grid::new(("midi_grid", *title)).num_columns(4).spacing([12.0, 6.0]).striped(true).show(ui, |ui| {
                        for (t, label, trig) in rows {
                            ui.label(label);
                            ui.label(RichText::new(trig.clone().unwrap_or_else(|| "—".into())).monospace().color(if trig.is_some() { LAMP } else { INK_FAINT }));
                            let waiting = self.learning == Some(*t);
                            if widgets::hw_button(ui, if waiting { "En attente…" } else { "Apprendre" }, waiting.then_some(LAMP))
                                .hint("Clique, puis appuie sur la pédale ou la touche : une note, ou un CC à 64 et plus")
                                .clicked()
                            {
                                if waiting {
                                    cancel = true;
                                } else {
                                    learn = Some(*t);
                                }
                            }
                            if ui.add_enabled(trig.is_some(), egui::Button::new("Effacer")).clicked() {
                                clear = Some(*t);
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            ui.separator();
            pc_changed = ui
                .checkbox(&mut self.rack.session.midi_program_change, "Un Program Change n rappelle aussi la scène n+1")
                .changed();
        });
        if pc_changed {
            self.rack.mark_dirty();
        }
        if cancel {
            self.learning = None;
        }
        if let Some(t) = learn {
            self.start_learning(t);
        }
        if let Some(t) = clear {
            self.rack.session.midi_bindings.retain(|b| b.target != t);
            self.rack.mark_dirty();
        }
        if !open {
            self.show_midi = false;
            self.learning = None;
        }
    }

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
            let s = &mut self.rack.session.snapshots[idx];
            if s.name.trim().is_empty() {
                s.name = format!("Scène {}", idx + 1);
            }
            self.editing_scene = None;
        }
    }
}
