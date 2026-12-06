//! Dark theme: palette, fonts and egui style.
#![allow(dead_code)]

use eframe::egui::{self, vec2, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x16, 0x17);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x17, 0x1C, 0x1E);
pub const PANEL: Color32 = Color32::from_rgb(0x1B, 0x21, 0x23);
pub const INPUT: Color32 = Color32::from_rgb(0x0F, 0x13, 0x14);
pub const SURFACE: Color32 = Color32::from_rgb(0x22, 0x2A, 0x2D);
pub const SURFACE_HI: Color32 = Color32::from_rgb(0x2A, 0x34, 0x37);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x3E, 0x41);
pub const GRID: Color32 = Color32::from_rgb(0x20, 0x29, 0x2B);

pub const TEXT: Color32 = Color32::from_rgb(0xDD, 0xE4, 0xE5);
pub const TEXT_WEAK: Color32 = Color32::from_rgb(0x8E, 0x99, 0x9C);

pub const ACCENT: Color32 = Color32::from_rgb(0x3D, 0xB9, 0xA6);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x2E, 0x8F, 0x80);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x1F, 0x47, 0x42);

pub const BLUE: Color32 = Color32::from_rgb(0x4B, 0x9F, 0xE0);
pub const PURPLE: Color32 = Color32::from_rgb(0x9A, 0x83, 0xD6);
pub const GREEN: Color32 = Color32::from_rgb(0x5D, 0xB8, 0x8A);
pub const AMBER: Color32 = Color32::from_rgb(0xD8, 0xA2, 0x4A);
pub const CYAN: Color32 = Color32::from_rgb(0x4D, 0xB4, 0xC6);
pub const RED: Color32 = Color32::from_rgb(0xE0, 0x67, 0x5F);

/// Use Segoe UI when it's installed; egui's bundled fonts stay as the fallback.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe".to_owned(), egui::FontData::from_owned(bytes));
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, "segoe".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = INPUT;
    v.faint_bg_color = SURFACE;
    v.code_bg_color = INPUT;
    v.hyperlink_color = BLUE;
    v.error_fg_color = RED;
    v.warn_fg_color = AMBER;
    v.window_rounding = Rounding::same(8.0);
    v.menu_rounding = Rounding::same(6.0);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = ACCENT_DEEP;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    let r = Rounding::same(4.0);

    let w = &mut v.widgets.noninteractive;
    w.bg_fill = PANEL;
    w.weak_bg_fill = PANEL;
    w.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.rounding = r;

    let w = &mut v.widgets.inactive;
    w.bg_fill = SURFACE;
    w.weak_bg_fill = SURFACE;
    w.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.rounding = r;

    let w = &mut v.widgets.hovered;
    w.bg_fill = SURFACE_HI;
    w.weak_bg_fill = SURFACE_HI;
    w.bg_stroke = Stroke::new(1.0_f32, ACCENT_DIM);
    w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.rounding = r;

    let w = &mut v.widgets.active;
    w.bg_fill = ACCENT_DEEP;
    w.weak_bg_fill = ACCENT_DEEP;
    w.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.rounding = r;

    let w = &mut v.widgets.open;
    w.bg_fill = SURFACE_HI;
    w.weak_bg_fill = SURFACE_HI;
    w.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.rounding = r;

    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 4.0);
        s.spacing.interact_size = vec2(36.0, 24.0);
        s.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
    });
}
