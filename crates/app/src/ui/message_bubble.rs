use chrono::{Local, NaiveDate, TimeZone};
use eframe::egui;
use wahadesk_core::{Message, MessageDirection};

use crate::theme::*;
use crate::ui::icons::{paint_icon, Icon};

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

/// F4-11: Renders message text with clickable `#53BDEB` `http`/`https` links (underlined on hover).
pub fn render_rich_message_text(ui: &mut egui::Ui, text: &str, ctx: &egui::Context) {
    let segs = parse_text_segments(text);
    if segs.iter().all(|s| matches!(s, TextSegment::Plain(_))) {
        ui.label(rich_regular(text, 14.0, TEXT_PRIMARY));
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for seg in segs {
            match seg {
                TextSegment::Plain(p) => {
                    ui.label(rich_regular(p, 14.0, TEXT_PRIMARY));
                }
                TextSegment::Url(u) => {
                    let resp = ui.add(
                        egui::Label::new(rich_regular(&u, 14.0, ACCENT_BLUE))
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
                        ctx.open_url(egui::OpenUrl::new_tab(u));
                    }
                }
            }
        }
    });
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
                ui.vertical(|ui| {
                    ui.label(rich_medium(filename, 13.0, TEXT_PRIMARY));
                    ui.label(rich_regular(
                        if dangerous {
                            format!("{meta} · Peringatan: file eksekusi!")
                        } else {
                            meta
                        },
                        11.5,
                        if dangerous {
                            ACCENT_DANGER
                        } else {
                            TEXT_SECONDARY
                        },
                    ));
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
}
