use eframe::egui;
use wahadesk_core::MessageDirection;

use crate::app_state::WahaDeskApp;
use crate::theme::{
    ACCENT_GREEN, BG_HOVER_SUBTLE, BG_SURFACE, BORDER_SUBTLE, ICON_MUTED, TEXT_BRIGHT,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::helpers::{
    draw_avatar_or_photo, format_short_time_with_today, sender_name_color, truncate_preview,
    BG_BUBBLE_IN, BG_BUBBLE_OUT, BG_CHAT_CANVAS, BG_HEADER, BG_SIDEBAR, TEXT_MUTED,
};
use crate::ui::icons::{icon_button, inline_icon, Icon};
use crate::ui::{MediaHubTab, NavTab, RightDrawerMode, SettingsSection};
use crate::worker::AppCommand;

impl WahaDeskApp {
    pub(crate) fn render_conversation_panel(
        &mut self,
        ctx: &egui::Context,
        today: chrono::NaiveDate,
    ) {
        // Right Panel: QR or Conversation
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(0.0))
            .show(ctx, |ui| {
                if let Some(tex) = self.qr_texture.clone() {
                    // WhatsApp Web style pairing page (#FCF5EB cream canvas, white 25px-radius bordered card)
                    let cream_bg = egui::Color32::from_rgb(252, 245, 235); // #FCF5EB
                    let ink_dark = egui::Color32::from_rgb(29, 31, 31); // #1D1F1F
                    let ink_muted = egui::Color32::from_rgb(95, 102, 106);
                    let wa_green = egui::Color32::from_rgb(37, 211, 102); // #25D366

                    let full_rect = ui.available_rect_before_wrap();
                    ui.painter().rect_filled(full_rect, 0.0, cream_bg);

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(20.0);
                        // Top brand header
                        ui.horizontal(|ui| {
                            ui.add_space(32.0);
                            egui::Frame::new()
                                .fill(wa_green)
                                .corner_radius(14.0)
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("W")
                                            .size(16.0)
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    );
                                });
                            ui.label(
                                egui::RichText::new("WahaDesk")
                                    .size(20.0)
                                    .strong()
                                    .color(wa_green),
                            );
                        });

                        ui.add_space(28.0);
                        let card_w = (ui.available_width() - 64.0).clamp(520.0, 774.0);
                        let sess_title = self
                            .qr_session
                            .clone()
                            .unwrap_or_else(|| "default".to_string());

                        ui.vertical_centered(|ui| {
                            egui::Frame::new()
                                .fill(egui::Color32::WHITE)
                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::BLACK))
                                .corner_radius(25.0)
                                .inner_margin(egui::Margin::symmetric(44, 40))
                                .show(ui, |ui| {
                                    ui.set_width(card_w - 88.0);
                                    ui.horizontal_top(|ui| {
                                        // Left column: Title + numbered steps 1-2-3
                                        ui.vertical(|ui| {
                                            ui.set_width((card_w - 350.0).max(240.0));
                                            ui.label(
                                                egui::RichText::new("Scan to log in")
                                                    .size(30.0)
                                                    .color(ink_dark),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("Sesi: {sess_title}"))
                                                    .size(13.0)
                                                    .color(ink_muted),
                                            );
                                            ui.add_space(22.0);

                                            let steps = [
                                                "Buka WhatsApp di ponsel Anda",
                                                "Ketuk Menu / Pengaturan > Perangkat Tertaut > Tautkan Perangkat",
                                                "Arahkan kamera ke kode QR di samping untuk menautkan akun",
                                            ];
                                            for (idx, step_text) in steps.iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    let (badge_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(24.0, 24.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let p = ui.painter();
                                                    p.circle(
                                                        badge_rect.center(),
                                                        11.5,
                                                        egui::Color32::WHITE,
                                                        egui::Stroke::new(
                                                            1.0_f32,
                                                            egui::Color32::BLACK,
                                                        ),
                                                    );
                                                    p.text(
                                                        badge_rect.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        (idx + 1).to_string(),
                                                        egui::FontId::proportional(13.0),
                                                        egui::Color32::BLACK,
                                                    );
                                                    ui.add_space(8.0);
                                                    ui.label(
                                                        egui::RichText::new(*step_text)
                                                            .size(15.5)
                                                            .color(ink_dark),
                                                    );
                                                });
                                                ui.add_space(16.0);
                                            }

                                            ui.add_space(6.0);
                                            let reload_btn = egui::Button::new(
                                                egui::RichText::new("Muat ulang kode QR ↻")
                                                    .size(14.0)
                                                    .strong()
                                                    .color(ink_dark),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(egui::Stroke::new(1.0_f32, wa_green))
                                            .corner_radius(16.0);
                                            if ui.add(reload_btn).clicked() {
                                                if let Some(acc) = self.current_account().cloned() {
                                                    self.send_cmd(AppCommand::FetchQr {
                                                        instance_id: acc.instance_id,
                                                        session_name: acc.session_name,
                                                    });
                                                }
                                            }
                                        });

                                        ui.add_space(20.0);

                                        // Right column: Crisp 228x228 QR Code
                                        ui.vertical_centered(|ui| {
                                            egui::Frame::new()
                                                .fill(egui::Color32::WHITE)
                                                .corner_radius(8.0)
                                                .inner_margin(4.0)
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Image::new(&tex).fit_to_exact_size(
                                                            egui::vec2(228.0, 228.0),
                                                        ),
                                                    );
                                                });
                                        });
                                    });

                                    ui.add_space(26.0);

                                    // Bottom row inside card: Stay logged in + Remote WAHA link
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut self.stay_logged_in,
                                            egui::RichText::new("Stay logged in on this device")
                                                .size(14.0)
                                                .color(ink_dark),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let remote_btn = egui::Button::new(
                                                    egui::RichText::new("Gunakan WAHA Remote >")
                                                        .size(14.0)
                                                        .strong()
                                                        .color(ink_dark),
                                                )
                                                .fill(egui::Color32::TRANSPARENT);
                                                if ui.add(remote_btn).clicked() {
                                                    self.nav_tab = NavTab::Settings;
                                                    self.settings_section =
                                                        SettingsSection::AccountsAndDevices;
                                                }
                                            },
                                        );
                                    });
                                });

                            ui.add_space(24.0);
                            ui.horizontal(|ui| {
                                inline_icon(ui, Icon::Lock, 14.0, ink_muted);
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Your personal messages are end-to-end encrypted",
                                    )
                                    .size(13.5)
                                    .color(ink_muted),
                                );
                            });
                            ui.add_space(24.0);
                        });
                    });
                    return;
                }

                if !self.search_results.is_empty() {
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(format!(
                                    "Hasil Pencarian Lokal ({} pesan)",
                                    self.search_results.len()
                                ));
                                if ui.small_button("Bersihkan").clicked() {
                                    self.search_results.clear();
                                }
                            });
                            for m in self.search_results.iter().take(8) {
                                ui.colored_label(TEXT_MUTED, format!("[{}] {}", m.chat_id, m.body));
                            }
                        });
                }

                let Some(chat_id) = self.selected_chat_id.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("WahaDesk")
                                    .size(28.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.colored_label(
                                TEXT_MUTED,
                                "Pilih percakapan di panel kiri atau klik '+ Baru' untuk memulai chat.",
                            );
                        });
                    });
                    return;
                };

                let chat_title = self
                    .current_chat()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| chat_id.clone());

                // Chat Header (64px, #161717, bottom 1px rgba(255,255,255,0.10)) — FigCraft 1:1
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(44.0);
                        ui.horizontal(|ui| {
                            let header_left = ui
                                .horizontal(|ui| {
                                    draw_avatar_or_photo(
                                        ui,
                                        &chat_title,
                                        20.0,
                                        self.avatar_textures.get(&chat_id),
                                    );
                                    ui.add_space(8.0);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(&chat_title)
                                                .size(15.5)
                                                .strong()
                                                .color(TEXT_BRIGHT),
                                        );
                                        ui.label(
                                            egui::RichText::new("Klik untuk info grup / kontak")
                                                .size(11.5)
                                                .color(TEXT_SECONDARY),
                                        );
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
                                    // More Menu (Screen 12: Menu Opsi Chat)
                                    let more_btn = icon_button(
                                        ui,
                                        Icon::More,
                                        16.0,
                                        egui::vec2(32.0, 32.0),
                                        TEXT_BRIGHT,
                                        BG_HOVER_SUBTLE,
                                        "Menu opsi chat",
                                    );
                                    let more_anchor = more_btn.rect.right_bottom();
                                    if more_btn.clicked() {
                                        self.chat_options_anchor = more_anchor;
                                        self.chat_options_open = !self.chat_options_open;
                                    }
                                    ui.add_space(6.0);

                                    // Search Messages (Screen 10 & 11)
                                    let search_active =
                                        self.right_drawer == RightDrawerMode::SearchMessages;
                                    if icon_button(
                                        ui,
                                        Icon::Search,
                                        16.0,
                                        egui::vec2(32.0, 32.0),
                                        if search_active {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_BRIGHT
                                        },
                                        BG_HOVER_SUBTLE,
                                        "Cari pesan & kalender",
                                    )
                                    .clicked()
                                    {
                                        self.right_drawer = if search_active {
                                            RightDrawerMode::None
                                        } else {
                                            RightDrawerMode::SearchMessages
                                        };
                                    }
                                    ui.add_space(6.0);

                                    // Media Hub quick button (Screens 14, 15, 16)
                                    if icon_button(
                                        ui,
                                        Icon::Media,
                                        16.0,
                                        egui::vec2(32.0, 32.0),
                                        ICON_MUTED,
                                        BG_HOVER_SUBTLE,
                                        "Media, dokumen & tautan",
                                    )
                                    .clicked()
                                    {
                                        self.media_hub_tab = MediaHubTab::Media;
                                        self.media_hub_open = true;
                                    }
                                    ui.add_space(6.0);

                                    // Refresh messages
                                    if icon_button(
                                        ui,
                                        Icon::Refresh,
                                        15.0,
                                        egui::vec2(32.0, 32.0),
                                        ICON_MUTED,
                                        BG_HOVER_SUBTLE,
                                        "Segarkan pesan",
                                    )
                                    .clicked()
                                    {
                                        if let Some(acc_id) = self.selected_account_id.clone() {
                                            self.send_cmd(AppCommand::SelectChat {
                                                account_id: acc_id,
                                                chat_id: chat_id.clone(),
                                            });
                                        }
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

                // Messages Area (leaving space for optional Sticker Drawer + Composer Bar)
                let drawer_h = if self.show_sticker_drawer { 220.0 } else { 0.0 };
                let composer_h = if self.ambiguous_send_warning {
                    92.0
                } else {
                    64.0
                };
                let scroll_h = (ui.available_height() - composer_h - drawer_h).max(120.0);

                let active_acc = self.selected_account_id.clone();
                let mut deferred_reply: Option<(String, String, String)> = None;
                let mut deferred_banner: Option<String> = None;
                let mut deferred_cmds: Vec<AppCommand> = Vec::new();
                egui::ScrollArea::vertical()
                    .id_salt(("chat_msgs", &chat_id))
                    .max_height(scroll_h)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add_space(10.0);
                        let max_bubble_w = (ui.available_width() * 0.68).clamp(240.0, 620.0);

                        let is_multi_party =
                            chat_id.ends_with("@g.us") || chat_id.ends_with("@newsletter");

                        for msg_idx in 0..self.messages.len() {
                            let msg = &self.messages[msg_idx];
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

                            let sender_display = msg
                                .sender_name
                                .as_deref()
                                .or(msg.sender_phone.as_deref())
                                .unwrap_or(&chat_title)
                                .to_string();

                            // Lazy-fetch group sender profile photo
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

                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                let align = if is_out {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                };
                                ui.with_layout(align, |ui| {
                                    if is_out {
                                        ui.add_space(14.0);
                                    } else if is_multi_party {
                                        let s_photo = msg
                                            .sender_jid
                                            .as_deref()
                                            .and_then(|j| self.avatar_textures.get(j));
                                        draw_avatar_or_photo(ui, &sender_display, 15.0, s_photo);
                                        ui.add_space(6.0);
                                    }

                                    // Compute tight content-hugging bubble width so right-to-left
                                    // header/timestamp never stretches short bubbles to full width.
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
                                    let text_est_w = (longest_line_chars as f32) * 7.6 + 64.0;
                                    let header_est_w = if is_multi_party && !is_out {
                                        let name_len = sender_display.chars().count() + 2;
                                        let phone_len = msg
                                            .sender_phone
                                            .as_deref()
                                            .map(|ph| ph.chars().count())
                                            .unwrap_or(0);
                                        ((name_len + phone_len) as f32) * 7.2 + 28.0
                                    } else {
                                        0.0
                                    };
                                    let quote_est_w = msg
                                        .quoted_body
                                        .as_deref()
                                        .map(|qb| (qb.chars().count().min(60) as f32) * 7.0 + 36.0)
                                        .unwrap_or(0.0);

                                    let bubble_w = if let Some(msz) = media_display_size {
                                        if msg.msg_type == "sticker" {
                                            msz.x.max(header_est_w).clamp(150.0, 260.0)
                                        } else {
                                            // Image/Video card: bubble hugs the media width like WhatsApp
                                            msz.x.max(header_est_w).clamp(240.0, 340.0)
                                        }
                                    } else {
                                        text_est_w
                                            .max(header_est_w)
                                            .max(quote_est_w)
                                            .clamp(110.0, max_bubble_w)
                                    };

                                    let frame_resp = egui::Frame::new()
                                        .fill(bubble_fill)
                                        .corner_radius(10.0)
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.set_width(bubble_w);
                                            ui.set_max_width(bubble_w);
                                            ui.vertical(|ui| {
                                                // Group / Channel Sender Header: ~ Name + Phone
                                                if is_multi_party && !is_out {
                                                    let s_color =
                                                        sender_name_color(&sender_display);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "~ {sender_display}"
                                                            ))
                                                            .size(12.5)
                                                            .strong()
                                                            .color(s_color),
                                                        );
                                                        if let Some(ref phone) = msg.sender_phone {
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(phone)
                                                                            .size(11.0)
                                                                            .color(TEXT_MUTED),
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    });
                                                    ui.add_space(3.0);
                                                }

                                                // Quoted Reply Card with colored left accent bar
                                                if let Some(ref q_body) = msg.quoted_body {
                                                    let q_sender = msg
                                                        .quoted_sender
                                                        .as_deref()
                                                        .unwrap_or("Pesan dibalas");
                                                    let q_color = sender_name_color(q_sender);
                                                    let q_bg = if is_out {
                                                        egui::Color32::from_rgb(2, 75, 62)
                                                    } else {
                                                        egui::Color32::from_rgb(24, 34, 41)
                                                    };
                                                    egui::Frame::new()
                                                        .fill(q_bg)
                                                        .corner_radius(6.0)
                                                        .inner_margin(egui::Margin::symmetric(8, 5))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                let (bar_rect, _) = ui
                                                                    .allocate_exact_size(
                                                                        egui::vec2(3.5, 32.0),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                ui.painter().rect_filled(
                                                                    bar_rect, 2.0, q_color,
                                                                );
                                                                ui.vertical(|ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            q_sender,
                                                                        )
                                                                        .size(11.5)
                                                                        .strong()
                                                                        .color(q_color),
                                                                    );
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            truncate_preview(
                                                                                q_body, 60,
                                                                            ),
                                                                        )
                                                                        .size(12.0)
                                                                        .color(TEXT_MUTED),
                                                                    );
                                                                });
                                                            });
                                                        });
                                                    ui.add_space(4.0);
                                                }

                                                // Inline Image / Sticker / Video / GIF rendering
                                                if let Some(tex) =
                                                    self.media_textures.get(&msg.message_id)
                                                {
                                                    let draw_sz = media_display_size
                                                        .unwrap_or_else(|| tex.size_vec2());
                                                    let fit_sz = if msg.msg_type == "sticker" {
                                                        draw_sz
                                                    } else {
                                                        // Fill bubble width cleanly while preserving aspect ratio
                                                        let ratio = draw_sz.y / draw_sz.x.max(1.0);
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
                                                            "▶ Putar GIF"
                                                        } else {
                                                            "▶ Putar Video"
                                                        };
                                                        if ui.button(lbl).clicked() {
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
                                                    }
                                                    ui.add_space(4.0);
                                                } else if msg.msg_type == "image"
                                                    || msg.msg_type == "sticker"
                                                {
                                                    if ui.small_button("Muat Gambar/Stiker").clicked()
                                                    {
                                                        if let Some(ref acc_id) = active_acc {
                                                            deferred_cmds.push(
                                                                AppCommand::FetchMedia {
                                                                    account_id: acc_id.clone(),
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
                                                        "▶ Unduh & Putar GIF"
                                                    } else {
                                                        "▶ Unduh & Putar Video"
                                                    };
                                                    if ui.button(lbl).clicked() {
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
                                                } else if msg.msg_type == "document" {
                                                    if ui.button("Unduh & Buka Dokumen").clicked() {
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
                                                } else if msg.msg_type == "audio"
                                                    && ui
                                                        .button("▶ Putar Voice Note / Audio")
                                                        .clicked()
                                                {
                                                    if let Some(ref acc_id) = active_acc {
                                                        deferred_cmds.push(
                                                            AppCommand::FetchMedia {
                                                                account_id: acc_id.clone(),
                                                                message_id: msg.message_id.clone(),
                                                                open_after: true,
                                                                thumb_only: false,
                                                            },
                                                        );
                                                    }
                                                }

                                                let has_tex = self
                                                    .media_textures
                                                    .contains_key(&msg.message_id);
                                                let clean_caption = if has_tex
                                                    && (text == "[Foto]"
                                                        || text == "[Gambar]"
                                                        || text == "[Stiker]")
                                                {
                                                    ""
                                                } else if has_tex {
                                                    text.strip_prefix("[Foto] ")
                                                        .or_else(|| text.strip_prefix("[Gambar] "))
                                                        .unwrap_or(&text)
                                                } else {
                                                    &text
                                                };
                                                if !clean_caption.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(clean_caption)
                                                            .size(14.0)
                                                            .color(TEXT_PRIMARY),
                                                    );
                                                }
                                                ui.horizontal(|ui| {
                                                    if let Some(ref react) = msg.reaction {
                                                        egui::Frame::new()
                                                            .fill(BG_SIDEBAR)
                                                            .corner_radius(10.0)
                                                            .inner_margin(egui::Margin::symmetric(
                                                                6, 1,
                                                            ))
                                                            .show(ui, |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(react)
                                                                        .size(12.0),
                                                                );
                                                            });
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Min,
                                                        ),
                                                        |ui| {
                                                            let meta = if is_out {
                                                                format!("{time_str} ✓")
                                                            } else {
                                                                time_str
                                                            };
                                                            ui.label(
                                                                egui::RichText::new(meta)
                                                                    .size(10.5)
                                                                    .color(TEXT_MUTED),
                                                            );
                                                        },
                                                    );
                                                });
                                            });
                                        })
                                        .response
                                        .interact(egui::Sense::click());

                                    // Right-click Context Menu (Reply, React, Copy, Open Media, Info)
                                    frame_resp.context_menu(|ui| {
                                        ui.horizontal(|ui| {
                                            for emoji in ["👍", "❤️", "😂", "😮", "😢", "🙏"] {
                                                if ui.button(emoji).clicked() {
                                                    if let Some(ref acc_id) = active_acc {
                                                        deferred_cmds.push(
                                                            AppCommand::ReactMessage {
                                                                account_id: acc_id.clone(),
                                                                chat_id: chat_id.clone(),
                                                                message_id: msg.message_id.clone(),
                                                                sender_jid: msg.sender_jid.clone(),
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
                                                msg.sender_jid
                                                    .clone()
                                                    .unwrap_or_else(|| sender_display.clone()),
                                                text.clone(),
                                            ));
                                            ui.close_menu();
                                        }
                                        if ui.button("Salin Teks").clicked() {
                                            ctx.copy_text(text.clone());
                                            deferred_banner =
                                                Some("Teks pesan disalin ke clipboard.".into());
                                            ui.close_menu();
                                        }
                                        if msg.msg_type != "text"
                                            && ui.button("Unduh / Buka Media").clicked()
                                        {
                                            if let Some(ref acc_id) = active_acc {
                                                deferred_cmds.push(AppCommand::FetchMedia {
                                                    account_id: acc_id.clone(),
                                                    message_id: msg.message_id.clone(),
                                                    open_after: true,
                                                    thumb_only: false,
                                                });
                                            }
                                            ui.close_menu();
                                        }
                                        if ui.button("Info Pesan").clicked() {
                                            deferred_banner = Some(format!(
                                                "Pengirim: {sender_display} | Tipe: {} | Waktu: {}",
                                                msg.msg_type,
                                                format_short_time_with_today(msg.timestamp, today)
                                            ));
                                            ui.close_menu();
                                        }
                                    });
                                });
                            });
                            ui.add_space(5.0);
                        }
                        ui.add_space(8.0);
                        if self.scroll_to_bottom_frames > 0 {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            self.scroll_to_bottom_frames -= 1;
                        }
                    });
                for cmd in deferred_cmds {
                    self.send_cmd(cmd);
                }
                if let Some(rt) = deferred_reply {
                    self.reply_target = Some(rt);
                }
                if let Some(bi) = deferred_banner {
                    self.banner_info = Some(bi);
                }

                // Optional Sticker Drawer right above composer bar
                if self.show_sticker_drawer {
                    egui::Frame::new()
                        .fill(BG_SIDEBAR)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(204.0);
                            ui.horizontal(|ui| {
                                ui.strong(format!(
                                    "Stiker Tersinkron ({})",
                                    self.stickers.len()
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
                                    ui.colored_label(
                                        TEXT_MUTED,
                                        "Belum ada stiker tersinkron. Kirim/terima stiker di WhatsApp atau klik '+ Impor Stiker'.",
                                    );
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

                // Bottom Composer Bar: [Attach] [Sticker] [Input] [Send] [Mic/VN]
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some((_, ref rsender, ref rbody)) = self.reply_target.clone() {
                            egui::Frame::new()
                                .fill(BG_SIDEBAR)
                                .corner_radius(6.0)
                                .inner_margin(egui::Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            ACCENT_GREEN,
                                            format!(
                                                "Membalas {rsender}: {}",
                                                truncate_preview(rbody, 55)
                                            ),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("x").clicked() {
                                                    self.reply_target = None;
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if self.ambiguous_send_warning {
                            ui.colored_label(
                                egui::Color32::from_rgb(245, 195, 75),
                                "Status kirim tidak pasti (timeout). Periksa dulu sebelum kirim ulang (FR-008).",
                            );
                        }

                        let is_read_only =
                            self.current_account().map(|a| a.read_only).unwrap_or(false);
                        if is_read_only {
                            ui.colored_label(
                                egui::Color32::from_rgb(220, 175, 80),
                                "Mode baca-saja: API key tidak memiliki izin 'send' (FR-022).",
                            );
                        } else {
                            ui.horizontal(|ui| {
                                // Attach File / Image
                                if icon_button(
                                    ui,
                                    Icon::Attach,
                                    18.0,
                                    egui::vec2(32.0, 32.0),
                                    ICON_MUTED,
                                    BG_HOVER_SUBTLE,
                                    "Lampirkan gambar, dokumen, atau audio (maks 25 MB)",
                                )
                                .clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new().pick_file() {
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

                                // Sticker / Emoji Drawer toggle
                                if icon_button(
                                    ui,
                                    Icon::Emoji,
                                    18.0,
                                    egui::vec2(32.0, 32.0),
                                    if self.show_sticker_drawer {
                                        ACCENT_GREEN
                                    } else {
                                        ICON_MUTED
                                    },
                                    BG_HOVER_SUBTLE,
                                    "Buka galeri stiker WhatsApp tersinkron",
                                )
                                .clicked()
                                {
                                    self.show_sticker_drawer = !self.show_sticker_drawer;
                                    if self.show_sticker_drawer {
                                        if let Some(ref acc_id) = active_acc {
                                            self.send_cmd(AppCommand::LoadStickers {
                                                account_id: acc_id.clone(),
                                            });
                                        }
                                    }
                                }

                                // Text input
                                let edit = ui.add_enabled(
                                    !self.sending_in_flight,
                                    egui::TextEdit::singleline(&mut self.composer_text)
                                        .hint_text("Ketik pesan...")
                                        .desired_width((ui.available_width() - 120.0).max(120.0)),
                                );
                                let enter_send = edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));

                                let send_btn = egui::Button::new(
                                    egui::RichText::new("Kirim")
                                        .color(egui::Color32::WHITE)
                                        .strong(),
                                )
                                .fill(ACCENT_GREEN)
                                .corner_radius(8.0);
                                let btn_send = ui
                                    .add_enabled(!self.sending_in_flight, send_btn)
                                    .clicked();

                                if enter_send || btn_send {
                                    self.trigger_send();
                                }

                                // Voice Note record / stop & send
                                if self.voice_recorder.is_recording() {
                                    let stop_btn = egui::Button::new(
                                        egui::RichText::new("Kirim VN")
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(egui::Color32::from_rgb(200, 50, 50));
                                    if ui.add(stop_btn).clicked() {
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
                                } else if icon_button(
                                    ui,
                                    Icon::Mic,
                                    18.0,
                                    egui::vec2(32.0, 32.0),
                                    ICON_MUTED,
                                    BG_HOVER_SUBTLE,
                                    "Rekam & kirim Voice Note dari mikrofon",
                                )
                                .clicked()
                                {
                                    let temp_dir = self.data_dir.join("tmp_vn");
                                    if let Err(e) = self.voice_recorder.start(&temp_dir) {
                                        self.banner_error = Some(e);
                                    } else {
                                        self.banner_info = Some(
                                            "Merekam Voice Note... klik 'Kirim VN' untuk mengirim."
                                                .into(),
                                        );
                                    }
                                }
                            });
                        }
                    });
            });
    }
}
