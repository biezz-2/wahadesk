use crate::theme::*;
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::calls::devices::render_device_selector;
use crate::ui::calls::CallsUiState;
use crate::ui::icons::{inline_icon, Icon};
use chrono::{Local, TimeZone};
use eframe::egui;
use wahadesk_storage::CallRecord;

pub enum CallHistoryAction {
    None,
    StartCall {
        peer_jid: String,
        peer_name: String,
        is_video: bool,
        is_group: bool,
    },
    SimulateIncomingDemo,
    DevicesChanged,
}

/// L22 & F10-06: Call History Tab (Col 2 412px list + Col 3 call detail, dial buttons & device config).
pub fn render_calls_history_view(
    ctx: &egui::Context,
    state: &mut CallsUiState,
    calls_video_enabled: bool,
    is_demo_mode: bool,
) -> CallHistoryAction {
    let mut action = CallHistoryAction::None;

    // Col 2: Call History Sidebar (412px)
    egui::SidePanel::left("wahadesk_calls_history_col2")
        .resizable(false)
        .exact_width(crate::ui::responsive::sidebar_width(ctx))
        .frame(
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [rect.right_top(), rect.right_bottom()],
                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
            );

            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(18, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(rich_bold("Panggilan", 22.0, TEXT_BRIGHT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(rich_semibold(
                                        "+ Panggilan Baru",
                                        12.5,
                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                    ))
                                    .fill(ACCENT_GREEN)
                                    .corner_radius(egui::CornerRadius::same(18))
                                    .min_size(egui::vec2(132.0, 34.0)),
                                )
                                .clicked()
                            {
                                state.dial_dialog_open = true;
                            }
                        });
                    });
                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(BG_INPUT)
                        .corner_radius(egui::CornerRadius::same(20))
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                inline_icon(ui, Icon::Search, 15.0, TEXT_SECONDARY);
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.search_query)
                                        .frame(false)
                                        .hint_text("Cari riwayat panggilan...")
                                        .desired_width(ui.available_width()),
                                );
                            });
                        });
                });

            let q = state.search_query.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("calls_history_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    if state.history.is_empty() {
                        ui.add_space(48.0);
                        ui.vertical_centered(|ui| {
                            inline_icon(ui, Icon::Phone, 32.0, TEXT_SECONDARY);
                            ui.add_space(8.0);
                            ui.label(rich_medium(
                                "Belum ada riwayat panggilan.",
                                14.0,
                                TEXT_SECONDARY,
                            ));
                        });
                        return;
                    }

                    for (idx, rec) in state.history.iter().enumerate() {
                        if !q.is_empty()
                            && !rec.peer_name.to_ascii_lowercase().contains(&q)
                            && !rec.peer_jid.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let selected = state.selected_idx == Some(idx);
                        let is_missed = matches!(rec.outcome.as_str(), "missed" | "failed");
                        let ts_str = Local
                            .timestamp_opt(rec.started_at, 0)
                            .single()
                            .map(|dt| dt.format("%d/%m %H:%M").to_string())
                            .unwrap_or_default();

                        ui.push_id(&rec.id, |ui| {
                            let row_fill = if selected {
                                BG_SELECTED_OVERLAY
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let resp = egui::Frame::new()
                                .fill(row_fill)
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width() - 16.0);
                                    ui.horizontal(|ui| {
                                        draw_circle_avatar(ui, 42.0, &rec.peer_name, None, None);
                                        ui.add_space(10.0);
                                        ui.vertical(|ui| {
                                            ui.label(rich_medium(
                                                &rec.peer_name,
                                                15.0,
                                                if is_missed {
                                                    ACCENT_DANGER
                                                } else {
                                                    TEXT_PRIMARY
                                                },
                                            ));
                                            let dir_txt = if rec.direction == "outgoing" {
                                                "Keluar"
                                            } else {
                                                "Masuk"
                                            };
                                            let kind_txt =
                                                if rec.is_video { "Video" } else { "Suara" };
                                            let meta = if rec.duration_s > 0 {
                                                format!(
                                                    "{dir_txt} · {kind_txt} · {} · {ts_str}",
                                                    CallsUiState::format_duration(rec.duration_s)
                                                )
                                            } else {
                                                format!(
                                                    "{dir_txt} · {kind_txt} · {} · {ts_str}",
                                                    rec.outcome
                                                )
                                            };
                                            ui.label(rich_regular(
                                                meta,
                                                12.0,
                                                if is_missed {
                                                    ACCENT_DANGER
                                                } else {
                                                    TEXT_SECONDARY
                                                },
                                            ));
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                inline_icon(
                                                    ui,
                                                    if rec.is_video {
                                                        Icon::Video
                                                    } else {
                                                        Icon::Phone
                                                    },
                                                    16.0,
                                                    if is_missed {
                                                        ACCENT_DANGER
                                                    } else {
                                                        ACCENT_GREEN
                                                    },
                                                );
                                            },
                                        );
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if resp.clicked() {
                                state.selected_idx = Some(idx);
                            }
                        });
                    }
                });
        });

    // Col 3: Call Detail & Device Settings
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(crate::ui::helpers::BG_CHAT_CANVAS)
                .inner_margin(egui::Margin::same(28)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let selected_rec = state
                    .selected_idx
                    .and_then(|i| state.history.get(i))
                    .cloned();

                if let Some(rec) = selected_rec {
                    ui.horizontal(|ui| {
                        draw_circle_avatar(ui, 60.0, &rec.peer_name, None, None);
                        ui.add_space(14.0);
                        ui.vertical(|ui| {
                            ui.label(rich_bold(&rec.peer_name, 22.0, TEXT_BRIGHT));
                            ui.label(rich_regular(&rec.peer_jid, 13.0, TEXT_SECONDARY));
                        });
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        inline_icon(ui, Icon::Lock, 14.0, ACCENT_GREEN);
                        ui.label(rich_regular(
                            "Riwayat panggilan lokal. Panggilan sungguhan hanya tersedia bila engine mendukungnya; di mode demo ini simulasi.",
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    });
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(rich_semibold(
                                    "Panggilan Suara",
                                    13.5,
                                    egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                ))
                                .fill(ACCENT_GREEN)
                                .corner_radius(egui::CornerRadius::same(22))
                                .min_size(egui::vec2(170.0, 42.0)),
                            )
                            .clicked()
                        {
                            action = CallHistoryAction::StartCall {
                                peer_jid: rec.peer_jid.clone(),
                                peer_name: rec.peer_name.clone(),
                                is_video: false,
                                is_group: rec.is_group,
                            };
                        }
                        if ui
                            .add_enabled(
                                calls_video_enabled,
                                egui::Button::new(rich_semibold(
                                    "Panggilan Video",
                                    13.5,
                                    TEXT_BRIGHT,
                                ))
                                .fill(BG_INPUT)
                                .corner_radius(egui::CornerRadius::same(22))
                                .min_size(egui::vec2(170.0, 42.0)),
                            )
                            .on_disabled_hover_text("Panggilan video belum aktif: engine belum mendukungnya atau toggle video mati.")
                            .clicked()
                        {
                            action = CallHistoryAction::StartCall {
                                peer_jid: rec.peer_jid.clone(),
                                peer_name: rec.peer_name.clone(),
                                is_video: true,
                                is_group: rec.is_group,
                            };
                        }
                    });
                } else {
                    ui.label(rich_bold("Panggilan WahaDesk", 22.0, TEXT_BRIGHT));
                    ui.add_space(6.0);
                    ui.label(rich_regular(
                        "Pilih riwayat panggilan di sebelah kiri atau mulai panggilan baru ke nomor uji.",
                        13.5,
                        TEXT_SECONDARY,
                    ));
                    if is_demo_mode {
                        ui.add_space(10.0);
                        if ui
                            .add(
                                egui::Button::new(rich_semibold(
                                    "Simulasikan Panggilan Masuk (Demo L23)",
                                    13.0,
                                    TEXT_BRIGHT,
                                ))
                                .fill(BG_INPUT)
                                .corner_radius(egui::CornerRadius::same(18)),
                            )
                            .clicked()
                        {
                            action = CallHistoryAction::SimulateIncomingDemo;
                        }
                    }
                }

                ui.add_space(24.0);
                if render_device_selector(
                    ui,
                    &mut state.machine.devices,
                    &mut state.machine.audio.config,
                    &mut state.machine.video.config,
                ) {
                    action = CallHistoryAction::DevicesChanged;
                }
            });
        });

    // Quick Dial Modal (+ Panggilan Baru)
    if state.dial_dialog_open {
        let mut close_dlg = false;
        egui::Window::new("Mulai Panggilan Baru")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(rich_regular(
                    "Gunakan hanya nomor uji saat memverifikasi fitur panggilan (§0).",
                    12.0,
                    TEXT_SECONDARY,
                ));
                ui.add_space(8.0);
                ui.label(rich_medium("Nama Kontak:", 12.5, TEXT_PRIMARY));
                ui.text_edit_singleline(&mut state.dial_peer_name);
                ui.add_space(6.0);
                ui.label(rich_medium("Nomor / JID WhatsApp:", 12.5, TEXT_PRIMARY));
                ui.text_edit_singleline(&mut state.dial_peer_jid);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Batal").clicked() {
                        close_dlg = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let valid = !state.dial_peer_jid.trim().is_empty();
                        if ui
                            .add_enabled(valid, egui::Button::new("Panggil Suara"))
                            .clicked()
                        {
                            let jid = state.dial_peer_jid.trim().to_string();
                            let name = if state.dial_peer_name.trim().is_empty() {
                                jid.clone()
                            } else {
                                state.dial_peer_name.trim().to_string()
                            };
                            action = CallHistoryAction::StartCall {
                                peer_jid: jid,
                                peer_name: name,
                                is_video: false,
                                is_group: false,
                            };
                            close_dlg = true;
                        }
                        if calls_video_enabled
                            && ui
                                .add_enabled(valid, egui::Button::new("Panggil Video"))
                                .clicked()
                        {
                            let jid = state.dial_peer_jid.trim().to_string();
                            let name = if state.dial_peer_name.trim().is_empty() {
                                jid.clone()
                            } else {
                                state.dial_peer_name.trim().to_string()
                            };
                            action = CallHistoryAction::StartCall {
                                peer_jid: jid,
                                peer_name: name,
                                is_video: true,
                                is_group: false,
                            };
                            close_dlg = true;
                        }
                    });
                });
            });
        if close_dlg {
            state.dial_dialog_open = false;
        }
    }

    action
}

