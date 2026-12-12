#![allow(dead_code)]
use eframe::egui::{self, Color32, FontFamily, FontId, RichText};

// =============================================================================
// FigCraft 1:1 Design Tokens (whatsapp-web-ui.figcraft — Desktop 1440 x 900)
// Lampiran B + docs/design-tokens.json
// =============================================================================

/// Premultiplies straight RGBA channels at compile time for `egui::Color32`.
pub const fn rgba_const(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16) + 127) / 255;
    let pg = ((g as u16 * a as u16) + 127) / 255;
    let pb = ((b as u16 * a as u16) + 127) / 255;
    Color32::from_rgba_premultiplied(pr as u8, pg as u8, pb as u8, a)
}

// -----------------------------------------------------------------------------
// Layout geometry
// -----------------------------------------------------------------------------
pub const WINDOW_DEFAULT_W: f32 = 1440.0;
pub const WINDOW_DEFAULT_H: f32 = 900.0;
pub const NAV_RAIL_W: f32 = 64.0;
pub const SIDEBAR_W: f32 = 412.0;
pub const RIGHT_DRAWER_W: f32 = 412.0;
pub const HEADER_H: f32 = 64.0;
pub const SEARCH_BAR_H: f32 = 48.0;
pub const SEARCH_PILL_W: f32 = 379.0;
pub const SEARCH_PILL_H: f32 = 40.0;
pub const FILTER_CHIPS_H: f32 = 44.0;
pub const FILTER_CHIP_H: f32 = 32.0;
pub const ARCHIVED_ROW_H: f32 = 46.0;
pub const CHAT_ROW_H: f32 = 68.0;
pub const CHAT_ROW_COMMUNITY_H: f32 = 84.0;
pub const BOTTOM_BANNER_H: f32 = 60.0;
pub const COMPOSER_FOOTER_H: f32 = 68.0;
pub const COMPOSER_PILL_H: f32 = 52.0;
pub const COMPOSER_PILL_RADIUS: f32 = 26.0;
pub const MEDIA_HUB_W: f32 = 1152.0;
pub const MEDIA_HUB_H: f32 = 812.0;
pub const MEDIA_HUB_RADIUS: f32 = 18.0;
pub const LOGIN_CARD_W: f32 = 880.0;
pub const LOGIN_CARD_RADIUS: f32 = 24.0;
pub const LOGIN_QR_SIZE: f32 = 240.0;
pub const CALENDAR_POPOVER_W: f32 = 316.0;
pub const CALENDAR_POPOVER_H: f32 = 284.0;
pub const CHAT_MENU_POPOVER_W: f32 = 248.0;
pub const LABEL_DROPDOWN_W: f32 = 224.0;
pub const STATUS_STAGE_W: f32 = 460.0;
pub const STATUS_STAGE_H: f32 = 840.0;

// -----------------------------------------------------------------------------
// Dark Mode surfaces
// -----------------------------------------------------------------------------
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x16, 0x17, 0x17); // #161717
pub const BG_NAV_RAIL: Color32 = Color32::from_rgb(0x1D, 0x1F, 0x1F); // #1D1F1F
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x20, 0x22, 0x22); // #202222
pub const BG_INPUT: Color32 = Color32::from_rgb(0x24, 0x26, 0x26); // #242626
pub const BG_POPOVER: Color32 = Color32::from_rgb(0x23, 0x26, 0x26); // #232626
pub const BG_SELECTED: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2A); // #2A2A2A (netral)
pub const BG_TABLE_HEADER: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x1C); // #1A1C1C
pub const BG_TABLE_ROW_ALT: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x1E); // #1B1E1E
pub const BG_MEDIA_CARD: Color32 = Color32::from_rgb(0x1F, 0x22, 0x22); // #1F2222
pub const BG_DOC_CARD: Color32 = Color32::from_rgb(0x18, 0x22, 0x29); // #182229
pub const BG_DATE_PILL_ALT: Color32 = Color32::from_rgb(0x1D, 0x22, 0x25); // #1D2225
pub const BG_STATUS_VIEWER: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x0C); // #0B0C0C
pub const BG_STATUS_STAGE: Color32 = Color32::from_rgb(0x14, 0x16, 0x17); // #141617
pub const BG_STATUS_BTN: Color32 = Color32::from_rgb(0x1E, 0x20, 0x20); // #1E2020
pub const BG_STATUS_CANVAS: Color32 = Color32::from_rgb(0x1A, 0x1D, 0x1F); // #1A1D1F
pub const BG_STATUS_FOOTER: Color32 = Color32::from_rgb(0x12, 0x14, 0x15); // #121415
pub const BG_STATUS_PILL: Color32 = Color32::from_rgb(0x20, 0x24, 0x26); // #202426

