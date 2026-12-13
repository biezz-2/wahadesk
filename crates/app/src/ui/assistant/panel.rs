use crate::theme::*;
use crate::ui::assistant::approval::{render_approval_card, ApprovalCardAction};
use crate::ui::assistant::tool_card::{extract_message_citations, render_tool_card};
use crate::ui::assistant::AssistantUiState;
use crate::ui::icons::{icon_button, inline_icon, Icon};
use eframe::egui;
use wahadesk_assistant::neutralize_auto_loaded_images;

pub enum AssistantPanelAction {
    None,
    SendPrompt(String),
    CancelStream,
    NewSession,
    SelectSession(usize),
    ApproveTool {
        id: String,
        edited_body: Option<String>,
    },
    RejectTool {
        id: String,
    },
    JumpToMessage {
        chat_id: String,
        message_id: String,
    },
    TriggerKillSwitch,
    OpenSettings,
}

const SUGGESTION_CHIPS: &[(&str, &str)] = &[
    ("U1: Ringkas belum dibaca", "Ringkas semua pesan yang belum dibaca lintas chat, urut prioritas tanpa menandai terbaca."),
    ("U2: Menunggu balasan", "Siapa saja yang sedang menunggu balasan saya? Buatkan draf balasan untuk mereka."),
    ("U3: Cari info penting", "Kapan Budi mengirim invoice atau informasi pembayaran? Sertakan sumber pesannya."),
    ("U4: Ringkas grup aktif", "Ringkas obrolan grup yang sedang aktif: keputusan, pertanyaan terbuka, tugas, dan tenggat."),
];

