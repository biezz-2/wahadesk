use crate::theme::*;
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::calls::devices::render_device_selector;
use crate::ui::calls::CallsUiState;
use crate::ui::icons::{inline_icon, Icon};
use chrono::Utc;
use eframe::egui;
use wahadesk_calls::CallPhase;

pub enum CallWindowAction {
    None,
    ToggleMute,
    ToggleVideo(bool),
    RotateCamera,
    ToggleMinimize(bool),
    Hangup,
    DevicesChanged,
}

/// L24 (Voice Window), L25 (Video Window) & F10-05 Floating Mini Strip when minimized.
pub fn render_active_call_ui(
    ctx: &egui::Context,
    state: &mut CallsUiState,
    calls_video_enabled: bool,
) -> CallWindowAction {
    let Some(sess) = state.machine.active_session.clone() else {
        return CallWindowAction::None;
    };
    if matches!(
        sess.phase,
        CallPhase::Idle | CallPhase::Incoming | CallPhase::Ended
    ) {
        return CallWindowAction::None;
    }

    let elapsed = sess
        .connected_at
        .map(|c| (Utc::now().timestamp() - c).max(0))
        .unwrap_or(0);
    let phase_label = match sess.phase {
        CallPhase::Connecting => "Menyambungkan...".to_string(),
        CallPhase::Calling => "Memanggil...".to_string(),
        CallPhase::Ringing => "Berdering...".to_string(),
        CallPhase::Active => format!("Aktif · {}", CallsUiState::format_duration(elapsed)),
        CallPhase::Reconnecting => "Menyambungkan ulang...".to_string(),
        _ => String::new(),
    };

    let mut action = CallWindowAction::None;

    // F10-05: Floating mini-strip at top-center while user reads chats
    if sess.minimized_to_strip {
        egui::Area::new(egui::Id::new("wahadesk_call_mini_strip"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 14.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(ACTIVE_PILL_BG)
                    .corner_radius(egui::CornerRadius::same(24))
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .stroke(egui::Stroke::new(1.0_f32, ACCENT_GREEN))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            inline_icon(
                                ui,
                                if sess.video_enabled {
                                    Icon::Video
                                } else {
                                    Icon::Phone
                                },
                                16.0,
                                ACCENT_GREEN,
                            );
                            ui.label(rich_semibold(
                                format!("{} · {}", sess.peer_display_name, phase_label),
                                13.0,
                                TEXT_BRIGHT,
                            ));
                            ui.add_space(12.0);
                            if ui.small_button("Buka Jendela").clicked() {
                                action = CallWindowAction::ToggleMinimize(false);
                            }
                            if ui
                                .small_button(if sess.muted { "Bunyikan" } else { "Bisu" })
                                .clicked()
                            {
                                action = CallWindowAction::ToggleMute;
                            }
                            if ui
                                .add(
                                    egui::Button::new(rich_semibold(
                                        "Akhiri",
                                        12.0,
                                        egui::Color32::WHITE,
                                    ))
                                    .fill(ACCENT_DANGER)
                                    .corner_radius(egui::CornerRadius::same(14)),
                                )
                                .clicked()
                            {
                                action = CallWindowAction::Hangup;
                            }
                        });
                    });
            });
        return action;
    }

    // L24 (Voice) / L25 (Video) full floating call window
    let win_w = if sess.video_enabled { 780.0 } else { 540.0 };
    egui::Window::new("Panggilan WahaDesk")
        .id(egui::Id::new("wahadesk_active_call_window"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(if sess.video_enabled {
                    BG_STATUS_CANVAS
                } else {
                    BG_SURFACE
                })
                .corner_radius(egui::CornerRadius::same(16))
                .inner_margin(egui::Margin::same(22))
                .stroke(egui::Stroke::new(1.0_f32, BORDER_DRAWER)),
        )
        .show(ctx, |ui| {
            ui.set_width(win_w);

            // Top bar
            ui.horizontal(|ui| {
                inline_icon(ui, Icon::Lock, 14.0, ACCENT_GREEN);
                ui.label(rich_regular(
                    if sess.video_enabled {
                        "Video H.264 720p25 · Terenkripsi E2EE"
                    } else {
                        "Suara WASAPI (AEC/NS/AGC) · Terenkripsi E2EE"
                    },
                    12.0,
                    TEXT_SECONDARY,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Perkecil Strip").clicked() {
                        action = CallWindowAction::ToggleMinimize(true);
                    }
                    if ui.small_button("Perangkat").clicked() {
                        state.devices_popover_open = !state.devices_popover_open;
                    }
                });
            });
            ui.add_space(16.0);

            // Center stage: Video (L25) vs Voice (L24)
            if sess.video_enabled {
                egui::Frame::new()
                    .fill(BG_STATUS_FOOTER)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(win_w - 36.0, 320.0));
                        ui.vertical_centered(|ui| {
                            ui.add_space(64.0);
                            draw_circle_avatar(ui, 96.0, &sess.peer_display_name, None, None);
                            ui.add_space(12.0);
                            ui.label(rich_bold(&sess.peer_display_name, 22.0, TEXT_BRIGHT));
                            ui.label(rich_medium(&phase_label, 14.0, ACCENT_GREEN));
                        });
                        if state.machine.video.config.self_preview {
                            ui.add_space(14.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                                egui::Frame::new()
                                    .fill(BG_INPUT)
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            inline_icon(ui, Icon::Camera, 15.0, TEXT_PRIMARY);
                                            ui.label(rich_regular(
                                                format!(
                                                    "Pratinjau Sendiri ({}°)",
                                                    state.machine.video.config.rotation_deg
                                                ),
                                                12.0,
                                                TEXT_PRIMARY,
                                            ));
                                            if ui.small_button("Putar 90°").clicked() {
                                                action = CallWindowAction::RotateCamera;
                                            }
                                        });
                                    });
                            });
                        }
                    });
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    draw_circle_avatar(ui, 112.0, &sess.peer_display_name, None, None);
                    ui.add_space(16.0);
                    ui.label(rich_bold(&sess.peer_display_name, 24.0, TEXT_BRIGHT));
                    ui.add_space(4.0);
                    ui.label(rich_medium(&phase_label, 15.0, ACCENT_GREEN));
                    ui.add_space(18.0);
                });
            }

            if let Some(ref notice) = sess.notice {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(rich_regular(
                        notice,
                        12.5,
                        egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                    ));
                });
            }

            if state.devices_popover_open {
                ui.add_space(10.0);
                if render_device_selector(
                    ui,
                    &mut state.machine.devices,
                    &mut state.machine.audio.config,
                    &mut state.machine.video.config,
                ) {
                    action = CallWindowAction::DevicesChanged;
                }
            }

            ui.add_space(18.0);
            // Bottom pill controls bar
            ui.vertical_centered(|ui| {
                egui::Frame::new()
                    .fill(BG_STATUS_FOOTER)
                    .corner_radius(egui::CornerRadius::same(32))
                    .inner_margin(egui::Margin::symmetric(20, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let mute_btn = egui::Button::new(rich_semibold(
                                if sess.muted { "Bunyikan" } else { "Bisu" },
                                13.0,
                                TEXT_BRIGHT,
                            ))
                            .fill(if sess.muted { ACCENT_DANGER } else { BG_INPUT })
                            .corner_radius(egui::CornerRadius::same(22))
                            .min_size(egui::vec2(104.0, 42.0));
                            if ui.add(mute_btn).clicked() {
                                action = CallWindowAction::ToggleMute;
                            }

                            ui.add_space(10.0);
                            let next_vid = !sess.video_enabled;
                            let vid_btn = egui::Button::new(rich_semibold(
                                if sess.video_enabled {
                                    "Matikan Video"
                                } else {
                                    "Aktifkan Video"
                                },
                                13.0,
                                if sess.video_enabled {
                                    egui::Color32::from_rgb(0x0A, 0x0A, 0x0A)
                                } else {
                                    TEXT_BRIGHT
                                },
                            ))
                            .fill(if sess.video_enabled {
                                ACCENT_GREEN
                            } else {
                                BG_INPUT
                            })
                            .corner_radius(egui::CornerRadius::same(22))
                            .min_size(egui::vec2(132.0, 42.0));
                            if ui
                                .add_enabled(calls_video_enabled || sess.video_enabled, vid_btn)
                                .clicked()
                            {
                                action = CallWindowAction::ToggleVideo(next_vid);
                            }

                            ui.add_space(10.0);
                            if ui
                                .add(
                                    egui::Button::new(rich_semibold(
                                        "Akhiri",
                                        13.0,
                                        egui::Color32::WHITE,
                                    ))
                                    .fill(ACCENT_DANGER)
                                    .corner_radius(egui::CornerRadius::same(22))
                                    .min_size(egui::vec2(110.0, 42.0)),
                                )
                                .clicked()
                            {
                                action = CallWindowAction::Hangup;
                            }
                        });
                    });
            });
        });

    action
}