// Bubbles
pub const BUBBLE_OUT: Color32 = Color32::from_rgb(0x10, 0x35, 0x29); // #103529
pub const BUBBLE_IN: Color32 = Color32::from_rgb(0x24, 0x26, 0x26); // #242626

// -----------------------------------------------------------------------------
// Overlays (Lampiran B)
// -----------------------------------------------------------------------------
pub const BG_SELECTED_OVERLAY: Color32 = rgba_const(255, 255, 255, 26); // white @ 0.10
pub const BG_HOVER_SUBTLE: Color32 = rgba_const(255, 255, 255, 15); // white @ 0.06
pub const BG_QUOTE_IN: Color32 = rgba_const(0, 0, 0, 51); // black @ 0.20
pub const BG_SCRIM: Color32 = rgba_const(11, 12, 12, 184); // rgba(11,12,12,0.72)
pub const NAV_ACTIVE_BG: Color32 = BG_SELECTED_OVERLAY;

// -----------------------------------------------------------------------------
// Borders & Dividers
// -----------------------------------------------------------------------------
pub const BORDER_SUBTLE: Color32 = rgba_const(255, 255, 255, 26); // white @ 0.10
pub const BORDER_DIVIDER_SOFT: Color32 = rgba_const(255, 255, 255, 20); // white @ 0.08
pub const BORDER_MENU: Color32 = Color32::from_rgb(0x36, 0x39, 0x39); // #363939
pub const BORDER_MODAL: Color32 = Color32::from_rgb(0x2A, 0x2E, 0x2E); // #2A2E2E
pub const BORDER_DRAWER: Color32 = Color32::from_rgb(0x2B, 0x2E, 0x2E); // #2B2E2E
pub const BORDER_AVATAR_RING: Color32 = Color32::from_rgb(0x75, 0x77, 0x78); // #757778
pub const BORDER_SUBGROUP_CUTOUT: Color32 = Color32::from_rgb(0x2A, 0x2C, 0x2C); // #2A2C2C
pub const BORDER_LIGHT_QR: Color32 = Color32::from_rgb(0xE9, 0xED, 0xEF); // #E9EDEF

// -----------------------------------------------------------------------------
// Brand & Semantic accents (D4: ACCENT_GREEN vs BRAND_WA_GREEN)
// -----------------------------------------------------------------------------
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x21, 0xC0, 0x63); // #21C063
pub const BRAND_WA_GREEN: Color32 = Color32::from_rgb(0x25, 0xD3, 0x66); // #25D366
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(0x00, 0xA8, 0x84); // #00A884
pub const BRAND_TEAL_DARK: Color32 = Color32::from_rgb(0x00, 0x80, 0x69); // #008069
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x53, 0xBD, 0xEB); // #53BDEB
pub const ACCENT_DANGER: Color32 = Color32::from_rgb(0xF1, 0x5C, 0x6D); // #F15C6D
pub const ACTIVE_PILL_BG: Color32 = Color32::from_rgb(0x10, 0x35, 0x29); // #103529
pub const ACTIVE_PILL_TEXT: Color32 = Color32::from_rgb(0xD9, 0xFD, 0xD3); // #D9FDD3

