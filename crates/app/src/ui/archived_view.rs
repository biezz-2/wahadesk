use chrono::NaiveDate;
use eframe::egui;
use std::collections::HashMap;
use wahadesk_core::Chat;

use crate::app_state::PageLoadState;
use crate::theme::*;
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::helpers::{format_short_time_with_today, truncate_preview};
use crate::ui::icons::{icon_button, inline_icon, Icon};

pub enum ArchivedViewAction {
    None,
    BackToChats,
    SelectChat(String),
    UnarchiveChat(String),
    Refresh,
}

/// F5-07 (Layar 07 — Diarsipkan): Replaces the entire Column 2 (`412px`) with full-bleed rows,
/// `64px` header `← Diarsipkan`, `58px` keep-archived banner (`#2B2E2E` border),
/// `#2A2F32` selected row fill, and `#25D366` (`BRAND_WA_GREEN`, D4) unread badge.
#[allow(clippy::too_many_arguments)]
pub fn render_archived_sidebar(
    ctx: &egui::Context,
    chats: &[Chat],
    selected_chat_id: Option<&str>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    keep_archived: bool,
    today: NaiveDate,
    page_state: &PageLoadState,
) -> ArchivedViewAction {
    let mut action = ArchivedViewAction::None;
    let archived: Vec<&Chat> = chats.iter().filter(|c| c.is_archived).collect();

    egui::SidePanel::left("wahadesk_archived_sidebar")
        .resizable(false)
        .exact_width(crate::ui::responsive::chat_sidebar_width(ctx))
        .frame(
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [panel_rect.right_top(), panel_rect.right_bottom()],
                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
            );

            // 64px Header: ← Diarsipkan
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(40.0);
                    ui.horizontal(|ui| {
                        if icon_button(
                            ui,
                            Icon::Back,
                            18.0,
                            egui::vec2(36.0, 36.0),
                            TEXT_BRIGHT,
                            BG_HOVER_SUBTLE,
                            "Kembali ke daftar chat",
                        )
                        .clicked()
                        {
                            action = ArchivedViewAction::BackToChats;
                        }
                        ui.add_space(8.0);
                        ui.label(rich_semibold("Diarsipkan", 18.0, TEXT_BRIGHT));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if icon_button(
                                    ui,
                                    Icon::Refresh,
                                    16.0,
                                    egui::vec2(36.0, 36.0),
                                    TEXT_BRIGHT,
                                    BG_HOVER_SUBTLE,
                                    "Muat ulang arsip",
                                )
                                .clicked()
                                {
                                    action = ArchivedViewAction::Refresh;
                                }
                            },
                        );
                    });
                });

            // 58px Banner with #2B2E2E border following phone keep-archived setting
            let banner_copy = if keep_archived {
                "Obrolan ini tetap diarsipkan meskipun pesan baru diterima."
            } else {
                "Obrolan akan keluar dari arsip ketika pesan baru diterima."
            };
            egui::Frame::new()
                .fill(BG_SURFACE)
                .stroke(egui::Stroke::new(1.0_f32, BORDER_DRAWER))
                .inner_margin(egui::Margin::symmetric(20, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(34.0);
                    ui.centered_and_justified(|ui| {
                        ui.label(rich_regular(banner_copy, 12.5, TEXT_SECONDARY));
                    });
                });

            match page_state {
                PageLoadState::Loading | PageLoadState::Idle => {
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.spinner();
                        ui.label(rich_regular(
                            "Memuat obrolan terarsip...",
                            13.0,
                            TEXT_SECONDARY,
                        ));
                    });
                    if archived.is_empty() {
                        return;
                    }
                }
                PageLoadState::Failed(err) => {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(rich_regular(
                            format!("Gagal memuat arsip: {err}"),
                            13.0,
                            ACCENT_DANGER,
                        ));
                        ui.add_space(8.0);
                        if ui.button("Coba lagi").clicked() {
                            action = ArchivedViewAction::Refresh;
                        }
                    });
                    if archived.is_empty() {
                        return;
                    }
                }
                PageLoadState::Loaded => {}
            }

            if archived.is_empty() {
                ui.add_space(64.0);
                ui.vertical_centered(|ui| {
                    ui.label(rich_regular(
                        "Tidak ada obrolan yang diarsipkan.",
                        13.5,
                        TEXT_SECONDARY,
                    ));
                });
                return;
            }

            // Full-bleed 68px rows (selected #2A2F32, unread badge #25D366 BRAND_WA_GREEN per D4)
            egui::ScrollArea::vertical()
                .id_salt("archived_chat_rows")
                .auto_shrink([false; 2])
                .show_rows(ui, 68.0, archived.len(), |ui, row_range| {
                    for row_idx in row_range {
                        let chat = archived[row_idx];
                        let is_selected = selected_chat_id == Some(chat.chat_id.as_str());
                        let photo = avatar_textures.get(&chat.chat_id);

                        let (row_rect, row_resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 68.0),
                            egui::Sense::click(),
                        );
                        let hovered = row_resp.hovered();
                        let fill = if is_selected {
                            BG_SELECTED
                        } else if hovered {
                            BG_HOVER_SUBTLE
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        if fill != egui::Color32::TRANSPARENT {
                            ui.painter().rect_filled(row_rect, 0.0, fill);
                        }

                        let mut unarchive_clicked = false;
                        let inner = row_rect.shrink2(egui::vec2(16.0, 10.0));
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                draw_circle_avatar(ui, 46.0, &chat.name, photo, None);
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(rich_medium(
                                            truncate_preview(&chat.name, 22),
                                            15.0,
                                            TEXT_PRIMARY,
                                        ));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let ts = format_short_time_with_today(
                                                    chat.last_message_ts.unwrap_or(0),
                                                    today,
                                                );
                                                ui.label(rich_regular(
                                                    ts,
                                                    11.5,
                                                    if chat.unread_count > 0 {
                                                        BRAND_WA_GREEN
                                                    } else {
                                                        TEXT_SECONDARY
                                                    },
                                                ));
                                            },
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        let prev =
                                            chat.last_message_preview.as_deref().unwrap_or("");
                                        ui.label(rich_regular(
                                            truncate_preview(prev, 26),
                                            13.0,
                                            ICON_MUTED,
                                        ));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if hovered
                                                    && ui
                                                        .add(
                                                            egui::Button::new(rich_medium(
                                                                "Batalkan arsip",
                                                                11.0,
                                                                BRAND_WA_GREEN,
                                                            ))
                                                            .fill(ACTIVE_PILL_BG)
                                                            .corner_radius(
                                                                egui::CornerRadius::same(10),
                                                            ),
                                                        )
                                                        .clicked()
                                                {
                                                    unarchive_clicked = true;
                                                }
                                                if chat.unread_count > 0 {
                                                    let (br, _) = ui.allocate_exact_size(
                                                        egui::vec2(20.0, 20.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        br.center(),
                                                        10.0,
                                                        BRAND_WA_GREEN,
                                                    );
                                                    ui.painter().text(
                                                        br.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        chat.unread_count.min(99).to_string(),
                                                        font_bold(10.5),
                                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                                    );
                                                }
                                                if chat.muted_until.is_some() {
                                                    inline_icon(ui, Icon::Mute, 12.0, ICON_MUTED);
                                                }
                                            },
                                        );
                                    });
                                });
                            });
                        });

                        // Bottom 1px subtle separator
                        ui.painter().line_segment(
                            [
                                egui::pos2(row_rect.left() + 74.0, row_rect.bottom() - 0.5),
                                egui::pos2(row_rect.right(), row_rect.bottom() - 0.5),
                            ],
                            egui::Stroke::new(1.0_f32, BORDER_DIVIDER_SOFT),
                        );

                        row_resp.context_menu(|ui| {
                            if ui.button("Batalkan arsip").clicked() {
                                unarchive_clicked = true;
                                ui.close_menu();
                            }
                        });

                        if unarchive_clicked {
                            action = ArchivedViewAction::UnarchiveChat(chat.chat_id.clone());
                        } else if row_resp.clicked() {
                            action = ArchivedViewAction::SelectChat(chat.chat_id.clone());
                        }
                    }
                });
        });

    action
}
