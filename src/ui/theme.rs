//! Identité visuelle Gaudio (voir CHARTE.md du projet maître) : le noir et la crème du site gaudio.pro,
//! des filets plutôt que des boîtes, et des LED dont chaque couleur a un sens (vert : signal, ambre : proche du
//! maximum, rouge : saturation) et l'ambre « lampe » pour la scène active.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

// Direction « Régie » : noirs neutres, filets fins, une seule couleur de sélection (bleu).
// Châssis et façades
pub const TOPBAR: Color32 = Color32::from_rgb(0x09, 0x09, 0x0A);
pub const CHASSIS: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const CHASSIS_DEEP: Color32 = Color32::from_rgb(0x0E, 0x0E, 0x10);
pub const PANEL_TOP: Color32 = Color32::from_rgb(0x1F, 0x1F, 0x23);
pub const PANEL_BOTTOM: Color32 = Color32::from_rgb(0x15, 0x15, 0x17);
pub const PANEL_EDGE: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x30);
/// Filet appuyé (boutons, cases) : plus visible que `PANEL_EDGE`.
pub const EDGE_STRONG: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x40);
pub const HIGHLIGHT: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x30);
pub const GROOVE: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1E);
/// Fond d'une jauge vide.
pub const WELL: Color32 = Color32::from_rgb(0x26, 0x26, 0x2B);

// Sérigraphie
pub const INK: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);
/// Texte 2 de la charte (détails) : 9:1 sur les panneaux.
pub const INK_DIM: Color32 = Color32::from_rgb(0xB8, 0xBA, 0xC0);
/// Texte 3 de la charte (aides, unités) : 5:1 sur les panneaux, la plus pâle permise pour du texte.
pub const INK_FAINT: Color32 = Color32::from_rgb(0x8A, 0x8D, 0x94);
/// Traits et repères non textuels.
pub const TICK: Color32 = Color32::from_rgb(0x4A, 0x4A, 0x52);

// Charte de lisibilité : une couleur = un sens, partout.
/// Cyan : ce qui traite le son (plugin actif, gain, dosage).
pub const PROC: Color32 = Color32::from_rgb(0x00, 0xAE, 0xEF);
pub const PROC_INK: Color32 = Color32::from_rgb(0x7F, 0xD4, 0xF5);
pub const PROC_BG: Color32 = Color32::from_rgb(0x0E, 0x24, 0x31);
/// Magenta : ce qui part vers une sortie (départs).
pub const SEND: Color32 = Color32::from_rgb(0xEC, 0x00, 0x8C);
pub const SEND_INK: Color32 = Color32::from_rgb(0xF5, 0x8A, 0xC8);
pub const SEND_BG: Color32 = Color32::from_rgb(0x2A, 0x0F, 0x20);
/// Jaune : les scènes.
pub const SCENE: Color32 = Color32::from_rgb(0xFF, 0xE5, 0x00);
pub const SCENE_BG: Color32 = Color32::from_rgb(0x22, 0x1F, 0x0A);
pub const SCENE_EDGE: Color32 = Color32::from_rgb(0x5A, 0x52, 0x10);
/// Fond d'une tranche ou d'une ligne choisie.
pub const SELECT_PANEL: Color32 = Color32::from_rgb(0x1A, 0x1D, 0x26);

// Sélection : bleu de la trichromie nuit.
pub const ACCENT: Color32 = Color32::from_rgb(0x2F, 0x6B, 0xFF);
/// Texte bleu lisible sur fond sombre.
pub const ACCENT_INK: Color32 = Color32::from_rgb(0x8C, 0xAB, 0xFF);
/// Fond d'un élément choisi.
pub const SELECT_BG: Color32 = Color32::from_rgb(0x17, 0x20, 0x38);

// LED
pub const LED_GREEN: Color32 = Color32::from_rgb(0x27, 0xD8, 0x5E);
pub const LED_AMBER: Color32 = Color32::from_rgb(0xF2, 0xB3, 0x3D);
pub const LED_RED: Color32 = Color32::from_rgb(0xFF, 0x3B, 0x30);
/// Texte rouge lisible (bouton « Couper tout » au repos).
pub const RED_INK: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x61);
/// Encre foncée posée sur un aplat vert.
pub const ON_GREEN: Color32 = Color32::from_rgb(0x06, 0x14, 0x0A);
pub const LAMP: Color32 = LED_AMBER;

/// Couleurs des racks : d'abord les trois encres de la trichromie Gaudio, puis des teintes
/// bien distinctes, toutes lisibles sur le châssis sombre.
pub const RACK_PALETTE: [Color32; crate::rack::RACK_COLORS] = [
    Color32::from_rgb(0x00, 0xAE, 0xEF), // cyan
    Color32::from_rgb(0xEC, 0x00, 0x8C), // magenta
    Color32::from_rgb(0xFF, 0xE5, 0x00), // jaune
    Color32::from_rgb(0x27, 0xD8, 0x5E), // vert
    Color32::from_rgb(0x5B, 0x8C, 0xFF), // bleu
    Color32::from_rgb(0xFF, 0x8A, 0x1F), // orange
    Color32::from_rgb(0x9B, 0x6B, 0xFF), // violet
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
    // Charte : plus de police « code » ; les chiffres sont en Inter Tight comme le reste.
    if let Some(m) = fonts.families.get_mut(&FontFamily::Monospace) {
        m.insert(0, "jbm".into());
        m.insert(0, "inter_sb".into());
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
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
        s.spacing.interact_size.y = 30.0;
        let v = &mut s.visuals;
        v.panel_fill = CHASSIS;
        v.window_fill = PANEL_BOTTOM;
        v.window_stroke = egui::Stroke::new(1.0, PANEL_EDGE);
        v.extreme_bg_color = PANEL_TOP;
        v.faint_bg_color = PANEL_BOTTOM;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
        v.selection.stroke = egui::Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT_INK;
        for w in [&mut v.widgets.inactive, &mut v.widgets.noninteractive] {
            w.bg_fill = PANEL_TOP;
            w.weak_bg_fill = PANEL_TOP;
            w.bg_stroke = egui::Stroke::NONE;
            w.fg_stroke = egui::Stroke::new(1.0, INK);
        }
        v.widgets.noninteractive.bg_fill = CHASSIS;
        v.widgets.noninteractive.weak_bg_fill = CHASSIS;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, PANEL_EDGE);
        // Cases à cocher et rails : un gris plus clair que les boutons, pour rester visibles sur un panneau.
        v.widgets.inactive.bg_fill = EDGE_STRONG;
        v.widgets.hovered.bg_fill = TICK;
        v.widgets.hovered.weak_bg_fill = HIGHLIGHT;
        v.widgets.hovered.bg_stroke = egui::Stroke::NONE;
        v.widgets.active.bg_fill = PANEL_BOTTOM;
        v.widgets.active.weak_bg_fill = PANEL_BOTTOM;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
            &mut v.widgets.noninteractive,
        ] {
            w.corner_radius = egui::CornerRadius::same(8);
        }
        v.window_corner_radius = egui::CornerRadius::same(8);
        v.menu_corner_radius = egui::CornerRadius::same(10);
    });
}
