#![allow(dead_code)]
use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, Stroke, TextureHandle, TextureOptions, Vec2,
};

use crate::theme::{avatar_pair, font_bold, BORDER_SUBGROUP_CUTOUT};

/// Applies a smooth anti-aliased circular alpha mask ONCE to a `ColorImage` before GPU upload (`F1-05`).
pub fn mask_circle_color_image(src: &ColorImage) -> ColorImage {
    let [w, h] = src.size;
    if w == 0 || h == 0 {
        return src.clone();
    }
    // Center-crop to square so non-square profile pictures never stretch.
    let side = w.min(h);
    let ox = (w - side) / 2;
    let oy = (h - side) / 2;
    let cx = side as f32 * 0.5;
    let cy = side as f32 * 0.5;
    let radius = side as f32 * 0.5 - 0.5;

    let mut pixels = vec![Color32::TRANSPARENT; side * side];
    for y in 0..side {
        let dy = (y as f32 + 0.5) - cy;
        for x in 0..side {
            let dx = (x as f32 + 0.5) - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let p = src.pixels[(oy + y) * w + (ox + x)];
                let [r, g, b, a] = p.to_srgba_unmultiplied();
                let new_a = ((a as f32) * cov).round() as u8;
                pixels[y * side + x] = Color32::from_rgba_unmultiplied(r, g, b, new_a);
            }
        }
    }
    ColorImage {
        size: [side, side],
        pixels,
    }
}

/// Applies a smooth anti-aliased rounded-square (squircle) alpha mask ONCE before GPU upload (`F1-05`).
pub fn mask_squircle_color_image(src: &ColorImage, radius_ratio: f32) -> ColorImage {
    let [w, h] = src.size;
    if w == 0 || h == 0 {
        return src.clone();
    }
    let side = w.min(h);
    let ox = (w - side) / 2;
    let oy = (h - side) / 2;
    let half = side as f32 * 0.5;
    let rad = (side as f32 * radius_ratio).clamp(0.0, half);
    let inner_half = (half - rad).max(0.0);

    let mut pixels = vec![Color32::TRANSPARENT; side * side];
    for y in 0..side {
        let py = (y as f32 + 0.5 - half).abs();
        for x in 0..side {
            let px = (x as f32 + 0.5 - half).abs();
            let qx = (px - inner_half).max(0.0);
            let qy = (py - inner_half).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() - rad;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let p = src.pixels[(oy + y) * w + (ox + x)];
                let [r, g, b, a] = p.to_srgba_unmultiplied();
                let new_a = ((a as f32) * cov).round() as u8;
                pixels[y * side + x] = Color32::from_rgba_unmultiplied(r, g, b, new_a);
            }
        }
    }
    ColorImage {
        size: [side, side],
        pixels,
    }
}

/// Uploads a pre-masked circular avatar texture ONCE (never masked per-frame).
pub fn load_circular_avatar_texture(
    ctx: &egui::Context,
    key: &str,
    image: &ColorImage,
) -> TextureHandle {
    let masked = mask_circle_color_image(image);
    ctx.load_texture(
        format!("avatar_circle_{key}"),
        masked,
        TextureOptions::LINEAR,
    )
}

/// Uploads a pre-masked squircle avatar texture ONCE.
pub fn load_squircle_avatar_texture(
    ctx: &egui::Context,
    key: &str,
    image: &ColorImage,
    radius_ratio: f32,
) -> TextureHandle {
    let masked = mask_squircle_color_image(image, radius_ratio);
    ctx.load_texture(
        format!("avatar_squircle_{key}"),
        masked,
        TextureOptions::LINEAR,
    )
}

