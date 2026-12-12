use crate::theme::*;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;
use wahadesk_assistant::ApprovalRequest;

pub enum ApprovalCardAction {
    None,
    Approve {
        id: String,
        edited_body: Option<String>,
    },
    Reject {
        id: String,
    },
}

/// F9-S03: Human-in-the-loop approval card:
/// - Full recipient name & phone number
/// - Complete UNTRUNCATED message body
/// - Hidden Unicode / bidi character warning when detected
/// - Source chat + taint warning
/// - Buttons: `Batal` / `Ubah` / `Kirim` with INITIAL KEYBOARD FOCUS strictly on `Batal`!
pub fn render_approval_card(
    ui: &mut egui::Ui,
    req: &ApprovalRequest,
    focused_once: &mut Option<String>,
    editing_body: &mut Option<(String, String)>,
) -> ApprovalCardAction {
    let mut action = ApprovalCardAction::None;
    let is_editing = editing_body
        .as_ref()
        .map(|(id, _)| id == &req.id)
        .unwrap_or(false);

    egui::Frame::new()
        .fill(BG_POPOVER)
        .corner_radius(egui::CornerRadius::same(12))
        .stroke(egui::Stroke::new(1.5_f32, ACCENT_DANGER))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 8.0).min(560.0));
            ui.horizontal(|ui| {
                inline_icon(ui, Icon::Lock, 15.0, ACCENT_DANGER);
                ui.label(rich_semibold(
                    format!("Konfirmasi Tindakan: {}", req.tool_name),
                    13.5,
                    ACCENT_DANGER,
                ));
            });

            if let Some(ref taint) = req.tainted_reason {
                ui.add_space(4.0);
                ui.label(rich_regular(taint, 11.5, egui::Color32::from_rgb(0xFF, 0xD2, 0x79)));
            }

            ui.add_space(8.0);
            ui.label(rich_medium(
                format!("Penerima: {} ({})", req.recipient_name, req.recipient_number),
                13.0,
                TEXT_BRIGHT,
            ));
            if let Some(ref src) = req.source_chat {
                ui.label(rich_regular(
                    format!("Sumber obrolan: {src}"),
                    11.5,
                    TEXT_SECONDARY,
                ));
            }

            if req.has_hidden_chars {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(0x2A, 0x1C, 0x1E))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.label(rich_semibold(
                            format!(
                                "Peringatan: terdeteksi {} karakter tersembunyi/kontrol Unicode di dalam isi pesan!",
                                req.hidden_char_count
                            ),
                            11.5,
                            ACCENT_DANGER,
                        ));
                    });
            }

            ui.add_space(8.0);
            ui.label(rich_regular("Isi lengkap (tanpa dipotong):", 11.5, TEXT_SECONDARY));
            if is_editing {
                if let Some((_, ref mut buf)) = editing_body {
                    ui.add(
                        egui::TextEdit::multiline(buf)
                            .desired_rows(4)
                            .desired_width(ui.available_width()),
                    );
                }
            } else {
                egui::Frame::new()
                    .fill(BG_DOC_CARD)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(rich_regular(&req.full_body, 13.0, TEXT_PRIMARY))
                                .wrap(),
                        );
                    });
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                // F9-S03: Initial focus MUST be on `Batal`!
                let cancel_btn = ui.add(
                    egui::Button::new(rich_semibold("Batal", 13.0, TEXT_BRIGHT))
                        .fill(BG_SELECTED)
                        .corner_radius(egui::CornerRadius::same(16))
                        .min_size(egui::vec2(88.0, 34.0)),
                );
                if focused_once.as_deref() != Some(req.id.as_str()) {
                    cancel_btn.request_focus();
                    *focused_once = Some(req.id.clone());
                }
                if cancel_btn.clicked() {
                    if is_editing {
                        *editing_body = None;
                    }
                    action = ApprovalCardAction::Reject { id: req.id.clone() };
                }

                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(rich_medium(
                            if is_editing { "Selesai Ubah" } else { "Ubah" },
                            12.5,
                            TEXT_PRIMARY,
                        ))
                        .fill(BG_ELEVATED)
                        .corner_radius(egui::CornerRadius::same(16))
                        .min_size(egui::vec2(88.0, 34.0)),
                    )
                    .clicked()
                {
                    if is_editing {
                        // Keep edited text stored until Kirim
                    } else {
                        *editing_body = Some((req.id.clone(), req.full_body.clone()));
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(rich_semibold(
                                "Kirim",
                                13.0,
                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                            ))
                            .fill(ACCENT_GREEN)
                            .corner_radius(egui::CornerRadius::same(16))
                            .min_size(egui::vec2(96.0, 34.0)),
                        )
                        .clicked()
                    {
                        let edited = editing_body
                            .take()
                            .filter(|(id, _)| id == &req.id)
                            .map(|(_, txt)| txt);
                        action = ApprovalCardAction::Approve {
                            id: req.id.clone(),
                            edited_body: edited,
                        };
                    }
                });
            });
        });

    action
}