/// L21 & F9-U01: Dedicated Assistant View (Col 2 sessions + Col 3 conversation, tool cards,
/// approval cards, U1–U4 suggestion chips, and global Kill Switch).
pub fn render_assistant_view(
    ctx: &egui::Context,
    state: &mut AssistantUiState,
) -> AssistantPanelAction {
    let mut action = AssistantPanelAction::None;

    // Col 2: Assistant Sessions Sidebar (412px)
    egui::SidePanel::left("wahadesk_assistant_sessions")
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
                        inline_icon(ui, Icon::Assistant, 20.0, ACCENT_BLUE);
                        ui.label(rich_bold("Asisten WahaDesk (lokal eksperimental)", 18.0, TEXT_BRIGHT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                Icon::Settings,
                                16.0,
                                egui::vec2(32.0, 32.0),
                                ICON_MUTED,
                                BG_HOVER_SUBTLE,
                                "Setelan Asisten AI",
                            )
                            .clicked()
                            {
                                action = AssistantPanelAction::OpenSettings;
                            }
                        });
                    });
                    ui.add_space(10.0);
                    if ui
                        .add(
                            egui::Button::new(rich_semibold(
                                "+ Sesi Baru",
                                13.0,
                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                            ))
                            .fill(ACCENT_GREEN)
                            .corner_radius(egui::CornerRadius::same(18))
                            .min_size(egui::vec2(ui.available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        action = AssistantPanelAction::NewSession;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::Button::new(rich_semibold(
                                "Hentikan Asisten (Kill Switch)",
                                12.0,
                                egui::Color32::WHITE,
                            ))
                            .fill(ACCENT_DANGER)
                            .corner_radius(egui::CornerRadius::same(16))
                            .min_size(egui::vec2(ui.available_width(), 32.0)),
                        )
                        .clicked()
                    {
                        action = AssistantPanelAction::TriggerKillSwitch;
                    }
                });

            let (d, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(d, 0.0, BORDER_SUBTLE);

            egui::ScrollArea::vertical()
                .id_salt("assistant_sessions_list")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    for (i, sess) in state.sessions.iter().enumerate() {
                        let active = i == state.active_session_idx;
                        ui.push_id(&sess.id, |ui| {
                            let (r, resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 54.0),
                                egui::Sense::click(),
                            );
                            if active {
                                ui.painter().rect_filled(r, 0.0, BG_SELECTED_OVERLAY);
                            } else if resp.hovered() {
                                ui.painter().rect_filled(r, 0.0, BG_HOVER_SUBTLE);
                            }
                            ui.painter().text(
                                egui::pos2(r.left() + 18.0, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                &sess.title,
                                font_medium(14.0),
                                TEXT_PRIMARY,
                            );
                            if resp.clicked() {
                                action = AssistantPanelAction::SelectSession(i);
                            }
                        });
                    }
                });
        });

    // Col 3: Assistant Conversation Area
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_SURFACE).inner_margin(0.0))
        .show(ctx, |ui| {
            // Header
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(22, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(rich_semibold(
                            "Mode lokal eksperimental (provider AI belum tersambung untuk chat)".to_string()
                                + &format!(
                                " - konfigurasi: {} · {}",
                                state.provider_cfg.name, state.provider_cfg.model
                            ),
                            15.0,
                            TEXT_BRIGHT,
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if state.policy.session_tainted {
                                egui::Frame::new()
                                    .fill(egui::Color32::from_rgb(0x35, 0x27, 0x1E))
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.label(rich_medium(
                                            "Sesi Tainted (Konfirmasi Wajib)",
                                            11.0,
                                            egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                                        ));
                                    });
                            }
                        });
                    });
                });
            let (hd, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(hd, 0.0, BORDER_SUBTLE);

            let feed_h = (ui.available_height() - 78.0).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt("assistant_conv_feed")
                .max_height(feed_h)
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(24, 16))
                        .show(ui, |ui| {
                            let msgs = state
                                .sessions
                                .get(state.active_session_idx)
                                .map(|s| s.messages.as_slice())
                                .unwrap_or(&[]);

                            if msgs.is_empty() && state.pending_approvals.is_empty() {
                                ui.add_space(48.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(rich_semibold(
                                        "Halo! Ada yang bisa Asisten WahaDesk bantu?",
                                        20.0,
                                        TEXT_BRIGHT,
                                    ));
                                    ui.add_space(6.0);
                                    ui.label(rich_regular(
                                        "Provider AI belum tersambung untuk chat: jawaban saat ini hanya ringkasan lokal pesan belum dibaca. Chat terkunci dan pesan sekali lihat dikecualikan.",
                                        12.5,
                                        TEXT_SECONDARY,
                                    ));
                                    ui.add_space(18.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (chip_idx, &(chip_lbl, prompt)) in
                                            SUGGESTION_CHIPS.iter().enumerate()
                                        {
                                            let chip_resp = ui.add_enabled(
                                                chip_idx == 0,

                                                    egui::Button::new(rich_medium(
                                                        chip_lbl,
                                                        12.5,
                                                        ACTIVE_PILL_TEXT,
                                                    ))
                                                    .fill(ACTIVE_PILL_BG)
                                                    .corner_radius(egui::CornerRadius::same(16)),
                                                );
                                            let chip_resp = if chip_idx == 0 {
                                                chip_resp
                                            } else {
                                                chip_resp.on_disabled_hover_text(
                                                    "Belum didukung jawaban lokal saat ini",
                                                )
                                            };
                                            if chip_resp.clicked() {
                                                action =
                                                    AssistantPanelAction::SendPrompt(prompt.into());
                                            }
                                        }
                                    });
                                });
                            } else {
                                for m in msgs {
                                    let fill = if m.is_user {
                                        BUBBLE_OUT
                                    } else {
                                        BUBBLE_IN
                                    };
                                    for tc in &m.tool_cards {
                                        render_tool_card(ui, tc);
                                        ui.add_space(6.0);
                                    }
                                    let safe_text = neutralize_auto_loaded_images(&m.text);
                                    egui::Frame::new()
                                        .fill(fill)
                                        .corner_radius(egui::CornerRadius::same(12))
                                        .inner_margin(egui::Margin::symmetric(14, 10))
                                        .show(ui, |ui| {
                                            ui.set_max_width(680.0);
                                            ui.add(
                                                egui::Label::new(rich_regular(
                                                    &safe_text,
                                                    13.5,
                                                    TEXT_PRIMARY,
                                                ))
                                                .wrap(),
                                            );
                                            // Clickable source citations [msg:chat_id:msg_id]
                                            let cites = extract_message_citations(&safe_text);
                                            if !cites.is_empty() {
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    for (i, (cid, mid)) in
                                                        cites.into_iter().enumerate()
                                                    {
                                                        if ui
                                                            .small_button(format!(
                                                                "Lompat ke Sumber #{}",
                                                                i + 1
                                                            ))
                                                            .clicked()
                                                        {
                                                            action =
                                                                AssistantPanelAction::JumpToMessage {
                                                                    chat_id: cid,
                                                                    message_id: mid,
                                                                };
                                                        }
                                                    }
                                                });
                                            }
                                        });
                                    ui.add_space(10.0);
                                }
                            }

                            // Pending F9-S03 Approval Cards
                            for req in state.pending_approvals.clone() {
                                ui.add_space(8.0);
                                match render_approval_card(
                                    ui,
                                    &req,
                                    &mut state.focused_approval_id,
                                    &mut state.editing_approval_body,
                                ) {
                                    ApprovalCardAction::Approve { id, edited_body } => {
                                        action = AssistantPanelAction::ApproveTool {
                                            id,
                                            edited_body,
                                        };
                                    }
                                    ApprovalCardAction::Reject { id } => {
                                        action = AssistantPanelAction::RejectTool { id };
                                    }
                                    ApprovalCardAction::None => {}
                                }
                            }
                        });
                });

            // Bottom Assistant Composer Pill
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::symmetric(20, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::Frame::new()
                        .fill(BG_INPUT)
                        .corner_radius(egui::CornerRadius::same(24))
                        .inner_margin(egui::Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut state.input_draft)
                                        .frame(false)
                                        .hint_text("Minta ringkasan lokal pesan belum dibaca...")
                                        .desired_width((ui.available_width() - 90.0).max(160.0)),
                                );
                                let enter = edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if (enter || ui.button("Kirim").clicked())
                                    && !state.input_draft.trim().is_empty()
                                {
                                    let p = std::mem::take(&mut state.input_draft);
                                    action = AssistantPanelAction::SendPrompt(p);
                                }
                            });
                        });
                });
        });

    action
}
