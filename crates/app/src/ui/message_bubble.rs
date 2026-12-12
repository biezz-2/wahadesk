use chrono::{Local, NaiveDate, TimeZone};
use eframe::egui;
use wahadesk_core::{Message, MessageDirection};

use crate::theme::*;
use crate::ui::emoji::{contains_emoji, layout_inline_cached, paint_inline, SpanKind};
use crate::ui::icons::{paint_icon, Icon};

/// Bubble inner padding (WhatsApp: 10px horizontal, 7px vertical).
pub const BUBBLE_PAD_X: f32 = 10.0;
pub const BUBBLE_PAD_Y: f32 = 7.0;
/// Hard cap for a bubble (66% of the canvas, at most this many px).
pub const BUBBLE_MAX_W: f32 = 620.0;
/// Minimum bubble *content* width (padding excluded).
pub const BUBBLE_MIN_CONTENT_W: f32 = 56.0;
/// Gap kept between the last text row and the floating timestamp cluster.
pub const META_GAP: f32 = 8.0;
/// Height reserved when the timestamp drops to its own right-aligned row.
pub const META_ROW_H: f32 = 13.0;

/// Where the timestamp + ack + star cluster sits inside a bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaPlacement {
    /// Floating at the bottom-right, on the same line as the last text row.
    Float,
    /// Own row under the content, right-aligned (last row too full).
    Drop,
}

/// Pure bubble-width decision (no fonts, unit-testable).
///
/// `widest_row`/`last_row` are measured text row widths at the wrap cap,
/// `other_w` is the widest non-text element (sender header, quote, media,
/// document card), `meta_w` the timestamp cluster width and
/// `max_content_w` the content cap (bubble cap minus padding).
/// Returns `(content_width, placement)`. WhatsApp behaviour: the bubble
/// hugs the widest row; it widens just enough for the timestamp to float
/// beside a short last row, and only drops the timestamp to its own row
/// when even the maximum width cannot fit it beside the last row.
pub fn bubble_content_width(
    widest_row: f32,
    last_row: f32,
    meta_w: f32,
    other_w: f32,
    max_content_w: f32,
) -> (f32, MetaPlacement) {
    let max_w = max_content_w.max(BUBBLE_MIN_CONTENT_W);
    let base = widest_row.max(other_w).clamp(BUBBLE_MIN_CONTENT_W, max_w);
    let float_need = last_row + META_GAP + meta_w;
    if float_need <= base {
        (base, MetaPlacement::Float)
    } else if float_need <= max_w {
        (float_need.max(base), MetaPlacement::Float)
    } else {
        (base, MetaPlacement::Drop)
    }
}

