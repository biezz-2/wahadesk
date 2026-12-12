use crate::theme::*;
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;
use wahadesk_calls::{CallPhase, CallSession};

pub enum IncomingCallAction {
    None,
    AcceptAudio,
    AcceptVideo,
    Reject,
}

/// L23 & F10-05 / F10-07: Incoming call modal overlay (shown even while browsing chats).
/// Respects F10-07 (silent ring for muted/archived/locked; masked peer name for locked)
/// and F10-04 (explicitly states microphone & camera remain closed until user clicks Terima).
pub fn render_incoming_call_dialog(
    ctx: &egui::Context,
    session: &CallSession,
    calls_video_enabled: bool,
) -> IncomingCallAction {
    if session.phase != CallPhase::Incoming {
        return IncomingCallAction::None;
    }

    let mut action = IncomingCallAction::None;
    egui::Window::new("Panggilan Masuk")
        .id(egui::Id::new("wahadesk_incoming_call_l23"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(BG_MEDIA_CARD)
                .corner_radius(egui::CornerRadius::same(16))
                .inner_margin(egui::Margin::same(24))
                .stroke(egui::Stroke::new(1.0_f32, BORDER_DRAWER)),
        )
        .show(ctx, |ui| {
            ui.set_width(392.0);
            ui.vertical_centered(|ui| {
                ui.horizontal(|ui| {
                    inline_icon(
                        ui,
                        if session.is_video {
                            Icon::Video
                        } else {
                            Icon::Phone
                        },
                        16.0,
                        ACCENT_GREEN,
                    );
                    let header = if session.is_video {
                        "Panggilan Video Masuk · Terenkripsi E2EE"
                    } else {
                        "Panggilan Suara Masuk · Terenkripsi E2EE"
                    };
                    ui.label(rich_semibold(header, 13.0, ACCENT_GREEN));
                });

                ui.add_space(16.0);
                draw_circle_avatar(
                    ui,
                    96.0,
                    if session.is_locked_peer {
                        "L"
                    } else {
                        &session.peer_display_name
                    },
                    None,
                    None,
                );
                ui.add_space(14.0);
                ui.label(rich_bold(&session.peer_display_name, 20.0, TEXT_BRIGHT));
                ui.add_space(4.0);
                let ring_status = if session.should_ring_loudly {
                    "Berdering..."
                } else {
                    "Dering senyap (chat disenyapkan / diarsipkan / terkunci)"
                };
                ui.label(rich_regular(ring_status, 13.0, TEXT_SECONDARY));
                ui.add_space(8.0);
                ui.label(rich_regular(
                    "Mikrofon & kamera belum dibuka sebelum Anda menekan Terima (F10-04).",
                    11.5,
                    TEXT_DIM,
                ));

                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(rich_semibold("Tolak", 14.0, egui::Color32::WHITE))
                                .fill(ACCENT_DANGER)
                                .corner_radius(egui::CornerRadius::same(24))
                                .min_size(egui::vec2(120.0, 44.0)),
                        )
                        .clicked()
                    {
                        action = IncomingCallAction::Reject;
                    }
                    ui.add_space(10.0);
                    if ui
                        .add(
                            egui::Button::new(rich_semibold(
                                "Terima Suara",
                                14.0,
                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                            ))
                            .fill(ACCENT_GREEN)
                            .corner_radius(egui::CornerRadius::same(24))
                            .min_size(egui::vec2(130.0, 44.0)),
                        )
                        .clicked()
                    {
                        action = IncomingCallAction::AcceptAudio;
                    }
                    if session.is_video && calls_video_enabled {
                        ui.add_space(8.0);
                        if ui
                            .add(
                                egui::Button::new(rich_semibold("Video", 14.0, TEXT_BRIGHT))
                                    .fill(BG_INPUT)
                                    .corner_radius(egui::CornerRadius::same(24))
                                    .min_size(egui::vec2(96.0, 44.0)),
                            )
                            .clicked()
                        {
                            action = IncomingCallAction::AcceptVideo;
                        }
                    }
                });
            });
        });

    action
}
