//! Colores y estilo general.

use crate::tonality::Key;
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const BACKGROUND: Color32 = Color32::from_rgb(0x09, 0x0A, 0x0C);
pub const PANEL: Color32 = Color32::from_rgb(0x17, 0x1A, 0x1E);
/// Barra de transporte.
pub const BAR: Color32 = Color32::from_rgb(0x20, 0x24, 0x29);
pub const WELL: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x0E);
pub const RAISED: Color32 = Color32::from_rgb(0x2A, 0x30, 0x37);
pub const LINE: Color32 = Color32::from_rgb(0x36, 0x3D, 0x46);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xE7, 0xDC);
pub const DIM: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xAA);
pub const ACCENT: Color32 = Color32::from_rgb(0xE8, 0x5D, 0x3D);
pub const GREEN: Color32 = Color32::from_rgb(0x74, 0xC6, 0x7A);
/// Puntos guardados. Los bucles van en verde.
pub const POINT: Color32 = Color32::from_rgb(0x6C, 0xA6, 0xF5);
pub const YELLOW: Color32 = Color32::from_rgb(0xF0, 0xC0, 0x4C);

/// Un color por plato: A, B, C y D.
pub const DECK: [Color32; 4] = [
    Color32::from_rgb(0x3F, 0xC1, 0xB0),
    Color32::from_rgb(0xF2, 0xA5, 0x41),
    Color32::from_rgb(0x93, 0xA0, 0xFF),
    Color32::from_rgb(0xF0, 0x7A, 0x93),
];
/// Un color por unidad de efectos.
pub const UNIT: [Color32; 4] = [
    Color32::from_rgb(0x5B, 0xD8, 0x9C),
    Color32::from_rgb(0xF5, 0x86, 0x3D),
    Color32::from_rgb(0x5A, 0xB4, 0xF0),
    Color32::from_rgb(0xE0, 0xC3, 0x41),
];
/// Marcas de color de las canciones.
pub const TAGS: [(&str, Color32); crate::catalog::COLORS] = [
    ("Rojo", Color32::from_rgb(0xE5, 0x4B, 0x4B)),
    ("Naranja", Color32::from_rgb(0xF0, 0x8C, 0x32)),
    ("Amarillo", Color32::from_rgb(0xE9, 0xCF, 0x45)),
    ("Verde", Color32::from_rgb(0x5F, 0xC2, 0x5F)),
    ("Azul", Color32::from_rgb(0x4C, 0x9B, 0xEB)),
    ("Morado", Color32::from_rgb(0xA6, 0x6B, 0xE8)),
    ("Rosa", Color32::from_rgb(0xEC, 0x6F, 0xB8)),
];
pub const LETTER: [&str; 4] = ["A", "B", "C", "D"];

/// Color de un tono: los que combinan bien tienen colores vecinos.
pub fn key_color(key: Key) -> Color32 {
    egui::ecolor::Hsva::new((key.number() as f32 + 4.0) / 12.0 % 1.0, 0.62, 0.95, 1.0).into()
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn digits(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, font(17.0)),
            (TextStyle::Body, font(13.5)),
            (TextStyle::Button, font(13.5)),
            (TextStyle::Small, font(11.0)),
            (TextStyle::Monospace, digits(12.5)),
        ]
        .into();
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        let v = &mut style.visuals;
        v.panel_fill = BACKGROUND;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = WELL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = LINE;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = CornerRadius::same(3);
        }
    });
}
