//! Polices, couleurs des racks et habillage des menus d'egui. Les couleurs de la console sont dans `ua.rs`.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

// Fenêtres, menus et champs d'egui : les mêmes gris que la console (`ua.rs`).
const FLOOR: Color32 = Color32::from_rgb(0x14, 0x15, 0x17);
const WINDOW: Color32 = Color32::from_rgb(0x23, 0x25, 0x28);
const EDGE: Color32 = Color32::from_rgb(0x3A, 0x3D, 0x42);
const BUTTON: Color32 = Color32::from_rgb(0x2E, 0x30, 0x34);
const HOVER: Color32 = Color32::from_rgb(0x3A, 0x3D, 0x42);
pub const WELL: Color32 = Color32::from_rgb(0x0A, 0x0B, 0x0C);
pub const TEXT: Color32 = Color32::from_rgb(0xF2, 0xF3, 0xF4);
/// Texte secondaire : ≥ 7:1 sur les fonds sombres.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xA9, 0xAD, 0xB4);

/// Choisi au clavier, choisi dans une liste : le bleu de la trichromie nuit, et rien d'autre.
pub const ACCENT: Color32 = Color32::from_rgb(0x2F, 0x6B, 0xFF);

/// Couleurs des racks, adoucies (28/12) : aucune ne se confond avec un état (vert « marche »,
/// jaune « solo », rouge « muet », magenta des départs), et l'encre noire se lit sur toutes.
pub const RACK_PALETTE: [Color32; crate::rack::RACK_COLORS] = [
    Color32::from_rgb(0x63, 0xC5, 0xEE), // cyan
    Color32::from_rgb(0xE8, 0x73, 0x9F), // magenta
    Color32::from_rgb(0xE3, 0xC1, 0x4F), // jaune
    Color32::from_rgb(0x84, 0xC4, 0x9A), // vert
    Color32::from_rgb(0x8E, 0xA8, 0xFF), // bleu
    Color32::from_rgb(0xF0, 0x9A, 0x5E), // orange
    Color32::from_rgb(0xB7, 0x9C, 0xF7), // violet
    Color32::from_rgb(0xF4, 0xF1, 0xEA), // blanc crème
];

pub const RACK_COLOR_NAMES: [&str; crate::rack::RACK_COLORS] = ["Cyan", "Magenta", "Jaune", "Vert", "Bleu", "Orange", "Violet", "Crème"];

pub fn rack_color(i: usize) -> Color32 {
    RACK_PALETTE[i % RACK_PALETTE.len()]
}

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/InterTight-Medium.ttf"))),
    );
    fonts.font_data.insert(
        "inter_sb".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/InterTight-SemiBold.ttf"))),
    );
    fonts.font_data.insert(
        "jbm".into(),
        Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf"))),
    );
    if let Some(p) = fonts.families.get_mut(&FontFamily::Proportional) {
        p.insert(0, "inter".into());
    }
    if let Some(m) = fonts.families.get_mut(&FontFamily::Monospace) {
        m.insert(0, "jbm".into());
    }
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut strong_list = vec!["inter_sb".to_string()];
    strong_list.extend(fallback);
    fonts.families.insert(strong(), strong_list);
    ctx.set_fonts(fonts);

    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, strong())),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        let v = &mut s.visuals;
        v.panel_fill = FLOOR;
        v.window_fill = WINDOW;
        v.window_stroke = egui::Stroke::new(1.0, EDGE);
        v.extreme_bg_color = WELL;
        v.faint_bg_color = WINDOW;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
        v.selection.stroke = egui::Stroke::new(1.0, ACCENT);
        v.hyperlink_color = TEXT;
        for w in [&mut v.widgets.inactive, &mut v.widgets.noninteractive] {
            w.bg_fill = BUTTON;
            w.weak_bg_fill = BUTTON;
            w.bg_stroke = egui::Stroke::new(1.0, EDGE);
            w.fg_stroke = egui::Stroke::new(1.0, TEXT);
        }
        v.widgets.noninteractive.bg_fill = FLOOR;
        v.widgets.noninteractive.weak_bg_fill = FLOOR;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, EDGE);
        v.widgets.hovered.bg_fill = HOVER;
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, TEXT_DIM);
        v.widgets.active.bg_fill = WINDOW;
        v.widgets.active.weak_bg_fill = WINDOW;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
            &mut v.widgets.noninteractive,
        ] {
            w.corner_radius = egui::CornerRadius::same(5);
        }
        v.window_corner_radius = egui::CornerRadius::same(8);
        v.menu_corner_radius = egui::CornerRadius::same(6);
    });
}
