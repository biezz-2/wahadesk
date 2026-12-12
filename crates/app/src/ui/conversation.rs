use chrono::{Local, TimeZone};
use eframe::egui;
use wahadesk_core::MessageDirection;

use crate::app_state::WahaDeskApp;
use crate::theme::{
    rgba_const, rich_medium, rich_regular, rich_semibold, ACCENT_DANGER, ACCENT_GREEN,
    BG_DATE_PILL_ALT, BG_ELEVATED, BG_HOVER_SUBTLE, BG_QUOTE_IN, BG_SURFACE, BORDER_SUBTLE,
    ICON_MUTED, TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::composer::{render_composer_bar, ComposerAction};
use crate::ui::helpers::{
    format_short_time_with_today, sender_name_color, truncate_preview, BG_BUBBLE_IN, BG_BUBBLE_OUT,
    BG_CHAT_CANVAS, BG_HEADER, BG_SIDEBAR, TEXT_MUTED,
};
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::message_bubble::{
    bubble_corner_radius, compute_unread_banner_index, format_date_pill,
    is_dangerous_executable_ext, paint_ack_icon, render_document_card, render_rich_message_text,
    should_group_messages,
};
use crate::ui::{MediaHubTab, RightDrawerMode};
use crate::worker::AppCommand;

impl WahaDeskApp {
    pub(crate) fn render_conversation_panel(
        &mut self,
        ctx: &egui::Context,
        today: chrono::NaiveDate,
    ) {
        let now_secs = ctx.input(|i| i.time);
        let window_focused = ctx.input(|i| i.focused);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(0.0))
            .show(ctx, |ui| {
                // Global local FTS search result strip (when Enter pressed in Col 2 search)
                if !self.search_results.is_empty() {
                    let mut jump_target: Option<(String, String)> = None;
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    format!(
                                        "Hasil Pencarian Lokal ({} pesan)",
                                        self.search_results.len()
                                    ),
                                    13.0,
                                    TEXT_BRIGHT,
                                ));
                                if ui.small_button("Bersihkan").clicked() {
                                    self.search_results.clear();
                                }
                            });
                            for m in self.search_results.iter().take(6) {
                                let row = ui
                                    .selectable_label(
                                        false,
                                        rich_regular(
                                            format!(
                                                "[{}] {}",
                                                m.sender_name
                                                    .as_deref()
                                                    .unwrap_or(m.chat_id.as_str()),
                                                truncate_preview(&m.body, 72)
                                            ),
                                            12.5,
                                            TEXT_SECONDARY,
                                        ),
                                    )
                                    .on_hover_text("Klik untuk melompat ke pesan");
                                if row.clicked() {
                                    jump_target = Some((m.chat_id.clone(), m.message_id.clone()));
                                }
                            }
                        });
                    if let Some((cid, mid)) = jump_target {
                        if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                            self.open_chat(cid, window_focused);
                        }
                        self.scroll_to_message_id = Some(mid.clone());
                        self.highlighted_message_id = Some((mid, now_secs));
                    }
                }

                let Some(chat_id) = self.selected_chat_id.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(rich_semibold("WahaDesk", 28.0, TEXT_PRIMARY));
                            ui.add_space(6.0);
                            ui.label(rich_regular(
                                "Pilih percakapan di panel kiri atau klik tombol + untuk memulai chat.",
                                13.5,
                                TEXT_SECONDARY,
                            ));
                        });
                    });
                    return;
                };

                let chat_snapshot = self.current_chat().cloned();
                let chat_title = chat_snapshot
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| chat_id.clone());
                let is_group = chat_id.ends_with("@g.us");
                let is_channel = chat_id.ends_with("@newsletter");
                let is_locked_chat = chat_snapshot
                    .as_ref()
                    .map(|c| c.is_locked)
                    .unwrap_or(false);
                let locked_behind_pin = is_locked_chat && !self.unlocked_chats.contains(&chat_id);

                // F4-15: Only mark active chat read when window actually has OS focus and chat is unlocked
                if Self::should_send_read_receipt(
                    window_focused,
                    chat_snapshot
                        .as_ref()
                        .map(|c| c.unread_count > 0)
                        .unwrap_or(false),
                    locked_behind_pin,
                ) {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.unread_count = 0;
                    }
                }

                let dynamic_subtitle = if is_group {
                    let cnt = chat_snapshot
                        .as_ref()
                        .map(|c| c.participant_count)
                        .unwrap_or(0);
                    if cnt > 0 {
                        format!("{cnt} anggota · klik untuk info grup")
                    } else {
                        "Grup · klik untuk info grup".to_string()
                    }
                } else if is_channel {
                    "Saluran WhatsApp".to_string()
                } else {
                    let phone_hint = chat_id.split('@').next().unwrap_or("");
                    if phone_hint.chars().all(|c| c.is_ascii_digit()) && !phone_hint.is_empty() {
                        format!("+{phone_hint} · klik untuk info kontak")
                    } else {
                        "Klik untuk info kontak".to_string()
                    }
                };

                // F4-06: Header 64px: avatar 40, title 16px SemiBold, dynamic subtitle; right gap 16
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(40.0);
                        ui.horizontal(|ui| {
                            let header_left = ui
                                .horizontal(|ui| {
                                    draw_circle_avatar(
                                        ui,
                                        40.0,
                                        &chat_title,
                                        self.avatar_textures.get(&chat_id),
                                        None,
                                    );
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.label(rich_semibold(&chat_title, 16.0, TEXT_BRIGHT));
                                        ui.label(rich_regular(
                                            &dynamic_subtitle,
                                            12.0,
                                            TEXT_SECONDARY,
                                        ));
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if header_left.clicked() {
                                self.right_drawer =
                                    if self.right_drawer == RightDrawerMode::GroupInfo {
                                        RightDrawerMode::None
                                    } else {
                                        RightDrawerMode::GroupInfo
                                    };
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;

                                    // More menu (Screen 12)
                                    let more_btn = icon_button(
                                        ui,
                                        Icon::More,
                                        18.0,
                                        egui::vec2(34.0, 34.0),
                                        TEXT_BRIGHT,
                                        BG_HOVER_SUBTLE,
                                        "Menu opsi chat",
                                    );
                                    let more_anchor = more_btn.rect.right_bottom();
                                    if more_btn.clicked() {
                                        self.chat_options_anchor = more_anchor;
                                        self.chat_options_open = !self.chat_options_open;
                                    }

                                    // Search Messages (Screen 10 & 11)
                                    let search_active =
                                        self.right_drawer == RightDrawerMode::SearchMessages;
                                    if icon_button(
                                        ui,
                                        Icon::Search,
                                        17.0,
                                        egui::vec2(34.0, 34.0),
                                        if search_active {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_BRIGHT
                                        },
                                        BG_HOVER_SUBTLE,
                                        "Cari pesan & kalender (Ctrl+F)",
                                    )
                                    .clicked()
                                    {
                                        self.right_drawer = if search_active {
                                            RightDrawerMode::None
                                        } else {
                                            RightDrawerMode::SearchMessages
                                        };
                                    }

                                    // 1x20 vertical divider (F4-06)
                                    let (div_r, _) = ui.allocate_exact_size(
                                        egui::vec2(1.0, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(div_r, 0.0, BORDER_SUBTLE);

                                    // D3 & F4-06: Call button if engine + flag support calls, else Media Hub shortcut with tooltip
                                    let calls_ready = self.feature_flags.calls_audio
                                        && self.engine_capabilities.supports_any_calls();
                                    if calls_ready {
                                        if self.feature_flags.calls_video
                                            && icon_button(
                                                ui,
                                                Icon::VideoCall,
                                                18.0,
                                                egui::vec2(34.0, 34.0),
                                                TEXT_BRIGHT,
                                                BG_HOVER_SUBTLE,
                                                "Mulai panggilan video",
                                            )
                                            .clicked()
                                        {
                                            self.start_outgoing_call(
                                                chat_id.clone(),
                                                chat_title.clone(),
                                                true,
                                                is_group,
                                            );
                                        }
                                        if icon_button(
                                            ui,
                                            Icon::Phone,
                                            17.0,
                                            egui::vec2(34.0, 34.0),
                                            TEXT_BRIGHT,
                                            BG_HOVER_SUBTLE,
                                            "Mulai panggilan suara",
                                        )
                                        .clicked()
                                        {
                                            self.start_outgoing_call(
                                                chat_id.clone(),
                                                chat_title.clone(),
                                                false,
                                                is_group,
                                            );
                                        }
                                    } else if icon_button(
                                        ui,
                                        Icon::Media,
                                        18.0,
                                        egui::vec2(34.0, 34.0),
                                        ICON_MUTED,
                                        BG_HOVER_SUBTLE,
                                        "Media, dokumen & tautan (Panggilan suara/video belum aktif)",
                                    )
                                    .clicked()
                                    {
                                        self.media_hub_scope_chat_id = Some(chat_id.clone());
                                        self.media_hub_tab = MediaHubTab::Media;
                                        self.media_hub_open = true;
                                    }
                                },
                            );
                        });
                    });
                let (hdr_div, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(hdr_div, 0.0, BORDER_SUBTLE);

                // F4-14: Locked Chat PIN Gate — never render message contents before unlocked!
                if locked_behind_pin {
                    ui.centered_and_justified(|ui| {
                        egui::Frame::new()
                            .fill(BG_ELEVATED)
                            .corner_radius(egui::CornerRadius::same(16))
                            .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(egui::Margin::same(28))
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.vertical_centered(|ui| {
                                    let (ic_r, _) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        ic_r.center(),
                                        22.0,
                                        crate::theme::ACTIVE_PILL_BG,
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Lock,
                                        egui::Rect::from_center_size(
                                            ic_r.center(),
                                            egui::vec2(20.0, 20.0),
                                        ),
                                        ACCENT_GREEN,
                                    );
                                    ui.add_space(10.0);
                                    ui.label(rich_semibold(
                                        "Obrolan Terkunci",
                                        17.0,
                                        TEXT_BRIGHT,
                                    ));
                                    ui.add_space(4.0);
                                    let sync_note = if self.engine_capabilities.appstate_sync {
                                        "Masukkan PIN lokal WahaDesk untuk melihat pesan."
                                    } else {
                                        "Kunci aktif hanya di komputer ini. Masukkan PIN lokal untuk membuka."
                                    };
                                    ui.label(rich_regular(sync_note, 12.5, TEXT_SECONDARY));
                                    ui.add_space(12.0);
                                    let pin_edit = ui.add(
                                        egui::TextEdit::singleline(&mut self.pin_input)
                                            .password(true)
                                            .hint_text("Masukkan PIN (4-8 digit)")
                                            .desired_width(220.0),
                                    );
                                    let enter = pin_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if let Some(ref err) = self.pin_error {
                                        ui.add_space(4.0);
                                        ui.label(rich_regular(err, 12.0, ACCENT_DANGER));
                                    }
                                    ui.add_space(10.0);
                                    if enter || ui.button("Buka Kunci Obrolan").clicked() {
                                        let ok = match self.local_pin_hash.as_deref() {
                                            Some(phc_hash) => crate::pin_lock::verify_pin_argon2id(
                                                &self.pin_input,
                                                phc_hash,
                                            ),
                                            None => self.pin_input.trim() == "1234",
                                        };
                                        if ok {
                                            self.unlocked_chats.insert(chat_id.clone());
                                            self.pin_input.clear();
                                            self.pin_error = None;
                                        } else {
                                            self.pin_error = Some(
                                                "PIN salah. Coba lagi atau ubah PIN di Setelan."
                                                    .into(),
                                            );
                                        }
                                    }
                                });
                            });
                    });
                    return;
                }

                // Reserve space for optional Sticker/Emoji/Attach trays + Selection Bar / Composer
                let drawer_h = if self.show_sticker_drawer {
                    220.0
                } else if self.show_emoji_picker || self.show_attach_menu {
                    54.0
                } else {
                    0.0
                };
                let composer_h = if self.selection_mode {
                    68.0
                } else if self.ambiguous_send_warning || self.reply_target.is_some() {
                    108.0
                } else {
                    72.0
                };
                let scroll_h = (ui.available_height() - composer_h - drawer_h).max(120.0);

                let active_acc = self.selected_account_id.clone();
                let mut deferred_reply: Option<(String, String, String)> = None;
                let mut deferred_banner: Option<String> = None;
                let mut deferred_danger_file: Option<String> = None;
                let mut deferred_jump_id: Option<String> = None;
                let mut deferred_enter_select: Option<String> = None;
                let mut deferred_cmds: Vec<AppCommand> = Vec::new();

                let unread_banner_idx =
                    compute_unread_banner_index(&self.messages, self.chat_initial_unread);
                let active_highlight_id = self
                    .highlighted_message_id
                    .as_ref()
                    .and_then(|(id, t0)| if (now_secs - *t0) <= 1.5 { Some(id.clone()) } else { None });
                if self.highlighted_message_id.is_some() && active_highlight_id.is_none() {
                    self.highlighted_message_id = None;
                }
                let mut consume_scroll_target = false;

                egui::ScrollArea::vertical()
                    .id_salt(("chat_msgs", &chat_id))
                    .max_height(scroll_h)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(self.scroll_to_message_id.is_none())
                    .show(ui, |ui| {
                        ui.add_space(14.0);

                        // F4-07: E2EE informational pill at top of feed
                        ui.horizontal(|ui| {
                            let avail = ui.available_width();
                            ui.add_space(((avail - 390.0) * 0.5).max(16.0));
                            egui::Frame::new()
                                .fill(BG_DATE_PILL_ALT)
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        inline_icon(
                                            ui,
                                            Icon::Lock,
                                            12.0,
                                            egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                                        );
                                        ui.label(rich_regular(
                                            "Pesan dan panggilan terenkripsi secara end-to-end.",
                                            11.5,
                                            egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                                        ));
                                    });
                                });
                        });
                        ui.add_space(12.0);

                        let max_bubble_w = (ui.available_width() * 0.66).clamp(240.0, 620.0);
                        let is_multi_party = is_group || is_channel;
                        let mut last_date: Option<chrono::NaiveDate> = None;

                        for msg_idx in 0..self.messages.len() {
                            let msg = &self.messages[msg_idx];

                            // F4-07: Date divider pill when calendar day changes
                            let msg_date = Local
                                .timestamp_opt(msg.timestamp, 0)
                                .single()
                                .map(|dt| dt.date_naive());
                            if msg_date.is_some() && msg_date != last_date {
                                last_date = msg_date;
                                let pill_lbl = format_date_pill(msg.timestamp, today);
                                if !pill_lbl.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        let avail = ui.available_width();
                                        let est_w = (pill_lbl.len() as f32 * 7.2) + 28.0;
                                        ui.add_space(((avail - est_w) * 0.5).max(16.0));
                                        egui::Frame::new()
                                            .fill(BG_DATE_PILL_ALT)
                                            .corner_radius(egui::CornerRadius::same(8))
                                            .inner_margin(egui::Margin::symmetric(12, 5))
                                            .show(ui, |ui| {
                                                ui.label(rich_medium(
                                                    &pill_lbl,
                                                    11.5,
                                                    TEXT_SECONDARY,
                                                ));
                                            });
                                    });
                                    ui.add_space(10.0);
                                }
                            }

                            // F4-07: Unread messages divider banner
                            if unread_banner_idx == Some(msg_idx) && self.chat_initial_unread > 0 {
                                ui.add_space(4.0);
                                egui::Frame::new()
                                    .fill(rgba_const(255, 255, 255, 10))
                                    .inner_margin(egui::Margin::symmetric(16, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let pill_txt = format!(
                                                "{} pesan belum dibaca",
                                                self.chat_initial_unread
                                            );
                                            let avail = ui.available_width();
                                            let est_w = (pill_txt.len() as f32 * 7.2) + 34.0;
                                            ui.add_space(((avail - est_w) * 0.5).max(8.0));
                                            egui::Frame::new()
                                                .fill(BG_DATE_PILL_ALT)
                                                .corner_radius(egui::CornerRadius::same(14))
                                                .inner_margin(egui::Margin::symmetric(14, 5))
                                                .show(ui, |ui| {
                                                    ui.label(rich_medium(
                                                        &pill_txt,
                                                        12.0,
                                                        TEXT_PRIMARY,
                                                    ));
                                                });
                                            // F9-U02: Optional "Ringkas" trigger ONLY when assistant feature is ON
                                            if self.feature_flags.assistant
                                                && ui.small_button("Ringkas").clicked()
                                            {
                                                self.nav_tab = crate::ui::NavTab::Assistant;
                                            }
                                        });
                                    });
                                ui.add_space(8.0);
                            }

                            // F4-08: <5 min message grouping (spacing 3px vs 12px)
                            let is_continuation = msg_idx > 0
                                && unread_banner_idx != Some(msg_idx)
                                && should_group_messages(&self.messages[msg_idx - 1], msg);
                            if msg_idx > 0 {
                                ui.add_space(if is_continuation { 3.0 } else { 12.0 });
                            }

                            let is_out = msg.direction == MessageDirection::Outbound;
                            let mut text = if msg.is_revoked {
                                "[Pesan ditarik]".to_string()
                            } else {
                                msg.body.clone()
                            };
                            if msg.is_edited {
                                text.push_str(" (diedit)");
                            }
                            let time_str = format_short_time_with_today(msg.timestamp, today);
                            let bubble_fill = if is_out { BG_BUBBLE_OUT } else { BG_BUBBLE_IN };
                            let corners = bubble_corner_radius(is_out, is_continuation);

                            let sender_display = msg
                                .sender_name
                                .as_deref()
                                .or(msg.sender_phone.as_deref())
                                .unwrap_or(&chat_title)
                                .to_string();

                            if is_multi_party && !is_out {
                                if let (Some(ref acc_id), Some(ref sjid)) =
                                    (&active_acc, &msg.sender_jid)
                                {
                                    if !self.avatar_textures.contains_key(sjid)
                                        && self.avatar_requested.insert(sjid.clone())
                                    {
                                        deferred_cmds.push(AppCommand::FetchAvatar {
                                            account_id: acc_id.clone(),
                                            chat_id: sjid.clone(),
                                        });
                                    }
                                }
                            }

                            let is_highlighted =
                                active_highlight_id.as_deref() == Some(msg.message_id.as_str());
                            let row_bg = if is_highlighted {
                                rgba_const(0x21, 0xC0, 0x63, 64)
                            } else {
                                egui::Color32::TRANSPARENT
                            };

                            let row_resp = egui::Frame::new()
                                .fill(row_bg)
                                .inner_margin(egui::Margin::symmetric(20, 1))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        // F4-13: Message selection checkbox
                                        if self.selection_mode {
                                            let mut checked = self
                                                .selected_message_ids
                                                .contains(&msg.message_id);
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    self.selected_message_ids
                                                        .insert(msg.message_id.clone());
                                                } else {
                                                    self.selected_message_ids
                                                        .remove(&msg.message_id);
                                                }
                                            }
                                            ui.add_space(6.0);
                                        }

                                        let align = if is_out {
                                            egui::Layout::right_to_left(egui::Align::Min)
                                        } else {
                                            egui::Layout::left_to_right(egui::Align::Min)
                                        };
                                        ui.with_layout(align, |ui| {
                                            if !is_out && is_multi_party {
                                                // F4-08: 28px avatar ONLY on first message of a group
                                                if !is_continuation {
                                                    let s_photo = msg
                                                        .sender_jid
                                                        .as_deref()
                                                        .and_then(|j| self.avatar_textures.get(j));
                                                    draw_circle_avatar(
                                                        ui,
                                                        28.0,
                                                        &sender_display,
                                                        s_photo,
                                                        None,
                                                    );
                                                } else {
                                                    ui.allocate_exact_size(
                                                        egui::vec2(28.0, 1.0),
                                                        egui::Sense::hover(),
                                                    );
                                                }
                                                ui.add_space(8.0);
                                            }

                                            let media_display_size =
                                                self.media_textures.get(&msg.message_id).map(|tex| {
                                                    let sz = tex.size_vec2();
                                                    let max_w = if msg.msg_type == "sticker" {
                                                        148.0_f32
                                                    } else {
                                                        320.0_f32
                                                    };
                                                    let max_h = if msg.msg_type == "sticker" {
                                                        148.0_f32
                                                    } else {
                                                        340.0_f32
                                                    };
                                                    let scale = (max_w / sz.x.max(1.0))
                                                        .min(max_h / sz.y.max(1.0))
                                                        .min(1.0);
                                                    sz * scale
                                                });

                                            let longest_line_chars = text
                                                .lines()
                                                .map(|l| l.chars().count())
                                                .max()
                                                .unwrap_or(0);
                                            let text_est_w =
                                                (longest_line_chars as f32) * 7.6 + 68.0;
                                            let header_est_w =
                                                if is_multi_party && !is_out && !is_continuation {
                                                    let name_len =
                                                        sender_display.chars().count() + 2;
                                                    let phone_len = msg
                                                        .sender_phone
                                                        .as_deref()
                                                        .map(|ph| ph.chars().count())
                                                        .unwrap_or(0);
                                                    ((name_len + phone_len) as f32) * 7.2 + 30.0
                                                } else {
                                                    0.0
                                                };
                                            let quote_est_w = msg
                                                .quoted_body
                                                .as_deref()
                                                .map(|qb| {
                                                    (qb.chars().count().min(60) as f32) * 7.0 + 40.0
                                                })
                                                .unwrap_or(0.0);
                                            let doc_est_w = if msg.msg_type == "document" {
                                                336.0_f32
                                            } else {
                                                0.0
                                            };

                                            let bubble_w = if let Some(msz) = media_display_size {
                                                if msg.msg_type == "sticker" {
                                                    msz.x.max(header_est_w).clamp(150.0, 260.0)
                                                } else {
                                                    msz.x.max(header_est_w).clamp(240.0, 340.0)
                                                }
                                            } else {
                                                text_est_w
                                                    .max(header_est_w)
                                                    .max(quote_est_w)
                                                    .max(doc_est_w)
                                                    .clamp(118.0, max_bubble_w)
                                            };

                                            let frame_resp = egui::Frame::new()
                                                .fill(bubble_fill)
                                                .corner_radius(corners)
                                                .inner_margin(egui::Margin::symmetric(10, 7))
                                                .show(ui, |ui| {
                                                    ui.set_width(bubble_w);
                                                    ui.set_max_width(bubble_w);
                                                    ui.vertical(|ui| {
                                                        // F4-08: Sender header ONLY on first message of group
                                                        if is_multi_party
                                                            && !is_out
                                                            && !is_continuation
                                                        {
                                                            let s_color = sender_name_color(
                                                                &sender_display,
                                                            );
                                                            ui.horizontal(|ui| {
                                                                ui.label(rich_semibold(
                                                                    format!("~ {sender_display}"),
                                                                    12.5,
                                                                    s_color,
                                                                ));
                                                                if let Some(ref phone) =
                                                                    msg.sender_phone
                                                                {
                                                                    ui.with_layout(
                                                                        egui::Layout::right_to_left(
                                                                            egui::Align::Center,
                                                                        ),
                                                                        |ui| {
                                                                            ui.label(rich_regular(
                                                                                phone, 11.0,
                                                                                TEXT_MUTED,
                                                                            ));
                                                                        },
                                                                    );
                                                                }
                                                            });
                                                            ui.add_space(3.0);
                                                        }

                                                        // F4-09: Clickable Quoted Reply Card (#000000@0.20, r=6, 4px left bar)
                                                        if let Some(ref q_body) = msg.quoted_body {
                                                            let q_sender = msg
                                                                .quoted_sender
                                                                .as_deref()
                                                                .unwrap_or("Pesan dibalas");
                                                            let q_color =
                                                                sender_name_color(q_sender);
                                                            let q_resp = egui::Frame::new()
                                                                .fill(BG_QUOTE_IN)
                                                                .corner_radius(
                                                                    egui::CornerRadius::same(6),
                                                                )
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(8, 5),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.set_width(
                                                                        ui.available_width(),
                                                                    );
                                                                    ui.horizontal(|ui| {
                                                                        let (bar_rect, _) = ui
                                                                            .allocate_exact_size(
                                                                                egui::vec2(
                                                                                    4.0, 32.0,
                                                                                ),
                                                                                egui::Sense::hover(
                                                                                ),
                                                                            );
                                                                        ui.painter().rect_filled(
                                                                            bar_rect, 2.0, q_color,
                                                                        );
                                                                        ui.vertical(|ui| {
                                                                            ui.label(rich_semibold(
                                                                                q_sender, 11.5,
                                                                                q_color,
                                                                            ));
                                                                            ui.label(rich_regular(
                                                                                truncate_preview(
                                                                                    q_body, 60,
                                                                                ),
                                                                                12.0,
                                                                                TEXT_SECONDARY,
                                                                            ));
                                                                        });
                                                                    });
                                                                })
                                                                .response
                                                                .interact(egui::Sense::click());
                                                            if q_resp.hovered() {
                                                                ui.ctx().set_cursor_icon(
                                                                    egui::CursorIcon::PointingHand,
                                                                );
                                                            }
                                                            if q_resp.clicked() {
                                                                if let Some(ref qid) = msg.quoted_id
                                                                {
                                                                    deferred_jump_id =
                                                                        Some(qid.clone());
                                                                }
                                                            }
                                                            ui.add_space(4.0);
                                                        }

                                                        // Media / Document / Audio cards
                                                        if msg.msg_type == "document" {
                                                            // F4-10: 336x56 #182229 document card + executable guard
                                                            if render_document_card(
                                                                ui, msg, bubble_w,
                                                            ) {
                                                                let fname = msg
                                                                    .file_name
                                                                    .as_deref()
                                                                    .unwrap_or(msg.body.as_str());
                                                                if is_dangerous_executable_ext(
                                                                    fname,
                                                                ) {
                                                                    deferred_danger_file =
                                                                        Some(fname.to_string());
                                                                } else if let Some(ref acc_id) =
                                                                    active_acc
                                                                {
                                                                    deferred_cmds.push(
                                                                        AppCommand::FetchMedia {
                                                                            account_id: acc_id
                                                                                .clone(),
                                                                            message_id: msg
                                                                                .message_id
                                                                                .clone(),
                                                                            open_after: true,
                                                                            thumb_only: false,
                                                                        },
                                                                    );
                                                                }
                                                            }
                                                            ui.add_space(4.0);
                                                        } else if let Some(tex) =
                                                            self.media_textures.get(&msg.message_id)
                                                        {
                                                            let draw_sz = media_display_size
                                                                .unwrap_or_else(|| tex.size_vec2());
                                                            let fit_sz = if msg.msg_type
                                                                == "sticker"
                                                            {
                                                                draw_sz
                                                            } else {
                                                                let ratio =
                                                                    draw_sz.y / draw_sz.x.max(1.0);
                                                                egui::vec2(
                                                                    bubble_w,
                                                                    (bubble_w * ratio).min(360.0),
                                                                )
                                                            };
                                                            ui.add(
                                                                egui::Image::new(tex)
                                                                    .fit_to_exact_size(fit_sz)
                                                                    .corner_radius(6.0),
                                                            );
                                                            if msg.msg_type == "video"
                                                                || msg.msg_type == "gif"
                                                            {
                                                                let lbl = if msg.msg_type == "gif" {
                                                                    "Putar GIF"
                                                                } else {
                                                                    "Putar Video"
                                                                };
                                                                if ui.button(lbl).clicked() {
                                                                    if let Some(ref acc_id) =
                                                                        active_acc
                                                                    {
                                                                        deferred_cmds.push(
                                                                            AppCommand::FetchMedia {
                                                                                account_id: acc_id
                                                                                    .clone(),
                                                                                message_id: msg
                                                                                    .message_id
                                                                                    .clone(),
                                                                                open_after: true,
                                                                                thumb_only: false,
                                                                            },
                                                                        );
                                                                    }
                                                                }
                                                            }
                                                            ui.add_space(4.0);
                                                        } else if msg.msg_type == "image"
                                                            || msg.msg_type == "sticker"
                                                        {
                                                            if ui
                                                                .small_button("Muat Gambar/Stiker")
                                                                .clicked()
                                                            {
                                                                if let Some(ref acc_id) = active_acc
                                                                {
                                                                    deferred_cmds.push(
                                                                        AppCommand::FetchMedia {
                                                                            account_id: acc_id
                                                                                .clone(),
                                                                            message_id: msg
                                                                                .message_id
                                                                                .clone(),
                                                                            open_after: false,
                                                                            thumb_only: false,
                                                                        },
                                                                    );
                                                                }
                                                            }
                                                        } else if msg.msg_type == "video"
                                                            || msg.msg_type == "gif"
                                                        {
                                                            let lbl = if msg.msg_type == "gif" {
                                                                "Unduh & Putar GIF"
                                                            } else {
                                                                "Unduh & Putar Video"
                                                            };
                                                            if ui.button(lbl).clicked() {
                                                                if let Some(ref acc_id) = active_acc
                                                                {
                                                                    deferred_cmds.push(
                                                                        AppCommand::FetchMedia {
                                                                            account_id: acc_id
                                                                                .clone(),
                                                                            message_id: msg
                                                                                .message_id
                                                                                .clone(),
                                                                            open_after: true,
                                                                            thumb_only: false,
                                                                        },
                                                                    );
                                                                }
                                                            }
                                                        } else if msg.msg_type == "audio"
                                                            && ui
                                                                .button("Putar Voice Note / Audio")
                                                                .clicked()
                                                        {
                                                            if let Some(ref acc_id) = active_acc {
                                                                deferred_cmds.push(
                                                                    AppCommand::FetchMedia {
                                                                        account_id: acc_id.clone(),
                                                                        message_id: msg
                                                                            .message_id
                                                                            .clone(),
                                                                        open_after: true,
                                                                        thumb_only: false,
                                                                    },
                                                                );
                                                            }
                                                        }

                                                        // F4-11: Rich text with clickable #53BDEB http/https links
                                                        let has_tex = self
                                                            .media_textures
                                                            .contains_key(&msg.message_id);
                                                        let clean_caption = if (msg.msg_type
                                                            == "document"
                                                            && msg.file_name.as_deref()
                                                                == Some(msg.body.as_str()))
                                                            || (has_tex
                                                                && (text == "[Foto]"
                                                                    || text == "[Gambar]"
                                                                    || text == "[Stiker]"))
                                                        {
                                                            ""
                                                        } else if has_tex {
                                                            text.strip_prefix("[Foto] ")
                                                                .or_else(|| {
                                                                    text.strip_prefix("[Gambar] ")
                                                                })
                                                                .unwrap_or(&text)
                                                        } else {
                                                            &text
                                                        };
                                                        if !clean_caption.is_empty() {
                                                            render_rich_message_text(
                                                                ui,
                                                                clean_caption,
                                                                ctx,
                                                            );
                                                        }

                                                        // Footer: reaction pill + timestamp + vector Ack icon (F4-12)
                                                        ui.horizontal(|ui| {
                                                            if let Some(ref react) = msg.reaction {
                                                                egui::Frame::new()
                                                                    .fill(BG_SIDEBAR)
                                                                    .corner_radius(10.0)
                                                                    .inner_margin(
                                                                        egui::Margin::symmetric(
                                                                            6, 1,
                                                                        ),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        ui.label(
                                                                            egui::RichText::new(
                                                                                react,
                                                                            )
                                                                            .size(12.0),
                                                                        );
                                                                    });
                                                            }
                                                            if msg.is_starred {
                                                                inline_icon(
                                                                    ui,
                                                                    Icon::Star,
                                                                    11.0,
                                                                    egui::Color32::from_rgb(
                                                                        0xFF, 0xD2, 0x79,
                                                                    ),
                                                                );
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if is_out {
                                                                        paint_ack_icon(ui, msg.ack);
                                                                    }
                                                                    ui.label(rich_regular(
                                                                        &time_str, 10.5, TEXT_MUTED,
                                                                    ));
                                                                },
                                                            );
                                                        });
                                                    });
                                                })
                                                .response
                                                .interact(egui::Sense::click());

                                            // Right-click Context Menu
                                            frame_resp.context_menu(|ui| {
                                                ui.horizontal(|ui| {
                                                    for emoji in
                                                        ["👍", "❤️", "😂", "😮", "😢", "🙏"]
                                                    {
                                                        if ui.button(emoji).clicked() {
                                                            if let Some(ref acc_id) = active_acc {
                                                                deferred_cmds.push(
                                                                    AppCommand::ReactMessage {
                                                                        account_id: acc_id.clone(),
                                                                        chat_id: chat_id.clone(),
                                                                        message_id: msg
                                                                            .message_id
                                                                            .clone(),
                                                                        sender_jid: msg
                                                                            .sender_jid
                                                                            .clone(),
                                                                        emoji: emoji.to_string(),
                                                                    },
                                                                );
                                                            }
                                                            ui.close_menu();
                                                        }
                                                    }
                                                });
                                                ui.separator();
                                                if ui.button("Balas (Reply)").clicked() {
                                                    deferred_reply = Some((
                                                        msg.message_id.clone(),
                                                        msg.sender_jid.clone().unwrap_or_else(
                                                            || sender_display.clone(),
                                                        ),
                                                        text.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("Pilih pesan").clicked() {
                                                    deferred_enter_select =
                                                        Some(msg.message_id.clone());
                                                    ui.close_menu();
                                                }
                                                if ui.button("Salin Teks").clicked() {
                                                    ctx.copy_text(text.clone());
                                                    deferred_banner = Some(
                                                        "Teks pesan disalin ke clipboard.".into(),
                                                    );
                                                    ui.close_menu();
                                                }
                                                if msg.msg_type != "text"
                                                    && ui.button("Unduh / Buka Media").clicked()
                                                {
                                                    let fname = msg
                                                        .file_name
                                                        .as_deref()
                                                        .unwrap_or(msg.body.as_str());
                                                    if msg.msg_type == "document"
                                                        && is_dangerous_executable_ext(fname)
                                                    {
                                                        deferred_danger_file =
                                                            Some(fname.to_string());
                                                    } else if let Some(ref acc_id) = active_acc {
                                                        deferred_cmds.push(
                                                            AppCommand::FetchMedia {
                                                                account_id: acc_id.clone(),
                                                                message_id: msg.message_id.clone(),
                                                                open_after: true,
                                                                thumb_only: false,
                                                            },
                                                        );
                                                    }
                                                    ui.close_menu();
                                                }
                                                if ui.button("Info Pesan").clicked() {
                                                    deferred_banner = Some(format!(
                                                        "Pengirim: {sender_display} | Tipe: {} | Waktu: {}",
                                                        msg.msg_type,
                                                        format_short_time_with_today(
                                                            msg.timestamp,
                                                            today
                                                        )
                                                    ));
                                                    ui.close_menu();
                                                }
                                            });
                                        });
                                    });
                                });

                            // F4-09: Scroll directly to quoted / searched message target
                            if self.scroll_to_message_id.as_deref() == Some(msg.message_id.as_str())
                            {
                                row_resp.response.scroll_to_me(Some(egui::Align::Center));
                                consume_scroll_target = true;
                            }
                        }

                        // F10-06: Inline call log rows belonging to this conversation
                        let chat_calls: Vec<_> = self
                            .calls_ui
                            .history
                            .iter()
                            .filter(|c| c.peer_jid == chat_id)
                            .take(3)
                            .cloned()
                            .collect();
                        for call_rec in &chat_calls {
                            ui.add_space(6.0);
                            crate::ui::calls::history::render_conversation_call_row(ui, call_rec);
                        }

                        ui.add_space(12.0);
                        if self.scroll_to_bottom_frames > 0 && self.scroll_to_message_id.is_none() {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            self.scroll_to_bottom_frames -= 1;
                        }
                    });

                if consume_scroll_target {
                    self.scroll_to_message_id = None;
                }
                for cmd in deferred_cmds {
                    self.send_cmd(cmd);
                }
                if let Some(rt) = deferred_reply {
                    self.reply_target = Some(rt);
                }
                if let Some(bi) = deferred_banner {
                    self.banner_info = Some(bi);
                }
                if let Some(df) = deferred_danger_file {
                    self.dangerous_file_warning = Some(df);
                }
                if let Some(qid) = deferred_jump_id {
                    self.scroll_to_message_id = Some(qid.clone());
                    self.highlighted_message_id = Some((qid, now_secs));
                }
                if let Some(mid) = deferred_enter_select {
                    self.selection_mode = true;
                    self.selected_message_ids.insert(mid);
                }

                // Optional Sticker Drawer above composer bar
                if self.show_sticker_drawer {
                    egui::Frame::new()
                        .fill(BG_SIDEBAR)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(204.0);
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    format!("Stiker Tersinkron ({})", self.stickers.len()),
                                    13.0,
                                    TEXT_PRIMARY,
                                ));
                                if ui.small_button("Segarkan Stiker").clicked() {
                                    if let Some(ref acc_id) = active_acc {
                                        self.send_cmd(AppCommand::LoadStickers {
                                            account_id: acc_id.clone(),
                                        });
                                    }
                                }
                                if ui.small_button("+ Impor Stiker (.webp/.png)").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Sticker", &["webp", "png"])
                                        .pick_file()
                                    {
                                        if let Some(ref acc_id) = active_acc {
                                            self.send_cmd(AppCommand::SendMediaFile {
                                                account_id: acc_id.clone(),
                                                chat_id: chat_id.clone(),
                                                path,
                                                kind_override: Some("sticker".into()),
                                            });
                                            self.show_sticker_drawer = false;
                                        }
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Tutup").clicked() {
                                            self.show_sticker_drawer = false;
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                if self.stickers.is_empty() {
                                    ui.label(rich_regular(
                                        "Belum ada stiker tersinkron. Kirim/terima stiker di WhatsApp atau klik '+ Impor Stiker'.",
                                        12.5,
                                        TEXT_MUTED,
                                    ));
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        for (hash, tex) in self.stickers.clone() {
                                            let btn = egui::ImageButton::new(
                                                egui::Image::new(&tex)
                                                    .fit_to_exact_size(egui::vec2(72.0, 72.0)),
                                            );
                                            if ui.add(btn).clicked() {
                                                if let Some(ref acc_id) = active_acc {
                                                    self.send_cmd(AppCommand::SendStickerByHash {
                                                        account_id: acc_id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        sha256: hash,
                                                    });
                                                    self.show_sticker_drawer = false;
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                        });
                }

                // F4-13: Selection Action Bar (replaces composer while selecting messages)
                if self.selection_mode {
                    let count = self.selected_message_ids.len();
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::symmetric(18, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    format!("{count} pesan dipilih"),
                                    14.0,
                                    TEXT_BRIGHT,
                                ));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Batal").clicked() {
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                        }
                                        if ui
                                            .add_enabled(count > 0, egui::Button::new("Hapus lokal"))
                                            .clicked()
                                        {
                                            let del = self.selected_message_ids.clone();
                                            self.messages
                                                .retain(|m| !del.contains(&m.message_id));
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                            self.banner_info = Some(format!(
                                                "{count} pesan dihapus dari tampilan lokal."
                                            ));
                                        }
                                        if ui
                                            .add_enabled(count > 0, egui::Button::new("Teruskan"))
                                            .clicked()
                                        {
                                            let joined: String = self
                                                .messages
                                                .iter()
                                                .filter(|m| {
                                                    self.selected_message_ids
                                                        .contains(&m.message_id)
                                                })
                                                .map(|m| m.body.as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            self.composer_text = joined;
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                            self.banner_info = Some(
                                                "Pesan terpilih disiapkan di kolom ketik untuk diteruskan."
                                                    .into(),
                                            );
                                        }
                                        if ui
                                            .add_enabled(count > 0, egui::Button::new("Salin"))
                                            .clicked()
                                        {
                                            let joined: String = self
                                                .messages
                                                .iter()
                                                .filter(|m| {
                                                    self.selected_message_ids
                                                        .contains(&m.message_id)
                                                })
                                                .map(|m| {
                                                    format!(
                                                        "{}: {}",
                                                        m.sender_name
                                                            .as_deref()
                                                            .unwrap_or("Kontak"),
                                                        m.body
                                                    )
                                                })
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            ctx.copy_text(joined);
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                            self.banner_info = Some(format!(
                                                "{count} pesan disalin ke clipboard."
                                            ));
                                        }
                                    },
                                );
                            });
                        });
                    return;
                }

                // F4-16 & F4-17: Floating Pill Composer Bar
                let is_read_only = self
                    .current_account()
                    .map(|a| a.read_only)
                    .unwrap_or(false);
                let is_recording = self.voice_recorder.is_recording();
                let rec_elapsed = if is_recording {
                    self.vn_record_started
                        .map(|t0| (now_secs - t0).max(0.0) as u32)
                        .unwrap_or(0)
                } else {
                    0
                };
                let reply_snap = self.reply_target.clone();
                let composer_action = render_composer_bar(
                    ui,
                    &mut self.composer_text,
                    reply_snap.as_ref(),
                    self.sending_in_flight,
                    self.ambiguous_send_warning,
                    is_read_only,
                    is_recording,
                    rec_elapsed,
                    &mut self.show_attach_menu,
                    &mut self.show_emoji_picker,
                    self.show_sticker_drawer,
                    self.feature_flags.assistant,
                );

                // F4-17: Keep per-chat draft synchronized live
                if self.composer_text.trim().is_empty() {
                    self.drafts.remove(&chat_id);
                } else {
                    self.drafts.insert(chat_id.clone(), self.composer_text.clone());
                }

                match composer_action {
                    ComposerAction::SendText => self.trigger_send(),
                    ComposerAction::AttachMedia => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Foto & Video", &["png", "jpg", "jpeg", "webp", "mp4", "gif"])
                            .pick_file()
                        {
                            if let Some(ref acc_id) = active_acc {
                                self.send_cmd(AppCommand::SendMediaFile {
                                    account_id: acc_id.clone(),
                                    chat_id: chat_id.clone(),
                                    path,
                                    kind_override: None,
                                });
                            }
                        }
                    }
                    ComposerAction::AttachDocument => {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            if let Some(ref acc_id) = active_acc {
                                self.send_cmd(AppCommand::SendMediaFile {
                                    account_id: acc_id.clone(),
                                    chat_id: chat_id.clone(),
                                    path,
                                    kind_override: Some("document".into()),
                                });
                            }
                        }
                    }
                    ComposerAction::AttachAudio => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Audio", &["mp3", "ogg", "wav", "m4a", "opus"])
                            .pick_file()
                        {
                            if let Some(ref acc_id) = active_acc {
                                self.send_cmd(AppCommand::SendMediaFile {
                                    account_id: acc_id.clone(),
                                    chat_id: chat_id.clone(),
                                    path,
                                    kind_override: Some("audio".into()),
                                });
                            }
                        }
                    }
                    ComposerAction::ToggleStickerDrawer => {
                        self.show_sticker_drawer = !self.show_sticker_drawer;
                        if self.show_sticker_drawer {
                            if let Some(ref acc_id) = active_acc {
                                self.send_cmd(AppCommand::LoadStickers {
                                    account_id: acc_id.clone(),
                                });
                            }
                        }
                    }
                    ComposerAction::ToggleEmojiPicker => {}
                    ComposerAction::InsertEmoji(em) => {
                        self.composer_text.push_str(&em);
                    }
                    ComposerAction::StartVoiceRecord => {
                        let temp_dir = self.data_dir.join("tmp_vn");
                        match self.voice_recorder.start(&temp_dir) {
                            Ok(()) => {
                                self.vn_record_started = Some(now_secs);
                            }
                            Err(e) => self.banner_error = Some(e),
                        }
                    }
                    ComposerAction::StopAndSendVoice => {
                        self.vn_record_started = None;
                        match self.voice_recorder.stop_and_read() {
                            Ok((filename, bytes)) => {
                                if let Some(ref acc_id) = active_acc {
                                    self.send_cmd(AppCommand::SendVoiceBytes {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        filename,
                                        bytes,
                                    });
                                }
                            }
                            Err(e) => self.banner_error = Some(e),
                        }
                    }
                    ComposerAction::CancelVoiceRecord => {
                        self.vn_record_started = None;
                        self.voice_recorder.cancel();
                    }
                    ComposerAction::ClearReply => {
                        self.reply_target = None;
                    }
                    ComposerAction::OpenWritingHelp => {
                        self.assistant_ui.writing_help_result = None;
                        self.assistant_ui.writing_help_open = true;
                    }
                    ComposerAction::None => {}
                }
            });
    }
}