/// F10-06: Inline call event pill rendered inside a conversation feed.
pub fn render_conversation_call_row(ui: &mut egui::Ui, rec: &CallRecord) {
    ui.vertical_centered(|ui| {
        egui::Frame::new()
            .fill(BG_DATE_PILL_ALT)
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let is_missed = matches!(rec.outcome.as_str(), "missed" | "failed");
                    inline_icon(
                        ui,
                        if rec.is_video {
                            Icon::Video
                        } else {
                            Icon::Phone
                        },
                        14.0,
                        if is_missed {
                            ACCENT_DANGER
                        } else {
                            ACCENT_GREEN
                        },
                    );
                    let label = if rec.duration_s > 0 {
                        format!(
                            "Panggilan {} {} · {}",
                            if rec.is_video { "video" } else { "suara" },
                            if rec.direction == "outgoing" {
                                "keluar"
                            } else {
                                "masuk"
                            },
                            CallsUiState::format_duration(rec.duration_s)
                        )
                    } else {
                        format!(
                            "Panggilan {} ({})",
                            if rec.is_video { "video" } else { "suara" },
                            rec.outcome
                        )
                    };
                    ui.label(rich_medium(
                        label,
                        12.0,
                        if is_missed {
                            ACCENT_DANGER
                        } else {
                            TEXT_PRIMARY
                        },
                    ));
                });
            });
    });
}
