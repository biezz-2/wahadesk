use eframe::egui;

use crate::app_state::WahaDeskApp;
use crate::theme::{
    ACCENT_GREEN, ACTIVE_PILL_BG, ACTIVE_PILL_TEXT, BG_INPUT, BG_NAV_RAIL, BORDER_DIVIDER_SOFT,
    ICON_MUTED, SIDEBAR_W, TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::helpers::{
    draw_avatar_or_photo, format_short_time_with_today, truncate_preview, BG_CHAT_SELECTED,
    BG_HEADER, BG_SIDEBAR, TEXT_MUTED,
};
use crate::ui::icons::{inline_icon, paint_icon, Icon};
use crate::ui::{ChatFilter, NavTab, SettingsSection};
use crate::worker::{AppCommand, WsConnectionState};

impl WahaDeskApp {
    pub(crate) fn render_chat_list_sidebar(
        &mut self,
        ctx: &egui::Context,
        today: chrono::NaiveDate,
    ) {
        // Left Chat Sidebar
        egui::SidePanel::left("whatsapp_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            .frame(egui::Frame::new().fill(BG_SIDEBAR).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Chats")
                            .size(22.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let new_btn = egui::Button::new(
                            egui::RichText::new("+ Baru")
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(ACCENT_GREEN);
                        if ui.add(new_btn).clicked() {
                            self.show_new_chat = !self.show_new_chat;
                        }
                    });
                });

                // Multi-account switcher bar (H1)
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for acc in self.accounts.clone() {
                        let selected = self.selected_account_id.as_deref() == Some(acc.id.as_str());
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
                            egui::RichText::new(label).color(ACCENT_GREEN).strong()
                        } else {
                            egui::RichText::new(label).color(TEXT_MUTED)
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
                        if acc.status == "SCAN_QR_CODE" && ui.small_button("QR").clicked() {
                            self.explicit_qr_mode = true;
                            self.send_cmd(AppCommand::FetchQr {
                                instance_id: acc.instance_id.clone(),
                                session_name: acc.session_name.clone(),
                            });
                        }
                    }
                    if ui.small_button("+ Akun").clicked() {
                        self.nav_tab = NavTab::Settings;
                        self.settings_section = SettingsSection::AccountsAndDevices;
                    }
                });

                if self.show_new_chat {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .corner_radius(8.0)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_chat_phone)
                                        .hint_text("Nomor WA (mis. 62812...)")
                                        .desired_width(ui.available_width() - 58.0),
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
                }

                // Rounded Search Bar
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .corner_radius(18.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .frame(false)
                                    .hint_text("Cari chat atau pesan (Enter)...")
                                    .desired_width(ui.available_width() - 32.0),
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
                            if !self.search_query.is_empty() && ui.small_button("x").clicked() {
                                self.search_query.clear();
                                self.search_results.clear();
                            }
                        });
                    });

                // Filter Chips Row (Semua | Belum dibaca | Favorit | Grup | Daftar ▾) — FigCraft 1:1
                ui.add_space(6.0);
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
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("←").size(16.0).color(TEXT_BRIGHT),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    self.nav_tab = NavTab::Chats;
                                }
                                ui.label(
                                    egui::RichText::new(format!("Diarsipkan ({archived_chats})"))
                                        .strong()
                                        .size(14.5)
                                        .color(TEXT_BRIGHT),
                                );
                            });
                            ui.label(
                                egui::RichText::new(
                                    "Chat ini tetap diarsipkan meskipun pesan baru diterima.",
                                )
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else if self.nav_tab == NavTab::Communities {
                    egui::Frame::new()
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new("Komunitas")
                                    .strong()
                                    .size(15.5)
                                    .color(TEXT_BRIGHT),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Pengumuman & {group_chats} grup yang Anda ikuti"
                                ))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else if self.nav_tab == NavTab::Channels {
                    egui::Frame::new()
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new("Saluran (Channels)")
                                    .strong()
                                    .size(15.5)
                                    .color(TEXT_BRIGHT),
                            );
                            ui.label(
                                egui::RichText::new("Pembaruan saluran WhatsApp yang Anda ikuti")
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else {
                    ui.horizontal_wrapped(|ui| {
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
                            let active = self.chat_filter == *filt && self.selected_label.is_none();
                            let btn = egui::Button::new(
                                egui::RichText::new(lbl).size(12.0).color(if active {
                                    ACTIVE_PILL_TEXT
                                } else {
                                    ICON_MUTED
                                }),
                            )
                            .corner_radius(16.0)
                            .fill(if active {
                                ACTIVE_PILL_BG
                            } else {
                                BG_INPUT
                            });
                            if ui.add(btn).clicked() {
                                self.chat_filter = *filt;
                                self.selected_label = None;
                            }
                        }

                        // Screen 13 trigger: Label / Daftar dropdown chip
                        let lbl_text = self
                            .selected_label
                            .as_deref()
                            .map(|l| format!("{l} ▾"))
                            .unwrap_or_else(|| "Daftar ▾".to_string());
                        let lbl_active = self.selected_label.is_some() || self.label_filter_open;
                        let lbl_btn = ui.add(
                            egui::Button::new(egui::RichText::new(lbl_text).size(12.0).color(
                                if lbl_active {
                                    ACTIVE_PILL_TEXT
                                } else {
                                    ICON_MUTED
                                },
                            ))
                            .corner_radius(16.0)
                            .fill(if lbl_active {
                                ACTIVE_PILL_BG
                            } else {
                                BG_INPUT
                            }),
                        );
                        if lbl_btn.clicked() {
                            self.label_filter_anchor = lbl_btn.rect.left_bottom();
                            self.label_filter_open = !self.label_filter_open;
                        }

                        if ui
                            .small_button("↻")
                            .on_hover_text("Segarkan daftar chat")
                            .clicked()
                        {
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                self.send_cmd(AppCommand::SelectAccount { account_id: acc_id });
                            }
                        }
                    });

                    // Dedicated 46px Diarsipkan row (Screen 3/4 -> opens Screen 7)
                    if archived_chats > 0 {
                        ui.add_space(4.0);
                        let (ar, aresp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 42.0),
                            egui::Sense::click(),
                        );
                        if aresp.hovered() {
                            ui.painter().rect_filled(
                                ar,
                                8.0,
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }
                        paint_icon(
                            ui,
                            Icon::Archive,
                            egui::Rect::from_center_size(
                                egui::pos2(ar.left() + 18.0, ar.center().y),
                                egui::vec2(16.0, 16.0),
                            ),
                            ACCENT_GREEN,
                        );
                        ui.painter().text(
                            egui::pos2(ar.left() + 42.0, ar.center().y),
                            egui::Align2::LEFT_CENTER,
                            "Diarsipkan",
                            egui::FontId::proportional(14.5),
                            TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            egui::pos2(ar.right() - 14.0, ar.center().y),
                            egui::Align2::RIGHT_CENTER,
                            archived_chats.to_string(),
                            egui::FontId::proportional(12.5),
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

                ui.add_space(4.0);

                // Virtualized Chat Cards (`show_rows`) — zero scroll stutter!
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
                                    !c.is_archived && self.favorite_chats.contains(&c.chat_id)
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

                let mut clicked_chat_id: Option<String> = None;
                let mut avatar_fetch_queue: Vec<(String, String)> = Vec::new();
                let active_acc_for_av = self.selected_account_id.clone();

                egui::ScrollArea::vertical()
                    .id_salt("virtual_chat_list")
                    .auto_shrink([false; 2])
                    .show_rows(ui, 64.0, visible_indices.len(), |ui, row_range| {
                        for row_idx in row_range {
                            let idx = visible_indices[row_idx];
                            let chat = &self.chats[idx];

                            // Lazy-load real profile photo ONLY for visible rows
                            if let Some(ref acc_id) = active_acc_for_av {
                                if !self.avatar_textures.contains_key(&chat.chat_id)
                                    && self.avatar_requested.insert(chat.chat_id.clone())
                                {
                                    avatar_fetch_queue.push((acc_id.clone(), chat.chat_id.clone()));
                                }
                            }

                            let is_selected =
                                self.selected_chat_id.as_deref() == Some(chat.chat_id.as_str());
                            let card_fill = if is_selected {
                                BG_CHAT_SELECTED
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let photo = self.avatar_textures.get(&chat.chat_id);

                            let resp = egui::Frame::new()
                                .fill(card_fill)
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(8, 7))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        draw_avatar_or_photo(ui, &chat.name, 22.0, photo);
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(
                                                        &chat.name, 23,
                                                    ))
                                                    .size(14.5)
                                                    .strong()
                                                    .color(TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let ts_str = format_short_time_with_today(
                                                            chat.last_message_ts.unwrap_or(0),
                                                            today,
                                                        );
                                                        let ts_color = if chat.unread_count > 0 {
                                                            ACCENT_GREEN
                                                        } else {
                                                            TEXT_MUTED
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(ts_str)
                                                                .size(11.0)
                                                                .color(ts_color),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                let prev = chat
                                                    .last_message_preview
                                                    .as_deref()
                                                    .unwrap_or("");
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(prev, 29))
                                                        .size(12.5)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if chat.unread_count > 0 {
                                                            egui::Frame::new()
                                                                .fill(ACCENT_GREEN)
                                                                .corner_radius(10.0)
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(6, 1),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            chat.unread_count
                                                                                .to_string(),
                                                                        )
                                                                        .size(11.0)
                                                                        .strong()
                                                                        .color(BG_SIDEBAR),
                                                                    );
                                                                });
                                                        }
                                                        if chat.is_pinned {
                                                            inline_icon(
                                                                ui,
                                                                Icon::Pin,
                                                                12.0,
                                                                TEXT_MUTED,
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                clicked_chat_id = Some(chat.chat_id.clone());
                            }
                        }
                    });

                for (account_id, chat_id) in avatar_fetch_queue {
                    self.send_cmd(AppCommand::FetchAvatar {
                        account_id,
                        chat_id,
                    });
                }

                if let Some(cid) = clicked_chat_id {
                    self.selected_chat_id = Some(cid.clone());
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.unread_count = 0;
                    }
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        self.send_cmd(AppCommand::SelectChat {
                            account_id: acc_id,
                            chat_id: cid,
                        });
                    }
                }
            });
    }
}
