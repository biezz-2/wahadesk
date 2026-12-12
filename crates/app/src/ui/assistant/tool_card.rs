use crate::theme::*;
use crate::ui::assistant::UiAssistantToolCard;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;

/// Renders a compact tool call status card inside an assistant turn (L21 / F9-U01).
pub fn render_tool_card(ui: &mut egui::Ui, card: &UiAssistantToolCard) {
    let border = if card.is_error {
        ACCENT_DANGER
    } else {
        BORDER_SUBTLE
    };
    egui::Frame::new()
        .fill(BG_DOC_CARD)
        .corner_radius(egui::CornerRadius::same(10))
        .stroke(egui::Stroke::new(1.0_f32, border))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                inline_icon(
                    ui,
                    Icon::Sparkle,
                    13.0,
                    if card.is_error {
                        ACCENT_DANGER
                    } else {
                        ACCENT_BLUE
                    },
                );
                ui.label(rich_semibold(&card.tool_name, 12.0, TEXT_BRIGHT));
                ui.label(rich_regular(&card.summary, 11.5, TEXT_SECONDARY));
            });
        });
}

/// Extracts clickable message citations of format `[msg:<chat_id>:<message_id>]` from assistant output
/// so every chat-backed answer lets the user jump directly to the cited message (U1–U8).
pub fn extract_message_citations(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[msg:") {
        let after = &rest[start + 5..];
        let Some(end) = after.find(']') else {
            break;
        };
        let inside = &after[..end];
        if let Some((cid, mid)) = inside.split_once(':') {
            if !cid.is_empty() && !mid.is_empty() {
                out.push((cid.to_string(), mid.to_string()));
            }
        }
        rest = &after[end + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_parser_extracts_jump_targets() {
        let txt =
            "Budi mengirim nomor rekening kemarin [msg:628000000006@s.whatsapp.net:demo-bd-2].";
        let cites = extract_message_citations(txt);
        assert_eq!(
            cites,
            vec![(
                "628000000006@s.whatsapp.net".to_string(),
                "demo-bd-2".to_string()
            )]
        );
    }
}