/// Measure the widest line of `text` with the real font (no wrapping).
pub fn measure_text_width(ctx: &egui::Context, text: &str, font: egui::FontId) -> f32 {
    text.lines()
        .map(|line| {
            ctx.fonts(|f| f.layout_no_wrap(line.to_owned(), font.clone(), egui::Color32::WHITE))
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
}

/// Result of laying text out wrapped at a maximum width.
#[derive(Debug, Clone, Copy, Default)]
pub struct WrappedMeasure {
    pub widest_row: f32,
    pub last_row: f32,
    pub rows: usize,
    pub height: f32,
}

/// Lay `text` out with the real font wrapped at `max_w` and report row
/// widths. This replaces the old `chars * 7.6` estimate, so emoji, CJK,
/// URLs and very long words measure (and therefore wrap) like WhatsApp.
pub fn measure_wrapped_text(
    ctx: &egui::Context,
    text: &str,
    font: egui::FontId,
    max_w: f32,
) -> WrappedMeasure {
    if text.is_empty() {
        return WrappedMeasure::default();
    }
    // Emoji messages measure with the sprite layout so bubble width,
    // wrapping and the floating timestamp match what is painted.
    if contains_emoji(text) {
        let layout = layout_inline_cached(
            ctx,
            &[(text.to_string(), SpanKind::Text)],
            font,
            max_w.max(24.0),
        );
        return WrappedMeasure {
            widest_row: layout.widest,
            last_row: layout.last,
            rows: layout.rows.len(),
            height: layout.height,
        };
    }
    let galley =
        ctx.fonts(|f| f.layout(text.to_owned(), font, egui::Color32::WHITE, max_w.max(24.0)));
    let mut widest = 0.0_f32;
    let mut last = 0.0_f32;
    for row in &galley.rows {
        let w = row.rect.width();
        widest = widest.max(w);
        last = w;
    }
    WrappedMeasure {
        widest_row: widest,
        last_row: last,
        rows: galley.rows.len(),
        height: galley.size().y,
    }
}

/// Truncate `text` with an ellipsis so it fits `max_w` at `font`
/// (pixel-based, not character-count-based).
pub fn ellipsis_to_width(
    ctx: &egui::Context,
    text: &str,
    font: egui::FontId,
    max_w: f32,
) -> String {
    if max_w <= 8.0 {
        return "…".to_string();
    }
    if measure_text_width(ctx, text, font.clone()) <= max_w {
        return text.to_string();
    }
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0usize, bounds.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand = format!("{}…", &text[..bounds[mid - 1]]);
        if measure_text_width(ctx, &cand, font.clone()) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        format!("{}…", text[..bounds[lo - 1]].trim_end())
    }
}

/// Truncate `text` (with ellipsis) so it wraps to at most `max_rows`
/// rows at `max_w`. Used for the quote card (2 rows max).
pub fn truncate_to_max_rows(
    ctx: &egui::Context,
    text: &str,
    font: egui::FontId,
    max_w: f32,
    max_rows: usize,
) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if measure_wrapped_text(ctx, &flat, font.clone(), max_w).rows <= max_rows {
        return flat;
    }
    let bounds: Vec<usize> = flat.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0usize, bounds.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand = format!("{}…", &flat[..bounds[mid - 1]]);
        if measure_wrapped_text(ctx, &cand, font.clone(), max_w).rows <= max_rows {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        format!("{}…", flat[..bounds[lo - 1]].trim_end())
    }
}

/// Width of the timestamp cluster: [star] time [ack ticks].
pub fn meta_cluster_width(ctx: &egui::Context, time_str: &str, is_out: bool, starred: bool) -> f32 {
    let mut w = measure_text_width(ctx, time_str, font_regular(10.5));
    if is_out {
        w += 4.0 + 14.0; // gap + ack icon
    }
    if starred {
        w += 11.0 + 4.0; // star icon + gap
    }
    w
}

/// Paint the timestamp cluster right-aligned ending at `right_bottom`
/// (star inline before the time, ack ticks after it, like WhatsApp).
#[allow(clippy::too_many_arguments)]
pub fn paint_meta_cluster(
    ui: &egui::Ui,
    right_bottom: egui::Pos2,
    time_str: &str,
    is_out: bool,
    ack: i64,
    starred: bool,
    color: egui::Color32,
    alpha: f32,
) {
    let painter = ui.painter();
    let mut right = right_bottom.x;
    let bottom = right_bottom.y;
    if is_out {
        let (icon, c) = match ack {
            0 => (Icon::Clock, TEXT_SECONDARY),
            1 => (Icon::CheckSingle, TEXT_SECONDARY),
            2 => (Icon::CheckDouble, TEXT_SECONDARY),
            _ => (Icon::CheckDouble, ACCENT_BLUE),
        };
        let r = egui::Rect::from_min_max(
            egui::pos2(right - 14.0, bottom - 12.0),
            egui::pos2(right, bottom),
        );
        paint_icon(ui, icon, r, crate::ui::anim::fade(c, alpha));
        right -= 14.0 + 4.0;
    }
    let time_w = measure_text_width(ui.ctx(), time_str, font_regular(10.5));
    painter.text(
        egui::pos2(right, bottom),
        egui::Align2::RIGHT_BOTTOM,
        time_str,
        font_regular(10.5),
        crate::ui::anim::fade(color, alpha),
    );
    right -= time_w;
    if starred {
        let r = egui::Rect::from_min_max(
            egui::pos2(right - 4.0 - 11.0, bottom - 11.0),
            egui::pos2(right - 4.0, bottom),
        );
        paint_icon(
            ui,
            Icon::Star,
            r,
            crate::ui::anim::fade(egui::Color32::from_rgb(0xFF, 0xD2, 0x79), alpha),
        );
    }
}