// -----------------------------------------------------------------------------
// Text
// -----------------------------------------------------------------------------
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xFA, 0xFA, 0xFA); // #FAFAFA (netral)
pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xFA, 0xFA, 0xFA); // #FAFAFA
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x95, 0x95, 0x95); // #959595 (netral, bukan warisan teal)
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xBD, 0xBD, 0xBD); // #BDBDBD (netral)
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x75, 0x75, 0x75); // #757575 (netral)
pub const TEXT_SNIPPET: Color32 = Color32::from_rgb(0xD6, 0xD6, 0xD6); // #D6D6D6 (netral)
pub const TEXT_CAL_OVERFLOW: Color32 = Color32::from_rgb(0x3B, 0x4A, 0x54); // #3B4A54
pub const ICON_MUTED: Color32 = Color32::from_rgb(0x95, 0x95, 0x95); // #959595 ikon nonaktif

// -----------------------------------------------------------------------------
// Light Mode Login tokens
// -----------------------------------------------------------------------------
pub const LOGIN_BG: Color32 = Color32::from_rgb(0xFC, 0xF5, 0xEB); // #FCF5EB
pub const LOGIN_CARD: Color32 = Color32::WHITE; // #FFFFFF
pub const LOGIN_BORDER: Color32 = Color32::from_rgb(0x11, 0x1B, 0x21); // #111B21
pub const LOGIN_TEXT: Color32 = Color32::from_rgb(0x11, 0x1B, 0x21); // #111B21
pub const LOGIN_SUBTEXT: Color32 = Color32::from_rgb(0x54, 0x65, 0x6F); // #54656F

// -----------------------------------------------------------------------------
// Document file type badges (Lampiran B)
// -----------------------------------------------------------------------------
pub const BADGE_DOCX: Color32 = Color32::from_rgb(0x2B, 0x57, 0x9A); // #2B579A
pub const BADGE_PDF: Color32 = Color32::from_rgb(0xD9, 0x30, 0x25); // #D93025
pub const BADGE_XLS: Color32 = Color32::from_rgb(0x1E, 0x7E, 0x34); // #1E7E34
pub const BADGE_PPT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06); // #D97706

// -----------------------------------------------------------------------------
// Avatar color pairs (bg, fg) — Lampiran B
// -----------------------------------------------------------------------------
pub const AVATAR_PAIRS: [(Color32, Color32); 8] = [
    (
        Color32::from_rgb(0x09, 0x26, 0x42),
        Color32::from_rgb(0x53, 0xA6, 0xFD),
    ),
    (
        Color32::from_rgb(0x35, 0x27, 0x1E),
        Color32::from_rgb(0xDB, 0xA6, 0x85),
    ),
    (
        Color32::from_rgb(0x35, 0x27, 0x1E),
        Color32::from_rgb(0xFF, 0xD2, 0x79),
    ),
    (
        Color32::from_rgb(0x35, 0x22, 0x1E),
        Color32::from_rgb(0xFC, 0x97, 0x75),
    ),
    (
        Color32::from_rgb(0x24, 0x24, 0x47),
        Color32::from_rgb(0xA7, 0x91, 0xFF),
    ),
    (
        Color32::from_rgb(0x09, 0x2C, 0x3D),
        Color32::from_rgb(0x53, 0xBD, 0xEB),
    ),
    (
        Color32::from_rgb(0x36, 0x19, 0x2A),
        Color32::from_rgb(0xFF, 0x72, 0xA1),
    ),
    (
        Color32::from_rgb(0x10, 0x35, 0x29),
        Color32::from_rgb(0x25, 0xD3, 0x66),
    ),
];

