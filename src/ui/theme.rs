//! Identité visuelle Gaudio (voir CHARTE.md du projet maître) : le noir et la crème du site gaudio.pro,
//! des filets plutôt que des boîtes, et des LED dont chaque couleur a un sens (vert : signal, ambre : proche du
//! maximum, rouge : saturation) et l'ambre « lampe » pour la scène active.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

// Châssis et façades
pub const CHASSIS: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
pub const CHASSIS_DEEP: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0B);
pub const PANEL_TOP: Color32 = Color32::from_rgb(0x25, 0x25, 0x23);
pub const PANEL_BOTTOM: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1A);
pub const PANEL_EDGE: Color32 = Color32::from_rgb(0x33, 0x32, 0x2F);
pub const HIGHLIGHT: Color32 = Color32::from_rgb(0x34, 0x33, 0x30);
pub const EAR: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1A);
pub const GROOVE: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0B);

// Sérigraphie
pub const INK: Color32 = Color32::from_rgb(0xF3, 0xF1, 0xEA);
/// Texte secondaire : ≥ 5:1 sur toutes les surfaces (façades comprises).
pub const INK_DIM: Color32 = Color32::from_rgb(0xB9, 0xB7, 0xB0);
/// Texte discret : ≥ 4,5:1 sur le châssis et la baie (pas sur les façades).
pub const INK_FAINT: Color32 = Color32::from_rgb(0xA5, 0xA3, 0x9C);
/// Traits et repères non textuels.
pub const TICK: Color32 = Color32::from_rgb(0x5E, 0x5C, 0x57);

// LED
pub const LED_GREEN: Color32 = Color32::from_rgb(0x27, 0xD8, 0x5E);
pub const LED_AMBER: Color32 = Color32::from_rgb(0xF2, 0xB3, 0x3D);
pub const LED_RED: Color32 = Color32::from_rgb(0xFF, 0x3B, 0x30);
pub const LAMP: Color32 = LED_AMBER;

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "barlow".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/BarlowCondensed-Medium.ttf"))),
    );
    fonts.font_data.insert(
        "barlow_sb".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/BarlowCondensed-SemiBold.ttf"))),
    );
    fonts.font_data.insert(
        "jbm".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf"))),
    );
    if let Some(p) = fonts.families.get_mut(&FontFamily::Proportional) {
        p.insert(0, "barlow".into());
    }
    if let Some(m) = fonts.families.get_mut(&FontFamily::Monospace) {
        m.insert(0, "jbm".into());
    }
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut strong_list = vec!["barlow_sb".to_string()];
    strong_list.extend(fallback);
    fonts.families.insert(strong(), strong_list);
    ctx.set_fonts(fonts);

    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::new(22.0, strong())),
            (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(16.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        let v = &mut s.visuals;
        v.panel_fill = CHASSIS;
        v.window_fill = PANEL_BOTTOM;
        v.window_stroke = egui::Stroke::new(1.0, PANEL_EDGE);
        v.extreme_bg_color = GROOVE;
        v.faint_bg_color = PANEL_BOTTOM;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = LAMP.gamma_multiply(0.45);
        v.selection.stroke = egui::Stroke::new(1.0, LAMP);
        v.hyperlink_color = LAMP;
        for w in [&mut v.widgets.inactive, &mut v.widgets.noninteractive] {
            w.bg_fill = PANEL_TOP;
            w.weak_bg_fill = PANEL_TOP;
            w.bg_stroke = egui::Stroke::new(1.0, PANEL_EDGE);
            w.fg_stroke = egui::Stroke::new(1.0, INK);
        }
        v.widgets.noninteractive.bg_fill = CHASSIS;
        v.widgets.noninteractive.weak_bg_fill = CHASSIS;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, PANEL_EDGE);
        v.widgets.hovered.bg_fill = HIGHLIGHT;
        v.widgets.hovered.weak_bg_fill = HIGHLIGHT;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, INK_DIM);
        v.widgets.active.bg_fill = PANEL_BOTTOM;
        v.widgets.active.weak_bg_fill = PANEL_BOTTOM;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, LAMP);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
            &mut v.widgets.noninteractive,
        ] {
            w.corner_radius = egui::CornerRadius::same(2);
        }
        v.window_corner_radius = egui::CornerRadius::same(2);
        v.menu_corner_radius = egui::CornerRadius::same(2);
    });
}
