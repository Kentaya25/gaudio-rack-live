//! Mode scène (F11) : la page Scènes en plein écran, sans le menu des pages, avec un bandeau d'état et un verrou
//! (Échap, F11 et la fermeture de la fenêtre bloqués pendant le concert).

use std::sync::atomic::Ordering;

use eframe::egui::{self, vec2, Align2, FontId, Frame, Margin, Rect, RichText, Sense, Stroke};

use super::{Action, App};
use crate::engine;
use crate::ui::theme::*;
use crate::ui::widgets::{self, Hint};

impl App {
    pub(super) fn set_stage(&mut self, ctx: &egui::Context, on: bool) {
        self.stage = on;
        if on {
            self.view = super::View::Show;
            self.learn_all = false;
            self.learning = None;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        self.rack.info(if on { "Mode scène : Échap ou F11 pour revenir aux réglages" } else { "Mode réglages" });
    }

    pub(super) fn stage_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        self.stage_top(ui, &ctx);
        egui::Panel::bottom("stage_info")
            .exact_size(super::console::INFO_H)
            .frame(Frame::NONE.fill(super::ua::BAR_BG))
            .show_separator_line(false)
            .show(ui, |ui| self.ua_info(ui));
        egui::CentralPanel::default().frame(Frame::NONE.fill(super::ua::hex(0x141517))).show(ui, |ui| self.scenes_body(ui, actions, true));
    }

    fn stage_top(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Panel::top("stage_top")
            .exact_size(64.0)
            .frame(Frame::NONE.fill(CHASSIS_DEEP).inner_margin(Margin::symmetric(20, 0)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, PANEL_EDGE));
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("Gaudio Rack Live").font(FontId::new(15.0, egui::FontFamily::Proportional)).color(INK_FAINT));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Scène").font(FontId::new(26.0, strong())).color(INK));
                    ui.add_space(12.0);
                    self.projet_verrouille(ui);
                    ui.add_space(24.0);
                    let running = self.rack.engine.running.clone();
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    widgets::led(ui.painter(), rect.center(), 6.0, if running.is_some() { LED_GREEN } else { LED_RED }, true);
                    match &running {
                        Some(n) => {
                            ui.label(RichText::new(format!("{} kHz", n.sample_rate as f32 / 1000.0).replace('.', ",")).size(18.0).color(INK));
                            let cpu = engine::cpu_load(&self.rack.engine.meters).clamp(0.0, 1.0);
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(format!("CPU {} %", (cpu * 100.0).round() as i32))
                                    .size(18.0)
                                    .color(if cpu > 0.8 { LED_RED } else if cpu > 0.5 { LED_AMBER } else { INK_DIM }),
                            );
                            let m = &self.rack.engine.meters;
                            let cuts = m.underruns.load(Ordering::Relaxed) + m.xruns.load(Ordering::Relaxed);
                            if cuts > 0 {
                                ui.add_space(12.0);
                                ui.label(RichText::new(format!("{cuts} coupure{}", if cuts > 1 { "s" } else { "" })).size(18.0).color(LED_AMBER));
                            }
                        }
                        None => {
                            ui.label(RichText::new("Audio arrêté").size(18.0).color(LED_RED));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.stage_locked {
                            self.unlock_button(ui);
                            ui.add_space(8.0);
                            ui.label(RichText::new("Verrouillé").size(18.0).color(LAMP));
                        } else {
                            if widgets::hw_button(ui, "Réglages  ·  Échap", None).hint("Revenir au mode réglages (F11 ou Échap)").clicked() {
                                self.set_stage(ctx, false);
                            }
                            if widgets::hw_button(ui, "Verrouiller", None)
                                .hint("Bloque Échap, F11 et la fermeture de la fenêtre pendant le concert. Les scènes, GO et la coupure restent actifs.")
                                .clicked()
                            {
                                self.stage_locked = true;
                                self.rack.info("Mode scène verrouillé");
                            }
                        }
                    });
                });
            });
    }

    /// Bouton à maintenir 1,5 s : on ne sort pas du mode verrouillé par un clic malheureux.
    fn unlock_button(&mut self, ui: &mut egui::Ui) {
        const HOLD: f32 = 1.5;
        let text = "Maintenir pour déverrouiller";
        let (r, resp) = ui.allocate_exact_size(vec2(widgets::hw_button_width(ui, text) + 10.0, 32.0), Sense::click_and_drag());
        let held = resp.is_pointer_button_down_on();
        let frac = if held {
            let t0 = *self.unlock_since.get_or_insert_with(std::time::Instant::now);
            ui.ctx().request_repaint();
            (t0.elapsed().as_secs_f32() / HOLD).min(1.0)
        } else {
            self.unlock_since = None;
            0.0
        };
        let p = ui.painter();
        p.rect_filled(r, 2.0, PANEL_BOTTOM);
        if frac > 0.0 {
            p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * frac, r.height())), 2.0, LAMP);
        }
        p.rect_stroke(r, 2.0, Stroke::new(1.0, LAMP), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(13.0, strong()), if frac > 0.5 { CHASSIS_DEEP } else { INK });
        if frac >= 1.0 {
            self.stage_locked = false;
            self.unlock_since = None;
            self.rack.info("Mode scène déverrouillé");
        }
    }
}