pub fn avatar_pair(seed: &str) -> (Color32, Color32) {
    let hash = seed.bytes().fold(2166136261u32, |acc, b| {
        acc.wrapping_mul(16777619) ^ (b as u32)
    });
    AVATAR_PAIRS[(hash as usize) % AVATAR_PAIRS.len()]
}

pub fn file_badge_color(ext: &str) -> Color32 {
    match ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "doc" | "docx" | "odt" | "rtf" => BADGE_DOCX,
        "pdf" => BADGE_PDF,
        "xls" | "xlsx" | "csv" | "ods" => BADGE_XLS,
        "ppt" | "pptx" | "odp" => BADGE_PPT,
        _ => ACCENT_TEAL,
    }
}

// =============================================================================
// Bundled Inter 4-Weight Typography + Color Emoji Fallback (F1-02)
// =============================================================================

const INTER_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

const FAMILY_INTER_MEDIUM: &str = "inter_medium";
const FAMILY_INTER_SEMIBOLD: &str = "inter_semibold";
const FAMILY_INTER_BOLD: &str = "inter_bold";

/// Installs bundled Inter (Regular/Medium/SemiBold/Bold) plus system color emoji & symbol fallbacks.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    fonts.font_data.insert(
        "inter_regular".to_string(),
        egui::FontData::from_static(INTER_REGULAR_TTF).into(),
    );
    fonts.font_data.insert(
        "inter_medium".to_string(),
        egui::FontData::from_static(INTER_MEDIUM_TTF).into(),
    );
    fonts.font_data.insert(
        "inter_semibold".to_string(),
        egui::FontData::from_static(INTER_SEMIBOLD_TTF).into(),
    );
    fonts.font_data.insert(
        "inter_bold".to_string(),
        egui::FontData::from_static(INTER_BOLD_TTF).into(),
    );

    // Load optional OS emoji & symbol fallback fonts. Bundled Twemoji
    // sprites (ui::emoji, issue 6) are the primary emoji rendering;
    // this OS fallback only covers sequences newer than the bundled
    // set, symbols, and the composer text field (plain egui text).
    let fallback_candidates: &[(&str, &str)] = &[
        ("win_segoe_emoji", "C:\\Windows\\Fonts\\seguiemj.ttf"),
        ("win_segoe_sym", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("win_segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        (
            "linux_noto_emoji",
            "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        ),
        (
            "linux_noto_sym",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        ),
        (
            "linux_dejavu",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ),
    ];

    let mut fallbacks: Vec<String> = Vec::new();
    for (name, path) in fallback_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                (*name).to_string(),
                egui::FontData::from_owned(bytes).into(),
            );
            fallbacks.push((*name).to_string());
        }
    }

    // Keep egui's built-in emoji/icon fallback at the tail if present.
    let existing_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let build_stack = |primary: &str| -> Vec<String> {
        let mut stack = Vec::with_capacity(1 + fallbacks.len() + existing_prop.len());
        stack.push(primary.to_string());
        stack.extend(fallbacks.iter().cloned());
        for f in &existing_prop {
            if !stack.contains(f) {
                stack.push(f.clone());
            }
        }
        stack
    };

    fonts
        .families
        .insert(FontFamily::Proportional, build_stack("inter_regular"));
    fonts.families.insert(
        FontFamily::Name(FAMILY_INTER_MEDIUM.into()),
        build_stack("inter_medium"),
    );
    fonts.families.insert(
        FontFamily::Name(FAMILY_INTER_SEMIBOLD.into()),
        build_stack("inter_semibold"),
    );
    fonts.families.insert(
        FontFamily::Name(FAMILY_INTER_BOLD.into()),
        build_stack("inter_bold"),
    );

    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        for fb in &fallbacks {
            if !mono.contains(fb) {
                mono.push(fb.clone());
            }
        }
    }

    ctx.set_fonts(fonts);
}

#[inline]
pub fn font_regular(size: f32) -> FontId {
    FontId::new(size.clamp(10.0, 48.0), FontFamily::Proportional)
}