/// F4-07: Formats the date divider pill ("Hari Ini", "Kemarin", or "DD/MM/YYYY").
pub fn format_date_pill(ts: i64, today: NaiveDate) -> String {
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let d = dt.date_naive();
    if d == today {
        "Hari Ini".to_string()
    } else if (today - d).num_days() == 1 {
        "Kemarin".to_string()
    } else {
        dt.format("%d/%m/%Y").to_string()
    }
}

/// F4-07: Returns the index where the "N pesan belum dibaca" divider banner should appear.
pub fn compute_unread_banner_index(messages: &[Message], unread_count: usize) -> Option<usize> {
    if unread_count == 0 || messages.is_empty() {
        return None;
    }
    let inbound_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.direction == MessageDirection::Inbound)
        .map(|(i, _)| i)
        .collect();
    if inbound_indices.is_empty() {
        return None;
    }
    let take_n = unread_count.min(inbound_indices.len());
    Some(inbound_indices[inbound_indices.len() - take_n])
}

/// F4-08: Returns `true` when `curr` should visually group with `prev`
/// (same direction, same sender, same calendar day, and `< 5 minutes` apart).
pub fn should_group_messages(prev: &Message, curr: &Message) -> bool {
    if prev.direction != curr.direction {
        return false;
    }
    if prev.sender_jid != curr.sender_jid || prev.sender_name != curr.sender_name {
        return false;
    }
    let delta = curr.timestamp.saturating_sub(prev.timestamp);
    if !(0..300).contains(&delta) {
        return false;
    }
    let d1 = Local
        .timestamp_opt(prev.timestamp, 0)
        .single()
        .map(|d| d.date_naive());
    let d2 = Local
        .timestamp_opt(curr.timestamp, 0)
        .single()
        .map(|d| d.date_naive());
    d1 == d2
}

/// F4-08: Exact FigCraft corner radii for grouped vs first messages.
pub fn bubble_corner_radius(is_out: bool, is_continuation: bool) -> egui::CornerRadius {
    if is_continuation {
        egui::CornerRadius::same(8)
    } else if is_out {
        egui::CornerRadius {
            nw: 8,
            ne: 0,
            sw: 8,
            se: 8,
        }
    } else {
        egui::CornerRadius {
            nw: 0,
            ne: 8,
            sw: 8,
            se: 8,
        }
    }
}

