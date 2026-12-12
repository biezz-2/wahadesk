use chrono::{Local, TimeZone};
use eframe::egui;
use qrcode::{Color as QrColor, QrCode};

use crate::theme::{BG_INPUT, BG_SELECTED, BG_SURFACE, BUBBLE_IN, BUBBLE_OUT, TEXT_SECONDARY};

// Compatibility aliases mapped 1:1 to FigCraft tokens
pub(crate) const BG_SIDEBAR: egui::Color32 = BG_SURFACE;
pub(crate) const BG_CHAT_CANVAS: egui::Color32 = BG_SURFACE;
pub(crate) const BG_HEADER: egui::Color32 = BG_INPUT;
pub(crate) const BG_CHAT_SELECTED: egui::Color32 = BG_SELECTED;
pub(crate) const BG_BUBBLE_OUT: egui::Color32 = BUBBLE_OUT;
pub(crate) const BG_BUBBLE_IN: egui::Color32 = BUBBLE_IN;
pub(crate) const TEXT_MUTED: egui::Color32 = TEXT_SECONDARY;

pub(crate) fn build_qr_texture(ctx: &egui::Context, qr_raw: &str) -> Option<egui::TextureHandle> {
    let code = QrCode::new(qr_raw.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4usize;
    let scale = 6usize;
    let total = (width + quiet * 2) * scale;

    let mut pixels = vec![egui::Color32::WHITE; total * total];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == QrColor::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        pixels[py * total + px] = egui::Color32::BLACK;
                    }
                }
            }
        }
    }

    let image = egui::ColorImage {
        size: [total, total],
        pixels,
    };
    Some(ctx.load_texture("wahadesk_qr_visual", image, egui::TextureOptions::NEAREST))
}

pub(crate) fn format_short_time_with_today(ts: i64, today: chrono::NaiveDate) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let d = dt.date_naive();
    if d == today {
        dt.format("%H:%M").to_string()
    } else if (today - d).num_days() == 1 {
        "Kemarin".to_string()
    } else {
        dt.format("%d/%m/%y").to_string()
    }
}

pub(crate) fn sender_name_color(seed: &str) -> egui::Color32 {
    const COLORS: [egui::Color32; 6] = [
        egui::Color32::from_rgb(233, 150, 122), // warm coral
        egui::Color32::from_rgb(83, 189, 235),  // sky blue
        egui::Color32::from_rgb(37, 211, 102),  // whatsapp green
        egui::Color32::from_rgb(229, 130, 178), // rose pink
        egui::Color32::from_rgb(245, 195, 75),  // amber gold
        egui::Color32::from_rgb(165, 148, 249), // soft violet
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    COLORS[hash % COLORS.len()]
}

pub(crate) fn avatar_color(seed: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 6] = [
        egui::Color32::from_rgb(0, 128, 105),
        egui::Color32::from_rgb(42, 117, 179),
        egui::Color32::from_rgb(138, 79, 158),
        egui::Color32::from_rgb(186, 104, 60),
        egui::Color32::from_rgb(56, 142, 142),
        egui::Color32::from_rgb(120, 110, 180),
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()]
}

pub(crate) fn initials_from_name(name: &str) -> String {
    let clean = name.split('@').next().unwrap_or(name).trim();
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{a}{b}").to_uppercase()
    } else {
        clean.chars().take(2).collect::<String>().to_uppercase()
    }
}

pub(crate) fn draw_avatar(ui: &mut egui::Ui, name: &str, radius: f32) {
    draw_avatar_or_photo(ui, name, radius, None);
}

pub(crate) fn draw_avatar_or_photo(
    ui: &mut egui::Ui,
    name: &str,
    radius: f32,
    photo: Option<&egui::TextureHandle>,
) {
    let size = egui::vec2(radius * 2.0, radius * 2.0);
    if let Some(tex) = photo {
        ui.add(egui::Image::new(tex).fit_to_exact_size(size));
    } else {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), radius, avatar_color(name));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initials_from_name(name),
            egui::FontId::proportional(radius * 0.78),
            egui::Color32::WHITE,
        );
    }
}

pub(crate) fn truncate_preview(s: &str, max_chars: usize) -> String {
    let single_line = s.replace('\n', " ");
    let mut chars = single_line.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}...")
    } else {
        out
    }
}