#[inline]
pub fn font_medium(size: f32) -> FontId {
    FontId::new(
        size.clamp(10.0, 48.0),
        FontFamily::Name(FAMILY_INTER_MEDIUM.into()),
    )
}

#[inline]
pub fn font_semibold(size: f32) -> FontId {
    FontId::new(
        size.clamp(10.0, 48.0),
        FontFamily::Name(FAMILY_INTER_SEMIBOLD.into()),
    )
}

#[inline]
pub fn font_bold(size: f32) -> FontId {
    FontId::new(
        size.clamp(10.0, 48.0),
        FontFamily::Name(FAMILY_INTER_BOLD.into()),
    )
}

#[inline]
pub fn rich_regular(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(font_regular(size)).color(color)
}

#[inline]
pub fn rich_medium(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(font_medium(size)).color(color)
}

#[inline]
pub fn rich_semibold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(font_semibold(size)).color(color)
}

#[inline]
pub fn rich_bold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(font_bold(size)).color(color)
}

/// Animation duration tokens (seconds), WhatsApp-like motion spec:
/// ease-out, no bounce, 120-200 ms. See docs/DEVIATIONS.md DEV-09.
pub const ANIM_FAST: f32 = 0.12;
pub const ANIM_BASE: f32 = 0.16;
pub const ANIM_SLOW: f32 = 0.20;
pub const ANIM_POPOVER: f32 = 0.14;
pub const ANIM_TRAY: f32 = 0.18;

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
    // WhatsApp-like thin floating scrollbars that do not shift layout.
    ctx.style_mut(|style| {
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.spacing.scroll.bar_outer_margin = 2.0;
        style.spacing.scroll.handle_min_length = 32.0;
        style.spacing.scroll.floating = true;
        style.spacing.scroll.floating_allocated_width = 0.0;
        style.spacing.scroll.floating_width = 6.0;
        // egui built-in widget animations (hover etc.) at WhatsApp pace.
        style.animation_time = 0.12;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn parse_hex_rgb(hex: &str) -> Color32 {
        let s = hex.trim().trim_start_matches('#');
        assert_eq!(s.len(), 6, "Expected 6-char hex color, got {hex}");
        let r = u8::from_str_radix(&s[0..2], 16).unwrap();
        let g = u8::from_str_radix(&s[2..4], 16).unwrap();
        let b = u8::from_str_radix(&s[4..6], 16).unwrap();
        Color32::from_rgb(r, g, b)
    }

    #[test]
    fn theme_tokens_match_design_tokens_json() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let tokens_path = manifest_dir
            .join("..")
            .join("..")
            .join("docs")
            .join("design-tokens.json");
        let raw = std::fs::read_to_string(&tokens_path)
            .unwrap_or_else(|e| panic!("Failed to read {}: {e}", tokens_path.display()));
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("valid design-tokens.json");

        // Geometry checks
        let geo = &doc["geometry"];
        assert_eq!(
            WINDOW_DEFAULT_W as f64,
            geo["window_default_w"].as_f64().unwrap()
        );
        assert_eq!(
            WINDOW_DEFAULT_H as f64,
            geo["window_default_h"].as_f64().unwrap()
        );
        assert_eq!(NAV_RAIL_W as f64, geo["nav_rail_w"].as_f64().unwrap());
        assert_eq!(SIDEBAR_W as f64, geo["sidebar_w"].as_f64().unwrap());
        assert_eq!(
            RIGHT_DRAWER_W as f64,
            geo["right_drawer_w"].as_f64().unwrap()
        );
        assert_eq!(HEADER_H as f64, geo["header_h"].as_f64().unwrap());
        assert_eq!(SEARCH_PILL_W as f64, geo["search_pill_w"].as_f64().unwrap());
        assert_eq!(SEARCH_PILL_H as f64, geo["search_pill_h"].as_f64().unwrap());
        assert_eq!(FILTER_CHIP_H as f64, geo["filter_chip_h"].as_f64().unwrap());
        assert_eq!(
            ARCHIVED_ROW_H as f64,
            geo["archived_row_h"].as_f64().unwrap()
        );
        assert_eq!(CHAT_ROW_H as f64, geo["chat_row_h"].as_f64().unwrap());
        assert_eq!(
            CHAT_ROW_COMMUNITY_H as f64,
            geo["chat_row_community_h"].as_f64().unwrap()
        );
        assert_eq!(
            BOTTOM_BANNER_H as f64,
            geo["bottom_banner_h"].as_f64().unwrap()
        );
        assert_eq!(
            COMPOSER_FOOTER_H as f64,
            geo["composer_footer_h"].as_f64().unwrap()
        );
        assert_eq!(
            COMPOSER_PILL_H as f64,
            geo["composer_pill_h"].as_f64().unwrap()
        );
        assert_eq!(
            COMPOSER_PILL_RADIUS as f64,
            geo["composer_pill_radius"].as_f64().unwrap()
        );
        assert_eq!(MEDIA_HUB_W as f64, geo["media_hub_w"].as_f64().unwrap());
        assert_eq!(MEDIA_HUB_H as f64, geo["media_hub_h"].as_f64().unwrap());
        assert_eq!(
            MEDIA_HUB_RADIUS as f64,
            geo["media_hub_radius"].as_f64().unwrap()
        );
        assert_eq!(LOGIN_CARD_W as f64, geo["login_card_w"].as_f64().unwrap());
        assert_eq!(
            LOGIN_CARD_RADIUS as f64,
            geo["login_card_radius"].as_f64().unwrap()
        );
        assert_eq!(LOGIN_QR_SIZE as f64, geo["login_qr_size"].as_f64().unwrap());
        assert_eq!(
            CALENDAR_POPOVER_W as f64,
            geo["calendar_popover_w"].as_f64().unwrap()
        );
        assert_eq!(
            CALENDAR_POPOVER_H as f64,
            geo["calendar_popover_h"].as_f64().unwrap()
        );
        assert_eq!(
            CHAT_MENU_POPOVER_W as f64,
            geo["chat_menu_popover_w"].as_f64().unwrap()
        );
        assert_eq!(
            LABEL_DROPDOWN_W as f64,
            geo["label_dropdown_w"].as_f64().unwrap()
        );
        assert_eq!(
            STATUS_STAGE_W as f64,
            geo["status_stage_w"].as_f64().unwrap()
        );
        assert_eq!(
            STATUS_STAGE_H as f64,
            geo["status_stage_h"].as_f64().unwrap()
        );

        // Surfaces
        let surf = &doc["colors"]["surfaces"];
        assert_eq!(
            BG_SURFACE,
            parse_hex_rgb(surf["BG_SURFACE"].as_str().unwrap())
        );
        assert_eq!(
            BG_NAV_RAIL,
            parse_hex_rgb(surf["BG_NAV_RAIL"].as_str().unwrap())
        );
        assert_eq!(
            BG_ELEVATED,
            parse_hex_rgb(surf["BG_ELEVATED"].as_str().unwrap())
        );
        assert_eq!(BG_INPUT, parse_hex_rgb(surf["BG_INPUT"].as_str().unwrap()));
        assert_eq!(
            BG_POPOVER,
            parse_hex_rgb(surf["BG_POPOVER"].as_str().unwrap())
        );
        assert_eq!(
            BG_SELECTED,
            parse_hex_rgb(surf["BG_SELECTED"].as_str().unwrap())
        );
        assert_eq!(
            BG_TABLE_HEADER,
            parse_hex_rgb(surf["BG_TABLE_HEADER"].as_str().unwrap())
        );
        assert_eq!(
            BG_TABLE_ROW_ALT,
            parse_hex_rgb(surf["BG_TABLE_ROW_ALT"].as_str().unwrap())
        );
        assert_eq!(
            BG_MEDIA_CARD,
            parse_hex_rgb(surf["BG_MEDIA_CARD"].as_str().unwrap())
        );
        assert_eq!(
            BG_DOC_CARD,
            parse_hex_rgb(surf["BG_DOC_CARD"].as_str().unwrap())
        );
        assert_eq!(
            BG_DATE_PILL_ALT,
            parse_hex_rgb(surf["BG_DATE_PILL_ALT"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_VIEWER,
            parse_hex_rgb(surf["BG_STATUS_VIEWER"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_STAGE,
            parse_hex_rgb(surf["BG_STATUS_STAGE"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_BTN,
            parse_hex_rgb(surf["BG_STATUS_BTN"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_CANVAS,
            parse_hex_rgb(surf["BG_STATUS_CANVAS"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_FOOTER,
            parse_hex_rgb(surf["BG_STATUS_FOOTER"].as_str().unwrap())
        );
        assert_eq!(
            BG_STATUS_PILL,
            parse_hex_rgb(surf["BG_STATUS_PILL"].as_str().unwrap())
        );
        assert_eq!(
            BUBBLE_OUT,
            parse_hex_rgb(surf["BUBBLE_OUT"].as_str().unwrap())
        );
        assert_eq!(
            BUBBLE_IN,
            parse_hex_rgb(surf["BUBBLE_IN"].as_str().unwrap())
        );

        // Borders
        let bord = &doc["colors"]["borders"];
        assert_eq!(
            BORDER_MENU,
            parse_hex_rgb(bord["BORDER_MENU"].as_str().unwrap())
        );
        assert_eq!(
            BORDER_MODAL,
            parse_hex_rgb(bord["BORDER_MODAL"].as_str().unwrap())
        );
        assert_eq!(
            BORDER_DRAWER,
            parse_hex_rgb(bord["BORDER_DRAWER"].as_str().unwrap())
        );
        assert_eq!(
            BORDER_AVATAR_RING,
            parse_hex_rgb(bord["BORDER_AVATAR_RING"].as_str().unwrap())
        );
        assert_eq!(
            BORDER_SUBGROUP_CUTOUT,
            parse_hex_rgb(bord["BORDER_SUBGROUP_CUTOUT"].as_str().unwrap())
        );
        assert_eq!(
            BORDER_LIGHT_QR,
            parse_hex_rgb(bord["BORDER_LIGHT_QR"].as_str().unwrap())
        );

        // Brand & semantic
        let brand = &doc["colors"]["brand_semantic"];
        assert_eq!(
            ACCENT_GREEN,
            parse_hex_rgb(brand["ACCENT_GREEN"].as_str().unwrap())
        );
        assert_eq!(
            BRAND_WA_GREEN,
            parse_hex_rgb(brand["BRAND_WA_GREEN"].as_str().unwrap())
        );
        assert_eq!(
            ACCENT_TEAL,
            parse_hex_rgb(brand["ACCENT_TEAL"].as_str().unwrap())
        );
        assert_eq!(
            BRAND_TEAL_DARK,
            parse_hex_rgb(brand["BRAND_TEAL_DARK"].as_str().unwrap())
        );
        assert_eq!(
            ACCENT_BLUE,
            parse_hex_rgb(brand["ACCENT_BLUE"].as_str().unwrap())
        );
        assert_eq!(
            ACCENT_DANGER,
            parse_hex_rgb(brand["ACCENT_DANGER"].as_str().unwrap())
        );
        assert_eq!(
            ACTIVE_PILL_BG,
            parse_hex_rgb(brand["ACTIVE_PILL_BG"].as_str().unwrap())
        );
        assert_eq!(
            ACTIVE_PILL_TEXT,
            parse_hex_rgb(brand["ACTIVE_PILL_TEXT"].as_str().unwrap())
        );

        // Text
        let txt = &doc["colors"]["text"];
        assert_eq!(
            TEXT_PRIMARY,
            parse_hex_rgb(txt["TEXT_PRIMARY"].as_str().unwrap())
        );
        assert_eq!(
            TEXT_BRIGHT,
            parse_hex_rgb(txt["TEXT_BRIGHT"].as_str().unwrap())
        );
        assert_eq!(
            TEXT_SECONDARY,
            parse_hex_rgb(txt["TEXT_SECONDARY"].as_str().unwrap())
        );
        assert_eq!(
            TEXT_MUTED,
            parse_hex_rgb(txt["TEXT_MUTED"].as_str().unwrap())
        );
        assert_eq!(TEXT_DIM, parse_hex_rgb(txt["TEXT_DIM"].as_str().unwrap()));
        assert_eq!(
            TEXT_SNIPPET,
            parse_hex_rgb(txt["TEXT_SNIPPET"].as_str().unwrap())
        );
        assert_eq!(
            TEXT_CAL_OVERFLOW,
            parse_hex_rgb(txt["TEXT_CAL_OVERFLOW"].as_str().unwrap())
        );

        // Login light
        let login = &doc["colors"]["login_light"];
        assert_eq!(LOGIN_BG, parse_hex_rgb(login["LOGIN_BG"].as_str().unwrap()));
        assert_eq!(
            LOGIN_CARD,
            parse_hex_rgb(login["LOGIN_CARD"].as_str().unwrap())
        );
        assert_eq!(
            LOGIN_BORDER,
            parse_hex_rgb(login["LOGIN_BORDER"].as_str().unwrap())
        );
        assert_eq!(
            LOGIN_TEXT,
            parse_hex_rgb(login["LOGIN_TEXT"].as_str().unwrap())
        );
        assert_eq!(
            LOGIN_SUBTEXT,
            parse_hex_rgb(login["LOGIN_SUBTEXT"].as_str().unwrap())
        );

        // File badges
        let badges = &doc["colors"]["file_badges"];
        assert_eq!(BADGE_DOCX, parse_hex_rgb(badges["DOCX"].as_str().unwrap()));
        assert_eq!(BADGE_PDF, parse_hex_rgb(badges["PDF"].as_str().unwrap()));
        assert_eq!(BADGE_XLS, parse_hex_rgb(badges["XLS"].as_str().unwrap()));
        assert_eq!(BADGE_PPT, parse_hex_rgb(badges["PPT"].as_str().unwrap()));

        // Avatar pairs
        let pairs = doc["colors"]["avatar_pairs"].as_array().unwrap();
        assert_eq!(pairs.len(), AVATAR_PAIRS.len());
        for (i, item) in pairs.iter().enumerate() {
            assert_eq!(
                AVATAR_PAIRS[i].0,
                parse_hex_rgb(item["bg"].as_str().unwrap()),
                "avatar_pairs[{i}].bg mismatch"
            );
            assert_eq!(
                AVATAR_PAIRS[i].1,
                parse_hex_rgb(item["fg"].as_str().unwrap()),
                "avatar_pairs[{i}].fg mismatch"
            );
        }
    }

    #[test]
    fn bundled_inter_four_weights_configure_cleanly() {
        assert!(INTER_REGULAR_TTF.len() > 10_000);
        assert!(INTER_MEDIUM_TTF.len() > 10_000);
        assert!(INTER_SEMIBOLD_TTF.len() > 10_000);
        assert!(INTER_BOLD_TTF.len() > 10_000);

        let ctx = egui::Context::default();
        configure_fonts(&ctx);

        assert_eq!(font_regular(13.0).size, 13.0);
        assert_eq!(font_medium(15.0).size, 15.0);
        assert_eq!(font_semibold(16.0).size, 16.0);
        assert_eq!(font_bold(22.0).size, 22.0);
    }
}