/// F4-10: Returns `true` for executable / script extensions that must show a warning
/// and NEVER be auto-opened.
pub fn is_dangerous_executable_ext(filename: &str) -> bool {
    let ext = filename
        .rsplit('.')
        .next()
        .map(|e| e.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == filename.to_ascii_lowercase() {
        return false;
    }
    matches!(
        ext.as_str(),
        "exe"
            | "bat"
            | "cmd"
            | "ps1"
            | "js"
            | "jse"
            | "vbs"
            | "vbe"
            | "msi"
            | "scr"
            | "com"
            | "pif"
            | "hta"
            | "wsf"
            | "reg"
    )
}

pub fn format_human_file_size(bytes: Option<i64>) -> String {
    let Some(b) = bytes.filter(|v| *v > 0) else {
        return String::new();
    };
    if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1_024 {
        format!("{} kB", (b + 512) / 1_024)
    } else {
        format!("{b} B")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextSegment {
    Plain(String),
    Url(String),
}

/// F4-11: Splits text into plain spans and clickable `http://` / `https://` URLs only.
/// Any other URI scheme (`javascript:`, `file:`, `vbscript:`, etc.) remains inert plain text.
pub fn parse_text_segments(text: &str) -> Vec<TextSegment> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let bytes = text.as_bytes();

    while cursor < bytes.len() {
        let rest = &text[cursor..];
        let next_http = rest.find("http://");
        let next_https = rest.find("https://");
        let next_pos = match (next_http, next_https) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };

        let Some(rel) = next_pos else {
            if !rest.is_empty() {
                out.push(TextSegment::Plain(rest.to_string()));
            }
            break;
        };

        if rel > 0 {
            out.push(TextSegment::Plain(rest[..rel].to_string()));
        }

        let url_start = cursor + rel;
        let url_rest = &text[url_start..];
        let raw_end = url_rest
            .find(|c: char| c.is_whitespace())
            .unwrap_or(url_rest.len());
        let raw_tok = &url_rest[..raw_end];
        let trimmed = raw_tok.trim_end_matches(|c: char| ".,;!?)]}\"'".contains(c));
        if trimmed.len() > "https://".len()
            || (trimmed.starts_with("http://") && trimmed.len() > "http://".len())
        {
            out.push(TextSegment::Url(trimmed.to_string()));
            let trailing_len = raw_tok.len() - trimmed.len();
            if trailing_len > 0 {
                out.push(TextSegment::Plain(raw_tok[trimmed.len()..].to_string()));
            }
        } else {
            out.push(TextSegment::Plain(raw_tok.to_string()));
        }
        cursor = url_start + raw_end;
    }

    if out.is_empty() && !text.is_empty() {
        out.push(TextSegment::Plain(text.to_string()));
    }
    out
}

/// Split a long unbreakable token (URL / very long word) into chunks that
/// each fit `max_w`, so `horizontal_wrapped` can wrap it inside the bubble
/// instead of overflowing. Chunk boundaries are measured with the real font.
fn chunk_token(ctx: &egui::Context, token: &str, font: egui::FontId, max_w: f32) -> Vec<String> {
    if measure_text_width(ctx, token, font.clone()) <= max_w {
        return vec![token.to_string()];
    }
    if token.chars().count() > 600 {
        // Avoid O(n^2) measuring on pathological pastes; fixed-size chunks
        // still wrap inside the bubble.
        let mut chunks = Vec::new();
        let mut cur = String::new();
        for ch in token.chars() {
            cur.push(ch);
            if cur.chars().count() >= 28 {
                chunks.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            chunks.push(cur);
        }
        return chunks;
    }
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for ch in token.chars() {
        let mut cand = cur.clone();
        cand.push(ch);
        if !cur.is_empty() && measure_text_width(ctx, &cand, font.clone()) > max_w {
            chunks.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// F4-11: Renders message text with clickable `#53BDEB` `http`/`https` links
/// (underlined on hover), wrapped to `max_w` (the bubble content width).
/// Long words/URLs are hard-chunked so nothing escapes the bubble.
pub fn render_rich_message_text(
    ui: &mut egui::Ui,
    text: &str,
    ctx: &egui::Context,
    max_w: f32,
) -> egui::Rect {
    let segs = parse_text_segments(text);
    // Sprite path: emoji render as bundled Twemoji images inline with
    // the text (ZWJ/skin-tone/flag sequences stay one glyph), URLs stay
    // clickable. Plain messages keep the existing galley path untouched.
    if contains_emoji(text) {
        let spans: Vec<(String, SpanKind)> = segs
            .into_iter()
            .map(|s| match s {
                TextSegment::Plain(p) => (p, SpanKind::Text),
                TextSegment::Url(u) => (u, SpanKind::Url),
            })
            .collect();
        let layout = layout_inline_cached(ctx, &spans, font_regular(14.0), max_w);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(max_w, layout.height), egui::Sense::hover());
        paint_inline(ui, rect.min, &layout, font_regular(14.0), TEXT_PRIMARY);
        return rect;
    }
    if segs.iter().all(|s| matches!(s, TextSegment::Plain(_))) {
        return ui
            .add(egui::Label::new(rich_regular(text, 14.0, TEXT_PRIMARY)).wrap())
            .rect;
    }

    let font = font_regular(14.0);
    // A chunk must fit on a fresh line; leave a little slack for the
    // preceding word on the same line.
    let chunk_w = (max_w * 0.92).max(48.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        for seg in segs {
            match seg {
                TextSegment::Plain(p) => {
                    // Word tokens (keeping trailing spaces) so wrapping
                    // breaks at spaces; over-long words get chunked.
                    let mut token = String::new();
                    let mut tokens: Vec<String> = Vec::new();
                    for ch in p.chars() {
                        token.push(ch);
                        if ch == ' ' || ch == '\n' {
                            tokens.push(std::mem::take(&mut token));
                        }
                    }
                    if !token.is_empty() {
                        tokens.push(token);
                    }
                    for tok in tokens {
                        for piece in chunk_token(ctx, &tok, font.clone(), chunk_w) {
                            ui.add(
                                egui::Label::new(rich_regular(piece, 14.0, TEXT_PRIMARY)).wrap(),
                            );
                        }
                    }
                }
                TextSegment::Url(u) => {
                    for piece in chunk_token(ctx, &u, font.clone(), chunk_w) {
                        let resp = ui.add(
                            egui::Label::new(rich_regular(&piece, 14.0, ACCENT_BLUE))
                                .sense(egui::Sense::click()),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().line_segment(
                                [
                                    egui::pos2(resp.rect.left(), resp.rect.bottom() - 1.0),
                                    egui::pos2(resp.rect.right(), resp.rect.bottom() - 1.0),
                                ],
                                egui::Stroke::new(1.0_f32, ACCENT_BLUE),
                            );
                        }
                        if resp.on_hover_text(&u).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(u.clone()));
                        }
                    }
                }
            }
        }
    })
    .response
    .rect
}

/// F4-12: Draws vector delivery/read receipt indicator (`0=clock`, `1=✓`, `2=✓✓ gray`, `3=✓✓ #53BDEB`).
pub fn paint_ack_icon(ui: &mut egui::Ui, ack: i64) {
    let (icon, color) = match ack {
        0 => (Icon::Clock, TEXT_SECONDARY),
        1 => (Icon::CheckSingle, TEXT_SECONDARY),
        2 => (Icon::CheckDouble, TEXT_SECONDARY),
        _ => (Icon::CheckDouble, ACCENT_BLUE),
    };
    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 12.0), egui::Sense::hover());
    paint_icon(ui, icon, r, color);
}

