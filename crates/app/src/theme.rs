#![allow(dead_code)]
use eframe::egui::{self, Color32};

// =============================================================================
// FigCraft 1:1 Design Tokens (whatsapp-web-ui.figcraft — Desktop 1440 x 900)
// =============================================================================

// Layout geometry
pub const WINDOW_DEFAULT_W: f32 = 1440.0;
pub const WINDOW_DEFAULT_H: f32 = 900.0;
pub const NAV_RAIL_W: f32 = 64.0;
pub const SIDEBAR_W: f32 = 412.0;
pub const RIGHT_DRAWER_W: f32 = 412.0;
pub const HEADER_H: f32 = 64.0;
pub const COMPOSER_FOOTER_H: f32 = 68.0;
pub const COMPOSER_PILL_H: f32 = 52.0;
pub const MEDIA_HUB_W: f32 = 1152.0;
pub const MEDIA_HUB_H: f32 = 812.0;
pub const MEDIA_HUB_RADIUS: f32 = 18.0;

// Dark Mode surfaces
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x16, 0x17, 0x17); // #161717
pub const BG_NAV_RAIL: Color32 = Color32::from_rgb(0x1D, 0x1F, 0x1F); // #1D1F1F
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x20, 0x22, 0x22); // #202222
pub const BG_INPUT: Color32 = Color32::from_rgb(0x24, 0x26, 0x26); // #242626
pub const BG_POPOVER: Color32 = Color32::from_rgb(0x23, 0x26, 0x26); // #232626
pub const BG_SELECTED: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x32); // #2A2F32
pub const BG_TABLE_HEADER: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x1C); // #1A1C1C
pub const BG_TABLE_ROW_ALT: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x1E); // #1B1E1E
pub const BG_SCRIM: Color32 = Color32::from_rgba_premultiplied(11, 12, 12, 184); // rgba(11,12,12,0.72)

// Status viewer surfaces
pub const BG_STATUS_VIEWER: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x0C); // #0B0C0C
pub const BG_STATUS_STAGE: Color32 = Color32::from_rgb(0x14, 0x16, 0x17); // #141617
pub const BG_STATUS_BTN: Color32 = Color32::from_rgb(0x1E, 0x20, 0x20); // #1E2020

// Active pills & accents
pub const ACTIVE_PILL_BG: Color32 = Color32::from_rgb(0x10, 0x35, 0x29); // #103529
pub const ACTIVE_PILL_TEXT: Color32 = Color32::from_rgb(0xD9, 0xFD, 0xD3); // #D9FDD3
pub const NAV_ACTIVE_BG: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 26); // rgba(255,255,255,0.10)
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x21, 0xC0, 0x63); // #21C063
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(0x00, 0xA8, 0x84); // #00A884
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x53, 0xBD, 0xEB); // #53BDEB

// Bubbles
pub const BUBBLE_OUT: Color32 = Color32::from_rgb(0x10, 0x35, 0x29); // #103529 (FigCraft dark green)
pub const BUBBLE_IN: Color32 = Color32::from_rgb(0x24, 0x26, 0x26); // #242626

// Text
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE9, 0xED, 0xEF); // #E9EDEF
pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xFA, 0xFA, 0xFA); // #FAFAFA
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x86, 0x96, 0xA0); // #8696A0
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xAE, 0xBA, 0xC1); // #AEBAC1
pub const ICON_MUTED: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 153); // rgba(255,255,255,0.60)

// Borders & Dividers
pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 26); // rgba(255,255,255,0.10)
pub const BORDER_DIVIDER_SOFT: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 20); // rgba(255,255,255,0.08)
pub const BORDER_MENU: Color32 = Color32::from_rgb(0x36, 0x39, 0x39); // #363939
pub const BORDER_MODAL: Color32 = Color32::from_rgb(0x2A, 0x2E, 0x2E); // #2A2E2E

// Light Mode Login tokens
pub const LOGIN_BG: Color32 = Color32::from_rgb(0xFC, 0xF5, 0xEB); // #FCF5EB
pub const LOGIN_CARD: Color32 = Color32::WHITE; // #FFFFFF
pub const LOGIN_BORDER: Color32 = Color32::from_rgb(0x11, 0x1B, 0x21); // #111B21
pub const LOGIN_TEXT: Color32 = Color32::from_rgb(0x11, 0x1B, 0x21); // #111B21
pub const LOGIN_SUBTEXT: Color32 = Color32::from_rgb(0x54, 0x65, 0x6F); // #54656F

pub fn apply_figcraft_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_SURFACE;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_fill = BG_INPUT;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.bg_fill = BG_INPUT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    visuals.widgets.hovered.bg_fill = BG_SELECTED;
    visuals.widgets.active.bg_fill = ACTIVE_PILL_BG;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(33, 192, 99, 70);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
    };
    ctx.set_visuals(visuals);
}