pub fn initials_from_name(name: &str) -> String {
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

/// Paints a circular avatar at `center` with exact `diameter` (e.g. 26, 28, 40, 46, 104)
/// and optional outer ring `(stroke_width, ring_color)` (`F1-05`).
pub fn paint_circle_avatar(
    ui: &egui::Ui,
    center: Pos2,
    diameter: f32,
    name: &str,
    photo: Option<&TextureHandle>,
    ring: Option<(f32, Color32)>,
) {
    let radius = diameter * 0.5;
    let painter = ui.painter();
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    if let Some(tex) = photo {
        let rect = Rect::from_center_size(center, Vec2::splat(diameter));
        painter.image(tex.id(), rect, uv, Color32::WHITE);
    } else {
        let (bg, fg) = avatar_pair(name);
        painter.circle_filled(center, radius, bg);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            initials_from_name(name),
            font_bold((diameter * 0.36).clamp(10.0, 34.0)),
            fg,
        );
    }

    if let Some((stroke_w, ring_color)) = ring {
        painter.circle_stroke(center, radius, Stroke::new(stroke_w, ring_color));
    }
}

/// Allocates a `diameter x diameter` widget and paints a circular avatar (`F1-05`).
pub fn draw_circle_avatar(
    ui: &mut egui::Ui,
    diameter: f32,
    name: &str,
    photo: Option<&TextureHandle>,
    ring: Option<(f32, Color32)>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), egui::Sense::hover());
    paint_circle_avatar(ui, rect.center(), diameter, name, photo, ring);
    resp
}

/// Paints a squircle avatar (corner radius `r=8` or `r=12`) inside `rect` (`F1-05`).
pub fn paint_squircle_avatar(
    ui: &egui::Ui,
    rect: Rect,
    radius: f32,
    name: &str,
    photo: Option<&TextureHandle>,
) {
    let painter = ui.painter();
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(tex) = photo {
        painter.image(tex.id(), rect, uv, Color32::WHITE);
    } else {
        let (bg, fg) = avatar_pair(name);
        painter.rect_filled(rect, radius, bg);
        let dim = rect.width().min(rect.height());
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initials_from_name(name),
            font_bold((dim * 0.36).clamp(10.0, 22.0)),
            fg,
        );
    }
}

/// Paints the FigCraft stacked community subgroup avatar (`F1-05`):
/// - Top-left: `30x30` parent community squircle (`r=8`)
/// - Bottom-right: `30x30` subgroup circular avatar with `2px #2A2C2C` cutout border (`BORDER_SUBGROUP_CUTOUT`)
pub fn paint_stacked_community_avatar(
    ui: &egui::Ui,
    rect: Rect,
    parent_name: &str,
    parent_photo: Option<&TextureHandle>,
    group_name: &str,
    group_photo: Option<&TextureHandle>,
) {
    let parent_rect = Rect::from_min_size(rect.min, Vec2::splat(30.0));
    paint_squircle_avatar(ui, parent_rect, 8.0, parent_name, parent_photo);

    let sub_center = Pos2::new(rect.max.x - 15.0, rect.max.y - 15.0);
    // 2px cutout halo (#2A2C2C) separating parent squircle from subgroup circle
    ui.painter()
        .circle_filled(sub_center, 17.0, BORDER_SUBGROUP_CUTOUT);
    paint_circle_avatar(ui, sub_center, 30.0, group_name, group_photo, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circular_mask_clears_corners_and_keeps_center() {
        let img = ColorImage::new([64, 64], Color32::from_rgb(0x21, 0xC0, 0x63));
        let masked = mask_circle_color_image(&img);
        assert_eq!(masked.size, [64, 64]);
        // All 4 corners must be fully transparent
        assert_eq!(masked.pixels[0].a(), 0);
        assert_eq!(masked.pixels[63].a(), 0);
        assert_eq!(masked.pixels[63 * 64].a(), 0);
        assert_eq!(masked.pixels[63 * 64 + 63].a(), 0);
        // Center pixel must remain fully opaque
        assert_eq!(masked.pixels[32 * 64 + 32].a(), 255);
    }

    #[test]
    fn squircle_mask_crops_rectangular_image_cleanly() {
        let img = ColorImage::new([80, 40], Color32::from_rgb(0x53, 0xA6, 0xFD));
        let masked = mask_squircle_color_image(&img, 0.25);
        assert_eq!(masked.size, [40, 40]);
        assert_eq!(masked.pixels[0].a(), 0);
        assert_eq!(masked.pixels[20 * 40 + 20].a(), 255);
    }
}