/// F4-10: Renders the 336x56 `#182229` document card with 30x36 extension badge and executable warning.
pub fn render_document_card(ui: &mut egui::Ui, msg: &Message, card_w: f32) -> bool {
    let filename = msg
        .file_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(msg.body.as_str());
    let ext_upper = filename
        .rsplit('.')
        .next()
        .filter(|e| *e != filename && e.len() <= 5)
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_else(|| "FILE".to_string());
    let dangerous = is_dangerous_executable_ext(filename);
    let badge_color = if dangerous {
        ACCENT_DANGER
    } else {
        file_badge_color(&ext_upper)
    };
    let size_str = format_human_file_size(msg.file_size);
    let meta = if size_str.is_empty() {
        ext_upper.clone()
    } else {
        format!("{size_str} · {ext_upper}")
    };

    let mut clicked_open = false;
    egui::Frame::new()
        .fill(BG_DOC_CARD)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(card_w.min(336.0));
            ui.set_min_height(40.0);
            ui.horizontal(|ui| {
                // 30x36 extension badge
                let (br, _) = ui.allocate_exact_size(egui::vec2(30.0, 36.0), egui::Sense::hover());
                ui.painter().rect_filled(br, 6.0, badge_color);
                ui.painter().text(
                    br.center(),
                    egui::Align2::CENTER_CENTER,
                    &ext_upper,
                    font_bold(9.5),
                    egui::Color32::WHITE,
                );
                ui.add_space(10.0);
                // Filename/meta ellipsize by measured width (badge 30 +
                // gaps + download button 30 + frame padding 20).
                let text_w = (card_w.min(336.0) - 80.0).max(60.0);
                let name_disp = ellipsis_to_width(ui.ctx(), filename, font_medium(13.0), text_w);
                let meta_disp = ellipsis_to_width(
                    ui.ctx(),
                    &if dangerous {
                        format!("{meta} · Peringatan: file eksekusi!")
                    } else {
                        meta.clone()
                    },
                    font_regular(11.5),
                    text_w,
                );
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    ui.add(egui::Label::new(rich_medium(name_disp, 13.0, TEXT_PRIMARY)).truncate())
                        .on_hover_text(filename);
                    ui.add(
                        egui::Label::new(rich_regular(
                            meta_disp,
                            11.5,
                            if dangerous {
                                ACCENT_DANGER
                            } else {
                                TEXT_SECONDARY
                            },
                        ))
                        .truncate(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (dl_r, dl_resp) =
                        ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
                    if dl_resp.hovered() {
                        ui.painter()
                            .circle_filled(dl_r.center(), 15.0, BG_HOVER_SUBTLE);
                    }
                    paint_icon(
                        ui,
                        Icon::Download,
                        egui::Rect::from_center_size(dl_r.center(), egui::vec2(16.0, 16.0)),
                        if dangerous {
                            ACCENT_DANGER
                        } else {
                            TEXT_PRIMARY
                        },
                    );
                    if dl_resp
                        .on_hover_text(if dangerous {
                            "File eksekusi diblokir dari buka otomatis"
                        } else {
                            "Unduh / buka dokumen"
                        })
                        .clicked()
                    {
                        clicked_open = true;
                    }
                });
            });
        });

    clicked_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_pill_formats_today_yesterday_and_older() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let ts_today = Local
            .from_local_datetime(&today.and_hms_opt(10, 0, 0).unwrap())
            .single()
            .unwrap()
            .timestamp();
        let ts_yest = ts_today - 86_400;
        let ts_older = ts_today - 5 * 86_400;

        assert_eq!(format_date_pill(ts_today, today), "Hari Ini");
        assert_eq!(format_date_pill(ts_yest, today), "Kemarin");
        assert_eq!(format_date_pill(ts_older, today), "07/12/2026");
    }

    #[test]
    fn unread_banner_index_locates_first_unread_inbound() {
        let msgs = vec![
            Message {
                direction: MessageDirection::Inbound,
                ..Default::default()
            },
            Message {
                direction: MessageDirection::Outbound,
                ..Default::default()
            },
            Message {
                direction: MessageDirection::Inbound,
                ..Default::default()
            },
            Message {
                direction: MessageDirection::Inbound,
                ..Default::default()
            },
        ];
        assert_eq!(compute_unread_banner_index(&msgs, 0), None);
        assert_eq!(compute_unread_banner_index(&msgs, 1), Some(3));
        assert_eq!(compute_unread_banner_index(&msgs, 2), Some(2));
        assert_eq!(compute_unread_banner_index(&msgs, 10), Some(0));
    }

    #[test]
    fn message_grouping_checks_five_minute_window_and_sender() {
        let m1 = Message {
            direction: MessageDirection::Inbound,
            sender_jid: Some("a@s.whatsapp.net".into()),
            timestamp: 1_700_000_000,
            ..Default::default()
        };
        let m2 = Message {
            direction: MessageDirection::Inbound,
            sender_jid: Some("a@s.whatsapp.net".into()),
            timestamp: 1_700_000_120,
            ..Default::default()
        };
        let m3 = Message {
            direction: MessageDirection::Inbound,
            sender_jid: Some("a@s.whatsapp.net".into()),
            timestamp: 1_700_000_400,
            ..Default::default()
        };
        let m4 = Message {
            direction: MessageDirection::Outbound,
            sender_jid: Some("a@s.whatsapp.net".into()),
            timestamp: 1_700_000_130,
            ..Default::default()
        };

        assert!(should_group_messages(&m1, &m2));
        assert!(!should_group_messages(&m1, &m3));
        assert!(!should_group_messages(&m1, &m4));
    }

    #[test]
    fn url_parser_only_accepts_http_and_https() {
        let segs = parse_text_segments(
            "Lihat https://example.com/doc, bukan javascript:alert(1) atau file:///C:/a.exe!",
        );
        assert_eq!(
            segs,
            vec![
                TextSegment::Plain("Lihat ".into()),
                TextSegment::Url("https://example.com/doc".into()),
                TextSegment::Plain(",".into()),
                TextSegment::Plain(" bukan javascript:alert(1) atau file:///C:/a.exe!".into()),
            ]
        );
    }

    #[test]
    fn executable_extension_guard_flags_dangerous_types() {
        assert!(is_dangerous_executable_ext("setup.exe"));
        assert!(is_dangerous_executable_ext("script.PS1"));
        assert!(is_dangerous_executable_ext("invoice.pdf.bat"));
        assert!(is_dangerous_executable_ext("payload.js"));
        assert!(!is_dangerous_executable_ext("Invoice_2026.pdf"));
        assert!(!is_dangerous_executable_ext("Laporan.docx"));
    }

    #[test]
    fn bubble_width_short_message_widens_for_floating_meta() {
        // "Hi" (14px) + meta (52px): bubble widens so the timestamp floats
        // beside the text instead of taking its own row.
        let (w, place) = bubble_content_width(14.0, 14.0, 52.0, 0.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert!((w - (14.0 + META_GAP + 52.0)).abs() < 0.01);
    }

    #[test]
    fn bubble_width_multiline_floats_in_widest_row_slack() {
        // Widest row 400, last row 120: meta fits in the slack, no widening.
        let (w, place) = bubble_content_width(400.0, 120.0, 52.0, 0.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert_eq!(w, 400.0);
    }

    #[test]
    fn bubble_width_drops_meta_when_last_row_full_at_cap() {
        // Last row already at the cap: no room to widen, meta drops a row.
        let (w, place) = bubble_content_width(600.0, 590.0, 52.0, 0.0, 600.0);
        assert_eq!(place, MetaPlacement::Drop);
        assert_eq!(w, 600.0);
    }

    #[test]
    fn bubble_width_other_element_dominates_and_clamps() {
        // Quote/media wider than the text sets the width; meta floats.
        let (w, place) = bubble_content_width(80.0, 80.0, 40.0, 336.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert_eq!(w, 336.0);
        // Nothing exceeds the cap, nothing goes below the minimum.
        let (w, _) = bubble_content_width(900.0, 900.0, 40.0, 0.0, 600.0);
        assert_eq!(w, 600.0);
        let (w, place) = bubble_content_width(4.0, 4.0, 30.0, 0.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert!(w >= BUBBLE_MIN_CONTENT_W);
    }

    #[test]
    fn bubble_width_single_char_and_empty_text() {
        // 1 character outbound with ticks: still floats, sane minimum.
        let (w, place) = bubble_content_width(8.0, 8.0, 52.0, 0.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert!((w - 68.0).abs() < 0.01);
        // No text (media only): width from media, meta fits beside nothing.
        let (w, place) = bubble_content_width(0.0, 0.0, 52.0, 320.0, 600.0);
        assert_eq!(place, MetaPlacement::Float);
        assert_eq!(w, 320.0);
    }
}
