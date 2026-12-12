use eframe::egui;

use crate::app_state::WahaDeskApp;
use crate::theme::{
    font_bold, font_medium, font_regular, rich_bold, rich_medium, rich_regular, ACCENT_GREEN,
    ACTIVE_PILL_BG, ACTIVE_PILL_TEXT, BG_ELEVATED, BG_HOVER_SUBTLE, BG_NAV_RAIL, BG_POPOVER,
    BG_SELECTED_OVERLAY, BG_SURFACE, BORDER_DIVIDER_SOFT, BORDER_SUBTLE, ICON_MUTED, SIDEBAR_W,
    TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::avatar::{draw_circle_avatar, paint_stacked_community_avatar};
use crate::ui::helpers::{format_short_time_with_today, truncate_preview, BG_HEADER};
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::status_banner::{
    render_status_banner, should_show_status_banner, StatusBannerAction,
};
use crate::ui::{ChatFilter, NavTab, SettingsSection};
use crate::worker::{AppCommand, WsConnectionState};

impl WahaDeskApp {
    pub(crate) fn render_chat_list_sidebar(
        &mut self,
        ctx: &egui::Context,
        today: chrono::NaiveDate,
    ) {
        let now_secs = ctx.input(|i| i.time);
        let window_focused = ctx.input(|i| i.focused);

        egui::SidePanel::left("whatsapp_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                // Right border 1px #FFFFFF@0.10
                let panel_rect = ui.max_rect();
                ui.painter().line_segment(
                    [panel_rect.right_top(), panel_rect.right_bottom()],
                    egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
                );

                // F4-01: Header 64px (pad 12/18/12/20): wordmark WahaDesk 22px Bold; FAB 36x36 #21C063; More button
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin {
                        left: 20,
                        right: 18,
                        top: 12,
                        bottom: 12,
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(40.0);
                        ui.horizontal(|ui| {
                            ui.label(rich_bold("WahaDesk", 22.0, TEXT_BRIGHT));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // More menu button (⋮)
                                    let more_btn = icon_button(
                                        ui,
                                        Icon::More,
                                        18.0,
                                        egui::vec2(36.0, 36.0),
                                        TEXT_BRIGHT,
                                        BG_HOVER_SUBTLE,
                                        "Menu lainnya",
                                    );
                                    if more_btn.clicked() {
                                        self.sidebar_menu_anchor = more_btn.rect.right_bottom();
                                        self.sidebar_menu_open = !self.sidebar_menu_open;
                                    }
                                    ui.add_space(6.0);

                                    // FAB 36x36 #21C063 with Icon::NewChat #0A0A0A
                                    let (fab_r, fab_resp) = ui.allocate_exact_size(
                                        egui::vec2(36.0, 36.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter()
                                        .circle_filled(fab_r.center(), 18.0, ACCENT_GREEN);
                                    paint_icon(
                                        ui,
                                        Icon::NewChat,
                                        egui::Rect::from_center_size(
                                            fab_r.center(),
                                            egui::vec2(18.0, 18.0),
                                        ),
                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                    );
                                    if fab_resp.on_hover_text("Chat baru").clicked() {
                                        self.show_new_chat = !self.show_new_chat;
                                    }
                                },
                            );
                        });
                    });

                // F4-01: Multi-account switcher bar ONLY when accounts > 1
                if self.accounts.len() > 1 {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 2))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for acc in self.accounts.clone() {
                                    let selected = self.selected_account_id.as_deref()
                                        == Some(acc.id.as_str());
                                    let ws_ok = matches!(
                                        self.ws_states.get(&acc.instance_id),
                                        Some(WsConnectionState::Connected)
                                    );
                                    let dot = if ws_ok && acc.status == "WORKING" {
                                        "● "
                                    } else {
                                        "○ "
                                    };
                                    let label = format!(
                                        "{dot}{}",
                                        acc.display_name.as_deref().unwrap_or(&acc.session_name)
                                    );
                                    let text = if selected {
                                        rich_medium(label, 12.0, ACCENT_GREEN)
                                    } else {
                                        rich_regular(label, 12.0, TEXT_SECONDARY)
                                    };
                                    if ui.selectable_label(selected, text).clicked() {
                                        self.selected_account_id = Some(acc.id.clone());
                                        self.selected_chat_id = None;
                                        self.messages.clear();
                                        if acc.status == "WORKING" {
                                            self.explicit_qr_mode = false;
                                            self.qr_texture = None;
                                            self.qr_session = None;
                                        }
                                        self.send_cmd(AppCommand::SelectAccount {
                                            account_id: acc.id.clone(),
                                        });
                                    }
                                    if acc.status == "SCAN_QR_CODE"
                                        && ui.small_button("QR").clicked()
                                    {
                                        self.explicit_qr_mode = true;
                                        self.send_cmd(AppCommand::FetchQr {
                                            instance_id: acc.instance_id.clone(),
                                            session_name: acc.session_name.clone(),
                                        });
                                    }
                                }
                            });
                        });
                }

                // Inline "Chat baru" input when FAB toggled
                if self.show_new_chat {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 4))
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(BG_ELEVATED)
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.new_chat_phone)
                                                .hint_text("Nomor WA (mis. 62812...)")
                                                .desired_width(ui.available_width() - 62.0),
                                        );
                                        let enter = resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if (enter || ui.button("Buka").clicked())
                                            && !self.new_chat_phone.trim().is_empty()
                                        {
                                            if let Some(acc_id) = self.selected_account_id.clone() {
                                                let phone = self.new_chat_phone.clone();
                                                self.new_chat_phone.clear();
                                                self.show_new_chat = false;
                                                self.send_cmd(AppCommand::StartNewChat {
                                                    account_id: acc_id,
                                                    phone_or_jid: phone,
                                                });
                                            }
                                        }
                                    });
                                });
                        });
                }

                // F4-02: Search pill 379x40, #FFFFFF@0.10, r=20, gap 12
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(16, 4))
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .fill(BG_SELECTED_OVERLAY)
                            .corner_radius(egui::CornerRadius::same(20))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height(24.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    inline_icon(ui, Icon::Search, 15.0, ICON_MUTED);
                                    let clear_reserve = if self.search_query.is_empty() {
                                        6.0
                                    } else {
                                        28.0
                                    };
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.search_query)
                                            .frame(false)
                                            .font(font_regular(13.5))
                                            .hint_text("Cari atau mulai obrolan baru")
                                            .desired_width(
                                                (ui.available_width() - clear_reserve).max(100.0),
                                            ),
                                    );
                                    if resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        && !self.search_query.trim().is_empty()
                                    {
                                        if let Some(acc_id) = self.selected_account_id.clone() {
                                            self.send_cmd(AppCommand::SearchLocal {
                                                account_id: acc_id,
                                                query: self.search_query.trim().to_string(),
                                            });
                                        }
                                    }
                                    if !self.search_query.is_empty()
                                        && icon_button(
                                            ui,
                                            Icon::Close,
                                            13.0,
                                            egui::vec2(22.0, 22.0),
                                            ICON_MUTED,
                                            BG_HOVER_SUBTLE,
                                            "Hapus pencarian",
                                        )
                                        .clicked()
                                    {
                                        self.search_query.clear();
                                        self.search_results.clear();
                                    }
                                });
                            });
                    });

                // F4-03: Filter Chips (32px, r=16, gap 6) OR Tab Header (Archived / Communities / Channels)
                let unread_chats = self
                    .chats
                    .iter()
                    .filter(|c| !c.is_archived && c.unread_count > 0)
                    .count();
                let group_chats = self
                    .chats
                    .iter()
                    .filter(|c| !c.is_archived && c.chat_id.ends_with("@g.us"))
                    .count();
                let archived_chats = self.chats.iter().filter(|c| c.is_archived).count();

                if self.nav_tab == NavTab::Archived {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(BG_NAV_RAIL)
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        if icon_button(
                                            ui,
                                            Icon::Back,
                                            16.0,
                                            egui::vec2(28.0, 28.0),
                                            TEXT_BRIGHT,
                                            BG_HOVER_SUBTLE,
                                            "Kembali ke Obrolan",
                                        )
                                        .clicked()
                                        {
                                            self.nav_tab = NavTab::Chats;
                                        }
                                        ui.label(rich_medium(
                                            format!("Diarsipkan ({archived_chats})"),
                                            14.5,
                                            TEXT_BRIGHT,
                                        ));
                                    });
                                    ui.label(rich_regular(
                                        "Chat ini tetap diarsipkan meskipun pesan baru diterima.",
                                        11.5,
                                        TEXT_SECONDARY,
                                    ));
                                });
                        });
                } else if self.nav_tab == NavTab::Communities {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(BG_NAV_RAIL)
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(rich_medium("Komunitas", 15.5, TEXT_BRIGHT));
                                    ui.label(rich_regular(
                                        format!("Pengumuman & {group_chats} grup yang Anda ikuti"),
                                        12.0,
                                        TEXT_SECONDARY,
                                    ));
                                });
                        });
                } else if self.nav_tab == NavTab::Channels {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(BG_NAV_RAIL)
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(rich_medium("Saluran (Channels)", 15.5, TEXT_BRIGHT));
                                    ui.label(rich_regular(
                                        "Pembaruan saluran WhatsApp yang Anda ikuti",
                                        12.0,
                                        TEXT_SECONDARY,
                                    ));
                                });
                        });
                } else {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                let pills: &[(ChatFilter, String)] = &[
                                    (ChatFilter::All, "Semua".into()),
                                    (
                                        ChatFilter::Unread,
                                        if unread_chats > 0 {
                                            format!("Belum dibaca {unread_chats}")
                                        } else {
                                            "Belum dibaca".into()
                                        },
                                    ),
                                    (ChatFilter::Favorites, "Favorit".into()),
                                    (
                                        ChatFilter::Groups,
                                        if group_chats > 0 {
                                            format!("Grup {group_chats}")
                                        } else {
                                            "Grup".into()
                                        },
                                    ),
                                ];
                                for (filt, lbl) in pills {
                                    let active =
                                        self.chat_filter == *filt && self.selected_label.is_none();
                                    let btn = egui::Button::new(rich_medium(
                                        lbl,
                                        12.5,
                                        if active { ACTIVE_PILL_TEXT } else { ICON_MUTED },
                                    ))
                                    .min_size(egui::vec2(0.0, 32.0))
                                    .corner_radius(egui::CornerRadius::same(16))
                                    .fill(if active {
                                        ACTIVE_PILL_BG
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .stroke(if active {
                                        egui::Stroke::NONE
                                    } else {
                                        egui::Stroke::new(1.0_f32, BORDER_SUBTLE)
                                    });
                                    if ui.add(btn).clicked() {
                                        self.chat_filter = *filt;
                                        self.selected_label = None;
                                    }
                                }

                                // Label / Daftar dropdown chip (active label gets an inline × reset)
                                let lbl_active =
                                    self.selected_label.is_some() || self.label_filter_open;
                                let lbl_text = self
                                    .selected_label
                                    .as_deref()
                                    .map(|l| format!("{l} ▾"))
                                    .unwrap_or_else(|| "Daftar ▾".to_string());
                                let lbl_btn = ui.add(
                                    egui::Button::new(rich_medium(
                                        lbl_text,
                                        12.5,
                                        if lbl_active {
                                            ACTIVE_PILL_TEXT
                                        } else {
                                            ICON_MUTED
                                        },
                                    ))
                                    .min_size(egui::vec2(0.0, 32.0))
                                    .corner_radius(egui::CornerRadius::same(16))
                                    .fill(if lbl_active {
                                        ACTIVE_PILL_BG
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .stroke(if lbl_active {
                                        egui::Stroke::NONE
                                    } else {
                                        egui::Stroke::new(1.0_f32, BORDER_SUBTLE)
                                    }),
                                );
                                if lbl_btn.clicked() {
                                    self.label_filter_anchor = lbl_btn.rect.left_bottom();
                                    self.label_filter_open = !self.label_filter_open;
                                }
                                if self.selected_label.is_some()
                                    && icon_button(
                                        ui,
                                        Icon::Close,
                                        12.0,
                                        egui::vec2(26.0, 26.0),
                                        ACTIVE_PILL_TEXT,
                                        ACTIVE_PILL_BG,
                                        "Hapus filter label",
                                    )
                                    .clicked()
                                {
                                    self.selected_label = None;
                                }
                            });
                        });

                    // F4-04: Dedicated 46px Diarsipkan row (pad 0/22, Icon::Archive 16x16 #21C063, count right)
                    if archived_chats > 0 {
                        let (ar, aresp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 46.0),
                            egui::Sense::click(),
                        );
                        if aresp.hovered() {
                            ui.painter().rect_filled(ar, 0.0, BG_HOVER_SUBTLE);
                        }
                        paint_icon(
                            ui,
                            Icon::Archive,
                            egui::Rect::from_center_size(
                                egui::pos2(ar.left() + 30.0, ar.center().y),
                                egui::vec2(16.0, 16.0),
                            ),
                            ACCENT_GREEN,
                        );
                        ui.painter().text(
                            egui::pos2(ar.left() + 56.0, ar.center().y),
                            egui::Align2::LEFT_CENTER,
                            "Diarsipkan",
                            font_medium(14.5),
                            TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            egui::pos2(ar.right() - 22.0, ar.center().y),
                            egui::Align2::RIGHT_CENTER,
                            archived_chats.to_string(),
                            font_medium(12.5),
                            ACCENT_GREEN,
                        );
                        if aresp.clicked() {
                            self.nav_tab = NavTab::Archived;
                        }
                        let (d, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(d, 0.0, BORDER_DIVIDER_SOFT);
                    }
                }

                // Compute visible filtered indices
                let q_lower = self.search_query.trim().to_ascii_lowercase();
                let visible_indices: Vec<usize> = self
                    .chats
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        let matches_tab = match self.nav_tab {
                            NavTab::Archived => c.is_archived,
                            NavTab::Channels => c.is_channel || c.chat_id.ends_with("@newsletter"),
                            NavTab::Communities => !c.is_archived && c.chat_id.ends_with("@g.us"),
                            _ => match self.chat_filter {
                                ChatFilter::All => !c.is_archived && !c.is_channel,
                                ChatFilter::Unread => !c.is_archived && c.unread_count > 0,
                                ChatFilter::Favorites => {
                                    !c.is_archived
                                        && (c.is_favorite
                                            || self.favorite_chats.contains(&c.chat_id))
                                }
                                ChatFilter::Groups => {
                                    !c.is_archived && c.chat_id.ends_with("@g.us")
                                }
                            },
                        };
                        if !matches_tab {
                            return false;
                        }
                        if let Some(ref lbl) = self.selected_label {
                            let has_lbl = self
                                .chat_labels
                                .get(&c.chat_id)
                                .map(|set| set.contains(lbl))
                                .unwrap_or(false);
                            if !has_lbl {
                                return false;
                            }
                        }
                        if !q_lower.is_empty() {
                            let in_name = c.name.to_ascii_lowercase().contains(&q_lower);
                            let in_prev = c
                                .last_message_preview
                                .as_deref()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .contains(&q_lower);
                            return in_name || in_prev;
                        }
                        true
                    })
                    .map(|(idx, _)| idx)
                    .collect();

                // Reserve bottom 64px ONLY when F4-18 Status Banner is visible
                let banner_visible =
                    should_show_status_banner(&self.engine_health, self.unhealthy_since, now_secs);
                let banner_reserve = if banner_visible { 68.0 } else { 0.0 };
                let list_h = (ui.available_height() - banner_reserve).max(120.0);

                let mut clicked_chat_id: Option<String> = None;
                let mut quick_menu_target: Option<(String, egui::Pos2)> = None;
                let mut avatar_fetch_queue: Vec<(String, String)> = Vec::new();
                let active_acc_for_av = self.selected_account_id.clone();

                // F4-05: Virtualized chat rows (68px rows, r=12, pad 8/12, gap 12)
                egui::ScrollArea::vertical()
                    .id_salt("virtual_chat_list")
                    .max_height(list_h)
                    .auto_shrink([false; 2])
                    .show_rows(ui, 68.0, visible_indices.len(), |ui, row_range| {
                        for row_idx in row_range {
                            let idx = visible_indices[row_idx];
                            let chat = &self.chats[idx];

                            if let Some(ref acc_id) = active_acc_for_av {
                                if !self.avatar_textures.contains_key(&chat.chat_id)
                                    && self.avatar_requested.insert(chat.chat_id.clone())
                                {
                                    avatar_fetch_queue.push((acc_id.clone(), chat.chat_id.clone()));
                                }
                            }

                            let is_selected =
                                self.selected_chat_id.as_deref() == Some(chat.chat_id.as_str());
                            let is_muted = chat.muted_until.is_some()
                                || self.muted_chats.contains(&chat.chat_id);
                            let photo = self.avatar_textures.get(&chat.chat_id);
                            let draft_text = self.drafts.get(&chat.chat_id);

                            let row_outer = egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(8, 1))
                                .show(ui, |ui| {
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 66.0),
                                        egui::Sense::click(),
                                    );
                                    let hovered = row_resp.hovered();
                                    let fill = if is_selected {
                                        BG_SELECTED_OVERLAY
                                    } else if hovered {
                                        BG_HOVER_SUBTLE
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    };
                                    if fill != egui::Color32::TRANSPARENT {
                                        ui.painter().rect_filled(row_rect, 12.0, fill);
                                    }

                                    let inner = row_rect.shrink2(egui::vec2(12.0, 8.0));
                                    ui.allocate_new_ui(
                                        egui::UiBuilder::new().max_rect(inner),
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 12.0;

                                                // Avatar: 46x46 circle or stacked community avatar (F5-06)
                                                if let Some(ref cjid) = chat.community_jid {
                                                    let parent_name = self
                                                        .communities
                                                        .iter()
                                                        .find(|cm| &cm.jid == cjid)
                                                        .map(|cm| cm.name.as_str())
                                                        .unwrap_or("Komunitas");
                                                    let (av_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(46.0, 46.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    paint_stacked_community_avatar(
                                                        ui,
                                                        av_rect,
                                                        parent_name,
                                                        self.avatar_textures.get(cjid),
                                                        &chat.name,
                                                        photo,
                                                    );
                                                } else {
                                                    draw_circle_avatar(
                                                        ui, 46.0, &chat.name, photo, None,
                                                    );
                                                }

                                                ui.vertical(|ui| {
                                                    ui.set_width(ui.available_width());
                                                    // Top line: name 15px + time 11.5px (#21C063 if unread)
                                                    ui.horizontal(|ui| {
                                                        ui.label(rich_medium(
                                                            truncate_preview(&chat.name, 22),
                                                            15.0,
                                                            TEXT_PRIMARY,
                                                        ));
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                let ts_str =
                                                                    format_short_time_with_today(
                                                                        chat.last_message_ts
                                                                            .unwrap_or(0),
                                                                        today,
                                                                    );
                                                                let ts_color =
                                                                    if chat.unread_count > 0 {
                                                                        ACCENT_GREEN
                                                                    } else {
                                                                        TEXT_SECONDARY
                                                                    };
                                                                ui.label(rich_regular(
                                                                    ts_str, 11.5, ts_color,
                                                                ));
                                                            },
                                                        );
                                                    });

                                                    // Bottom line: preview 13px @0.60 + status icons + unread badge + hover chevron
                                                    ui.horizontal(|ui| {
                                                        if let Some(draft) = draft_text {
                                                            ui.label(rich_medium(
                                                                "Draf:",
                                                                13.0,
                                                                ACCENT_GREEN,
                                                            ));
                                                            ui.label(rich_regular(
                                                                truncate_preview(draft, 21),
                                                                13.0,
                                                                ICON_MUTED,
                                                            ));
                                                        } else {
                                                            let prev = chat
                                                                .last_message_preview
                                                                .as_deref()
                                                                .unwrap_or("");
                                                            ui.label(rich_regular(
                                                                truncate_preview(prev, 27),
                                                                13.0,
                                                                ICON_MUTED,
                                                            ));
                                                        }

                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.spacing_mut().item_spacing.x =
                                                                    5.0;
                                                                if hovered {
                                                                    let chev = icon_button(
                                                                        ui,
                                                                        Icon::ChevronDown,
                                                                        13.0,
                                                                        egui::vec2(20.0, 20.0),
                                                                        ICON_MUTED,
                                                                        BG_HOVER_SUBTLE,
                                                                        "Menu cepat obrolan",
                                                                    );
                                                                    if chev.clicked() {
                                                                        quick_menu_target = Some((
                                                                            chat.chat_id.clone(),
                                                                            chev.rect
                                                                                .right_bottom(),
                                                                        ));
                                                                    }
                                                                }
                                                                if chat.unread_count > 0 {
                                                                    let (br, _) = ui
                                                                        .allocate_exact_size(
                                                                            egui::vec2(20.0, 20.0),
                                                                            egui::Sense::hover(),
                                                                        );
                                                                    ui.painter().circle_filled(
                                                                        br.center(),
                                                                        10.0,
                                                                        ACCENT_GREEN,
                                                                    );
                                                                    ui.painter().text(
                                                                        br.center(),
                                                                        egui::Align2::CENTER_CENTER,
                                                                        chat.unread_count
                                                                            .min(99)
                                                                            .to_string(),
                                                                        font_bold(10.5),
                                                                        egui::Color32::from_rgb(
                                                                            0x0A, 0x0A, 0x0A,
                                                                        ),
                                                                    );
                                                                }
                                                                if chat.is_pinned {
                                                                    inline_icon(
                                                                        ui,
                                                                        Icon::Pin,
                                                                        11.0,
                                                                        ICON_MUTED,
                                                                    );
                                                                }
                                                                if is_muted {
                                                                    inline_icon(
                                                                        ui,
                                                                        Icon::Mute,
                                                                        12.0,
                                                                        ICON_MUTED,
                                                                    );
                                                                }
                                                                if chat.is_locked {
                                                                    inline_icon(
                                                                        ui,
                                                                        Icon::Lock,
                                                                        11.0,
                                                                        ACCENT_GREEN,
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                            });
                                        },
                                    );
                                    row_resp
                                });

                            if row_outer.inner.clicked() && quick_menu_target.is_none() {
                                clicked_chat_id = Some(chat.chat_id.clone());
                            }
                        }
                    });

                // F4-18: Bottom Status Banner pinned at foot of Column 2 (ONLY when unhealthy)
                if banner_visible {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            match render_status_banner(
                                ui,
                                &self.engine_health,
                                self.unhealthy_since,
                                now_secs,
                            ) {
                                StatusBannerAction::RetryNow => {
                                    if let Some(inst) = self.instances.first().cloned() {
                                        self.send_cmd(AppCommand::ConnectWebSocket {
                                            instance_id: inst.id,
                                            auth_mode: self.ws_auth_mode,
                                        });
                                    }
                                    self.banner_info =
                                        Some("Mencoba menyambungkan ulang ke engine...".into());
                                }
                                StatusBannerAction::Relink => {
                                    self.explicit_qr_mode = true;
                                    if let Some(acc) = self.current_account().cloned() {
                                        self.send_cmd(AppCommand::FetchQr {
                                            instance_id: acc.instance_id,
                                            session_name: acc.session_name,
                                        });
                                    }
                                }
                                StatusBannerAction::LearnMoreBan => {
                                    self.ban_info_modal_open = true;
                                }
                                StatusBannerAction::RestartEngine => {
                                    self.send_cmd(AppCommand::Bootstrap);
                                    self.banner_info =
                                        Some("Menyalakan ulang mesin WahaDesk...".into());
                                }
                                StatusBannerAction::None => {}
                            }
                        });
                }

                for (account_id, chat_id) in avatar_fetch_queue {
                    self.send_cmd(AppCommand::FetchAvatar {
                        account_id,
                        chat_id,
                    });
                }

                if let Some((cid, pos)) = quick_menu_target {
                    self.open_chat(cid, window_focused);
                    self.chat_options_anchor = pos;
                    self.chat_options_open = true;
                } else if let Some(cid) = clicked_chat_id {
                    self.open_chat(cid, window_focused);
                }
            });

        // F4-01: Sidebar More (⋮) Popover Menu
        if self.sidebar_menu_open {
            let mut close_menu = false;
            egui::Area::new(egui::Id::new("sidebar_more_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(
                    (self.sidebar_menu_anchor.x - 200.0).max(70.0),
                    self.sidebar_menu_anchor.y + 4.0,
                ))
                .show(ctx, |ui| {
                    let resp = egui::Frame::new()
                        .fill(BG_POPOVER)
                        .corner_radius(egui::CornerRadius::same(12))
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(6, 6))
                        .show(ui, |ui| {
                            ui.set_width(210.0);
                            let items: &[(Icon, &str, u8)] = &[
                                (Icon::NewChat, "Chat baru", 1),
                                (Icon::Communities, "Multi-akun", 2),
                                (Icon::Star, "Pesan berbintang", 3),
                                (Icon::Refresh, "Segarkan obrolan", 4),
                                (Icon::Settings, "Setelan", 5),
                                (Icon::Logout, "Keluar", 6),
                            ];
                            for &(ic, lbl, code) in items {
                                let (r, bresp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 36.0),
                                    egui::Sense::click(),
                                );
                                if bresp.hovered() {
                                    ui.painter().rect_filled(r, 8.0, BG_HOVER_SUBTLE);
                                }
                                let ic_color = if code == 6 {
                                    crate::theme::ACCENT_DANGER
                                } else {
                                    ICON_MUTED
                                };
                                paint_icon(
                                    ui,
                                    ic,
                                    egui::Rect::from_center_size(
                                        egui::pos2(r.left() + 20.0, r.center().y),
                                        egui::vec2(16.0, 16.0),
                                    ),
                                    ic_color,
                                );
                                ui.painter().text(
                                    egui::pos2(r.left() + 42.0, r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    lbl,
                                    font_regular(13.5),
                                    if code == 6 {
                                        crate::theme::ACCENT_DANGER
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                );
                                if bresp.clicked() {
                                    match code {
                                        1 => self.show_new_chat = true,
                                        2 => {
                                            self.nav_tab = NavTab::Settings;
                                            self.settings_section =
                                                SettingsSection::AccountsAndDevices;
                                        }
                                        3 => {
                                            self.banner_info = Some(
                                                "Filter pesan berbintang aktif pada pencarian."
                                                    .into(),
                                            );
                                            self.right_drawer =
                                                crate::ui::RightDrawerMode::SearchMessages;
                                        }
                                        4 => {
                                            if let Some(acc_id) = self.selected_account_id.clone() {
                                                self.send_cmd(AppCommand::SelectAccount {
                                                    account_id: acc_id,
                                                });
                                            }
                                        }
                                        5 => {
                                            self.nav_tab = NavTab::Settings;
                                            self.settings_section = SettingsSection::General;
                                        }
                                        6 => {
                                            if let Some(acc_id) = self.selected_account_id.clone() {
                                                self.send_cmd(AppCommand::LogoutAccount {
                                                    account_id: acc_id,
                                                });
                                            }
                                        }
                                        _ => {}
                                    }
                                    close_menu = true;
                                }
                            }
                        });
                    if ui.input(|i| i.key_pressed(egui::Key::Escape))
                        || (ui.input(|i| i.pointer.any_click())
                            && !resp.response.rect.contains(
                                ui.input(|i| i.pointer.interact_pos().unwrap_or_default()),
                            ))
                    {
                        close_menu = true;
                    }
                });
            if close_menu {
                self.sidebar_menu_open = false;
            }
        }
        let _ = BG_HEADER;
    }
}
