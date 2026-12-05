//! Identité visuelle : un châssis d'aluminium anodisé, des sérigraphies crème,
//! des LED dont chaque couleur a un sens (vert : signal, ambre : proche du
//! maximum, rouge : saturation) et l'ambre « lampe » pour la scène active.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

// Châssis et façades
pub const CHASSIS: Color32 = Color32::from_rgb(0x1E, 0x23, 0x2A);
pub const CHASSIS_DEEP: Color32 = Color32::from_rgb(0x16, 0x1A, 0x20);
pub const PANEL_TOP: Color32 = Color32::from_rgb(0x34, 0x3B, 0x45);
pub const PANEL_BOTTOM: Color32 = Color32::from_rgb(0x27, 0x2D, 0x35);
pub const PANEL_EDGE: Color32 = Color32::from_rgb(0x0F, 0x12, 0x16);
pub const HIGHLIGHT: Color32 = Color32::from_rgb(0x4A, 0x52, 0x5E);
pub const EAR: Color32 = Color32::from_rgb(0x3D, 0x44, 0x4F);
pub const GROOVE: Color32 = Color32::from_rgb(0x10, 0x13, 0x17);

// Sérigraphie
pub const INK: Color32 = Color32::from_rgb(0xE4, 0xDE, 0xD2);
/// Texte secondaire : ≥ 5:1 sur toutes les surfaces (façades comprises).
pub const INK_DIM: Color32 = Color32::from_rgb(0xB3, 0xAE, 0xA5);
/// Texte discret : ≥ 4,5:1 sur le châssis et la baie (pas sur les façades).
pub const INK_FAINT: Color32 = Color32::from_rgb(0x9C, 0x98, 0x8F);
/// Traits et repères non textuels.
pub const TICK: Color32 = Color32::from_rgb(0x66, 0x66, 0x64);

// LED
pub const LED_GREEN: Color32 = Color32::from_rgb(0x4C, 0xD0, 0x7D);
pub const LED_AMBER: Color32 = Color32::from_rgb(0xF2, 0xB3, 0x3D);
pub const LED_RED: Color32 = Color32::from_rgb(0xFF, 0x51, 0x48);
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
            w.corner_radius = egui::CornerRadius::same(3);
        }
        v.window_corner_radius = egui::CornerRadius::same(4);
        v.menu_corner_radius = egui::CornerRadius::same(3);
    });
}
