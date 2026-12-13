use eframe::egui;

use crate::app_state::{PageLoadState, WahaDeskApp};
use crate::theme::{
    font_bold, font_medium, font_regular, rich_bold, rich_medium, rich_regular, ACCENT_BLUE,
    ACCENT_DANGER, ACCENT_GREEN, ACTIVE_PILL_BG, ACTIVE_PILL_TEXT, BG_ELEVATED, BG_HOVER_SUBTLE,
    BG_INPUT, BG_NAV_RAIL, BG_POPOVER, BG_SURFACE, BORDER_DIVIDER_SOFT, BORDER_SUBTLE, ICON_MUTED,
    TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::anim::{
    anim_bool, anim_hover, fade, lerp_color, popover_alpha, DUR_POPOVER, DUR_POPOVER_EXIT, DUR_TAB,
};
use crate::ui::avatar::{paint_circle_avatar, paint_stacked_community_avatar};
use crate::ui::helpers::{format_short_time_with_today, BG_HEADER};
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::status_banner::{
    render_status_banner, should_show_status_banner, StatusBannerAction,
};
use crate::ui::{is_muted_at, popover_outside_click_closes, ChatFilter, NavTab, SettingsSection};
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
            .exact_width(crate::ui::responsive::chat_sidebar_width(ctx))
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
                                        if self.sidebar_menu_open {
                                            self.sidebar_menu_opened_at = now_secs;
                                        }
                                    }
                                    ui.add_space(6.0);

                                    // FAB 36x36 #21C063 with Icon::NewChat #0A0A0A.
                                    // Hover: hijau sedikit lebih terang, fade DUR_HOVER.
                                    let (fab_r, fab_resp) = ui.allocate_exact_size(
                                        egui::vec2(36.0, 36.0),
                                        egui::Sense::click(),
                                    );
                                    let fab_t = anim_hover(
                                        ui.ctx(),
                                        fab_resp.id.with("wahadesk_new_chat_fab_hover"),
                                        fab_resp.hovered(),
                                    );
                                    ui.painter().circle_filled(
                                        fab_r.center(),
                                        18.0,
                                        lerp_color(
                                            ACCENT_GREEN,
                                            egui::Color32::from_rgb(0x2B, 0xD3, 0x74),
                                            fab_t,
                                        ),
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::NewChat,
                                        egui::Rect::from_center_size(
                                            fab_r.center(),
                                            egui::vec2(18.0, 18.0),
                                        ),
                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                    );
                                    if fab_resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text("Chat baru")
                                        .clicked()
                                    {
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
                                        self.messages_cache.clear();
                                        self.clear_active_messages();
                                        // Ganti akun: filter label & pencarian akun
                                        // lama tidak berlaku; label dimuat ulang
                                        // lewat SelectAccount di send_cmd.
                                        self.selected_label = None;
                                        self.label_filter_open = false;
                                        self.search_query.clear();
                                        self.search_results.clear();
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
                                                    display_name: None,
                                                });
                                            }
                                        }
                                    });
                                });
                        });
                }

                // Buat grup/komunitas/saluran, gabung tautan, terblokir
                if self.show_new_chat {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 2))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                use crate::ui::groups_admin::CreateKind;
                                if ui.button("Grup baru").clicked() {
                                    self.open_create_dialog(CreateKind::Group);
                                }
                                if ui.button("Komunitas baru").clicked() {
                                    self.open_create_dialog(CreateKind::Community);
                                }
                                if ui.button("Saluran baru").clicked() {
                                    self.open_create_dialog(CreateKind::Channel);
                                }
                                if ui.button("Gabung via tautan").clicked() {
                                    self.open_create_dialog(CreateKind::JoinLink);
                                }
                                if ui.button("Kontak terblokir").clicked() {
                                    self.open_create_dialog(CreateKind::BlockedList);
                                }
                            });
                        });
                }

                // F4-02: Search pill 379x40 di kontainer 48 (margin 16/4),
                // ikon 16, r=20. Fokus: latar+border memudar DUR_HOVER;
                // tombol x memudar masuk/keluar tanpa menggeser teks
                // (slot 22px selalu dicadangkan).
                // Id TextEdit frame sebelumnya (disimpan di temp data) untuk
                // mengetahui fokus sebelum pill digambar frame ini.
                let search_id = ctx.data(|d| {
                    d.get_temp::<egui::Id>(egui::Id::new("wahadesk_sidebar_search_widget_id"))
                });
                let search_focused =
                    search_id.is_some() && ctx.memory(|m| m.focused()) == search_id;
                let focus_t = anim_hover(
                    ctx,
                    egui::Id::new("wahadesk_sidebar_search_focus"),
                    search_focused,
                );
                let clear_t = anim_hover(
                    ctx,
                    egui::Id::new("wahadesk_sidebar_search_clear"),
                    !self.search_query.is_empty(),
                );
                let mut search_x_rect: Option<egui::Rect> = None;
                let pill_resp = egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(16, 4))
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .fill(lerp_color(
                                BG_INPUT,
                                egui::Color32::from_rgb(0x2A, 0x2D, 0x2D),
                                focus_t,
                            ))
                            .corner_radius(egui::CornerRadius::same(20))
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                fade(
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64),
                                    focus_t,
                                ),
                            ))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height(24.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    inline_icon(
                                        ui,
                                        Icon::Search,
                                        16.0,
                                        lerp_color(ICON_MUTED, TEXT_BRIGHT, focus_t),
                                    );
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.search_query)
                                            .frame(false)
                                            .font(font_regular(13.5))
                                            .hint_text("Cari atau mulai obrolan baru")
                                            .desired_width(
                                                (ui.available_width() - 34.0).max(100.0),
                                            ),
                                    );
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::new("wahadesk_sidebar_search_widget_id"),
                                            resp.id,
                                        );
                                    });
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
                                    // Tombol x custom agar alpha bisa dianimasikan.
                                    let (x_rect, x_resp) = ui.allocate_exact_size(
                                        egui::vec2(22.0, 22.0),
                                        if clear_t > 0.01 {
                                            egui::Sense::click()
                                        } else {
                                            egui::Sense::hover()
                                        },
                                    );
                                    search_x_rect = Some(x_rect);
                                    if clear_t > 0.01 {
                                        let x_hover_t = anim_hover(
                                            ui.ctx(),
                                            x_resp.id.with("wahadesk_search_x_hover"),
                                            x_resp.hovered(),
                                        );
                                        if x_hover_t > 0.01 {
                                            ui.painter().circle_filled(
                                                x_rect.center(),
                                                11.0,
                                                fade(BG_HOVER_SUBTLE, x_hover_t * clear_t),
                                            );
                                        }
                                        paint_icon(
                                            ui,
                                            Icon::Close,
                                            egui::Rect::from_center_size(
                                                x_rect.center(),
                                                egui::vec2(13.0, 13.0),
                                            ),
                                            fade(ICON_MUTED, clear_t),
                                        );
                                        if x_resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text("Hapus pencarian")
                                            .clicked()
                                            && !self.search_query.is_empty()
                                        {
                                            self.search_query.clear();
                                            self.search_results.clear();
                                            resp.request_focus();
                                        }
                                    }
                                });
                            });
                    });
                // Seluruh pill pencarian bisa diklik untuk fokus (bukan
                // hanya area teks); klik tombol x dikecualikan.
                if let (Some(sid), Some(pos)) = (
                    search_id,
                    ctx.input(|i| {
                        if i.pointer.primary_clicked() {
                            i.pointer.interact_pos()
                        } else {
                            None
                        }
                    }),
                ) {
                    if pill_resp.response.rect.contains(pos)
                        && !search_x_rect.is_some_and(|r| r.contains(pos))
                    {
                        ctx.memory_mut(|m| m.request_focus(sid));
                    }
                }

                // F4-03: Filter Chips (32px, r=16, gap 6) OR Tab Header (Archived / Communities / Channels)
                let group_chats = self
                    .chats
                    .iter()
                    .filter(|c| !c.is_archived && !c.is_channel && c.chat_id.ends_with("@g.us"))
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
                                    ui.horizontal(|ui| {
                                        ui.label(rich_medium(
                                            "Saluran (Channels)",
                                            15.5,
                                            TEXT_BRIGHT,
                                        ));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("Saluran baru").clicked() {
                                                    self.open_create_dialog(
                                                        crate::ui::groups_admin::CreateKind::Channel,
                                                    );
                                                }
                                                if icon_button(
                                                    ui,
                                                    Icon::Refresh,
                                                    15.0,
                                                    egui::vec2(30.0, 30.0),
                                                    TEXT_BRIGHT,
                                                    BG_HOVER_SUBTLE,
                                                    "Muat ulang saluran",
                                                )
                                                .clicked()
                                                {
                                                    self.begin_tab_load(NavTab::Channels);
                                                }
                                            },
                                        );
                                    });
                                    let channel_total = self
                                        .chats
                                        .iter()
                                        .filter(|c| {
                                            !c.is_archived
                                                && (c.is_channel
                                                    || c.chat_id.ends_with("@newsletter"))
                                        })
                                        .count();
                                    ui.label(rich_regular(
                                        if channel_total > 0 {
                                            format!("{channel_total} saluran yang Anda ikuti")
                                        } else {
                                            "Pembaruan saluran WhatsApp yang Anda ikuti".to_string()
                                        },
                                        12.0,
                                        TEXT_SECONDARY,
                                    ));
                                    match self.channels_page_state.clone() {
                                        PageLoadState::Loading | PageLoadState::Idle => {
                                            ui.horizontal(|ui| {
                                                ui.spinner();
                                                ui.label(rich_regular(
                                                    "Memuat saluran yang Anda ikuti...",
                                                    12.0,
                                                    TEXT_SECONDARY,
                                                ));
                                            });
                                        }
                                        PageLoadState::Failed(err) => {
                                            ui.label(rich_regular(
                                                format!("Gagal memuat saluran: {err}"),
                                                12.0,
                                                ACCENT_DANGER,
                                            ));
                                            if ui.button("Coba lagi").clicked() {
                                                self.begin_tab_load(NavTab::Channels);
                                            }
                                        }
                                        PageLoadState::Loaded => {}
                                    }
                                });
                        });
                } else {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                // Label chip polos seperti WhatsApp (tanpa hitungan).
                                let pills: &[(ChatFilter, String)] = &[
                                    (ChatFilter::All, "Semua".into()),
                                    (ChatFilter::Unread, "Belum dibaca".into()),
                                    (ChatFilter::Favorites, "Favorit".into()),
                                    (ChatFilter::Groups, "Grup".into()),
                                ];
                                for (filt, lbl) in pills {
                                    let active =
                                        self.chat_filter == *filt && self.selected_label.is_none();
                                    let salt = match filt {
                                        ChatFilter::All => "all",
                                        ChatFilter::Unread => "unread",
                                        ChatFilter::Favorites => "favorites",
                                        ChatFilter::Groups => "groups",
                                    };
                                    if filter_chip(ui, lbl, active, salt) {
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
                                let (lbl_clicked, lbl_rect) =
                                    filter_chip_rect(ui, &lbl_text, lbl_active, "labels");
                                if lbl_clicked {
                                    self.label_filter_anchor = lbl_rect.left_bottom();
                                    self.label_filter_open = !self.label_filter_open;
                                    if self.label_filter_open {
                                        self.label_filter_opened_at = now_secs;
                                    }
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
                    // Tampil di daftar utama (juga saat arsip kosong),
                    // tetapi disembunyikan saat mencari / filter / label
                    // aktif agar hasil tidak tercampur baris arsip.
                    if self.search_query.trim().is_empty()
                        && self.chat_filter == ChatFilter::All
                        && self.selected_label.is_none()
                    {
                        let (ar, aresp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 46.0),
                            egui::Sense::click(),
                        );
                        let ar_hover_t = anim_hover(
                            ui.ctx(),
                            egui::Id::new("wahadesk_archived_row_hover"),
                            aresp.hovered(),
                        );
                        if ar_hover_t > 0.01 {
                            ui.painter()
                                .rect_filled(ar, 0.0, fade(BG_HOVER_SUBTLE, ar_hover_t));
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
                            if archived_chats > 0 {
                                archived_chats.to_string()
                            } else {
                                String::new()
                            },
                            font_medium(12.5),
                            ACCENT_GREEN,
                        );
                        if aresp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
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
                        // Saluran hanya di tab Saluran (tidak bila
                        // terarsip); filter lain mengecualikannya.
                        // Bendera saja: channel yang sudah ditinggalkan
                        // (is_channel=false) tidak hidup lagi oleh suffix.
                        let is_channel = c.is_channel || c.chat_id.ends_with("@newsletter");
                        let matches_tab = match self.nav_tab {
                            NavTab::Archived => c.is_archived,
                            NavTab::Channels => !c.is_archived && is_channel,
                            NavTab::Communities => !c.is_archived && c.chat_id.ends_with("@g.us"),
                            _ => match self.chat_filter {
                                ChatFilter::All => !c.is_archived && !is_channel,
                                ChatFilter::Unread => {
                                    !c.is_archived && !is_channel && c.unread_count > 0
                                }
                                ChatFilter::Favorites => {
                                    !c.is_archived
                                        && !is_channel
                                        && (c.is_favorite
                                            || self.favorite_chats.contains(&c.chat_id))
                                }
                                ChatFilter::Groups => {
                                    !c.is_archived && !c.is_channel && c.chat_id.ends_with("@g.us")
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
                let pagination_reserve = if self.chats_total.is_some()
                    || self.chats_has_more
                    || self.chats_loading_more
                    || self.chats_load_more_error.is_some()
                {
                    30.0
                } else {
                    0.0
                };
                let banner_reserve = if banner_visible { 68.0 } else { 0.0 } + pagination_reserve;
                let list_h = (ui.available_height() - banner_reserve).max(120.0);

                if visible_indices.is_empty()
                    && self.nav_tab == NavTab::Channels
                    && self.channels_page_state == PageLoadState::Loaded
                    && self.search_query.trim().is_empty()
                {
                    ui.add_space(48.0);
                    ui.vertical_centered(|ui| {
                        ui.label(rich_regular(
                            "Anda belum mengikuti saluran WhatsApp.",
                            13.5,
                            TEXT_SECONDARY,
                        ));
                        ui.add_space(6.0);
                        ui.label(rich_regular(
                            "Saluran yang Anda ikuti di ponsel akan muncul di sini.",
                            12.0,
                            TEXT_SECONDARY,
                        ));
                    });
                }

                let now_ts = chrono::Local::now().timestamp();
                let mut clicked_chat_id: Option<String> = None;
                let mut quick_menu_target: Option<(String, egui::Pos2)> = None;
                let mut avatar_fetch_queue: Vec<(String, String)> = Vec::new();
                let active_acc_for_av = self.selected_account_id.clone();

                // F4-05/06/07: Baris chat virtualized 68px, seleksi & hover
                // full-bleed persegi (bukan kartu inset radius), fade
                // DUR_HOVER, chevron fade+geser 4px, klik-kanan membuka
                // menu opsi chat yang sama dengan chevron, ellipsis nama/
                // preview berbasis lebar piksel galley asli.
                // Scrollbar tipis melayang: tidak menggeser lebar baris.
                ui.style_mut().spacing.scroll.floating = true;
                ui.style_mut().spacing.scroll.floating_allocated_width = 0.0;
                ui.style_mut().spacing.scroll.floating_width = 6.0;
                ui.style_mut().spacing.scroll.bar_width = 6.0;
                let prev_item_spacing = ui.spacing().item_spacing;
                ui.spacing_mut().item_spacing.y = 0.0;
                if visible_indices.is_empty() {
                    // Empty state jujur untuk pencarian/filter/label.
                    let (empty_rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), list_h),
                        egui::Sense::hover(),
                    );
                    let (empty_title, empty_sub) = if !q_lower.is_empty() {
                        (
                            format!("Tidak ada hasil untuk \"{}\"", self.search_query.trim()),
                            "Coba kata kunci lain atau periksa ejaan.".to_string(),
                        )
                    } else if self.selected_label.is_some() {
                        (
                            "Tidak ada chat dengan label ini".to_string(),
                            "Chat berlabel ini akan muncul di sini.".to_string(),
                        )
                    } else {
                        match self.nav_tab {
                            NavTab::Archived => (
                                "Tidak ada chat diarsipkan".to_string(),
                                "Chat yang Anda arsipkan akan muncul di sini.".to_string(),
                            ),
                            NavTab::Channels => (
                                "Belum mengikuti saluran".to_string(),
                                "Saluran WhatsApp yang Anda ikuti akan muncul di sini.".to_string(),
                            ),
                            _ => match self.chat_filter {
                                ChatFilter::Unread => (
                                    "Tidak ada pesan belum dibaca".to_string(),
                                    "Semua chat sudah dibaca.".to_string(),
                                ),
                                ChatFilter::Favorites => (
                                    "Belum ada chat favorit".to_string(),
                                    "Tandai chat sebagai favorit agar muncul di sini.".to_string(),
                                ),
                                ChatFilter::Groups => (
                                    "Tidak ada grup".to_string(),
                                    "Grup WhatsApp Anda akan muncul di sini.".to_string(),
                                ),
                                ChatFilter::All => (
                                    "Belum ada chat".to_string(),
                                    "Mulai obrolan baru untuk melihatnya di sini.".to_string(),
                                ),
                            },
                        }
                    };
                    paint_icon(
                        ui,
                        Icon::Search,
                        egui::Rect::from_center_size(
                            egui::pos2(empty_rect.center().x, empty_rect.center().y - 52.0),
                            egui::vec2(40.0, 40.0),
                        ),
                        ICON_MUTED,
                    );
                    ui.painter().text(
                        egui::pos2(empty_rect.center().x, empty_rect.center().y - 8.0),
                        egui::Align2::CENTER_CENTER,
                        empty_title,
                        font_medium(15.0),
                        TEXT_PRIMARY,
                    );
                    ui.painter().text(
                        egui::pos2(empty_rect.center().x, empty_rect.center().y + 18.0),
                        egui::Align2::CENTER_CENTER,
                        empty_sub,
                        font_regular(13.0),
                        TEXT_SECONDARY,
                    );
                }
                let chat_scroll_out = egui::ScrollArea::vertical()
                    // Ganti tab/filter/label = scroll kembali ke atas.
                    .id_salt(format!(
                        "virtual_chat_list_{:?}_{:?}_{}",
                        self.nav_tab,
                        self.chat_filter,
                        self.selected_label.as_deref().unwrap_or("")
                    ))
                    .max_height(if visible_indices.is_empty() {
                        0.0
                    } else {
                        list_h
                    })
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
                            // Senyap kedaluwarsa tidak lagi ditampilkan;
                            // set lokal hanya berlaku bila tak ada tenggat.
                            let is_muted = is_muted_at(chat.muted_until, now_ts)
                                || (chat.muted_until.is_none()
                                    && self.muted_chats.contains(&chat.chat_id));
                            let photo = self.avatar_textures.get(&chat.chat_id);
                            let draft_text = self.drafts.get(&chat.chat_id);

                            let (row_rect, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 68.0),
                                egui::Sense::hover(),
                            );
                            // Id stabil per chat: fokus keyboard dan
                            // AccessKit tidak berpindah saat baris
                            // ter-virtualisasi oleh show_rows.
                            let row_resp = ui.interact(
                                row_rect,
                                egui::Id::new(("wahadesk_chat_row", chat.chat_id.as_str())),
                                egui::Sense::click(),
                            );
                            crate::ui::responsive::a11y(
                                &row_resp,
                                egui::WidgetType::Button,
                                if chat.unread_count > 0 {
                                    format!(
                                        "Obrolan {}, {} pesan belum dibaca",
                                        chat.name, chat.unread_count
                                    )
                                } else {
                                    format!("Obrolan {}", chat.name)
                                },
                                Some(is_selected),
                            );
                            crate::ui::responsive::focus_ring(ui, &row_resp, 8.0, 2.0);
                            let hover_t = anim_hover(
                                ui.ctx(),
                                egui::Id::new(("wahadesk_chat_row_hover", chat.chat_id.as_str())),
                                row_resp.hovered(),
                            );
                            // Seleksi tampil instan (tanpa fade masuk)
                            // agar highlight + hilangnya badge unread
                            // tidak terlambat; hover tetap fade.
                            let selected_t = if is_selected { 1.0 } else { 0.0 };
                            if hover_t > 0.01 && selected_t < 0.99 {
                                ui.painter().rect_filled(
                                    row_rect,
                                    0.0,
                                    fade(BG_HOVER_SUBTLE, hover_t * (1.0 - selected_t)),
                                );
                            }
                            if selected_t > 0.01 {
                                ui.painter()
                                    .rect_filled(row_rect, 0.0, fade(BG_INPUT, selected_t));
                            }

                            // Avatar 46 (bertumpuk untuk chat komunitas).
                            let avatar_center =
                                egui::pos2(row_rect.left() + 16.0 + 23.0, row_rect.center().y);
                            if let Some(ref cjid) = chat.community_jid {
                                let parent_name = chat
                                    .community_name
                                    .as_deref()
                                    .filter(|n| !n.trim().is_empty())
                                    .or_else(|| {
                                        self.communities
                                            .iter()
                                            .find(|cm| &cm.jid == cjid)
                                            .map(|cm| cm.name.as_str())
                                    })
                                    .unwrap_or("Komunitas");
                                paint_stacked_community_avatar(
                                    ui,
                                    egui::Rect::from_center_size(
                                        avatar_center,
                                        egui::vec2(46.0, 46.0),
                                    ),
                                    parent_name,
                                    self.avatar_textures.get(cjid),
                                    &chat.name,
                                    photo,
                                );
                            } else {
                                paint_circle_avatar(
                                    ui,
                                    avatar_center,
                                    46.0,
                                    &chat.name,
                                    photo,
                                    None,
                                );
                            }

                            let text_x = row_rect.left() + 16.0 + 46.0 + 12.0;
                            let right = row_rect.right() - 16.0;
                            let name_y = row_rect.center().y - 11.0;
                            let preview_y = row_rect.center().y + 12.0;

                            // Baris atas: nama 15.5 (ellipsis piksel, ruang
                            // waktu diperhitungkan) + waktu 11.5 kanan.
                            let ts_str = format_short_time_with_today(
                                chat.last_message_ts.unwrap_or(0),
                                today,
                            );
                            let ts_w = text_w(ui, &ts_str, font_regular(11.5));
                            let name_max = (right - text_x - ts_w - 8.0).max(40.0);
                            let name_disp =
                                ellipsize_px(ui, &chat.name, font_medium(15.5), name_max);
                            ui.painter().text(
                                egui::pos2(text_x, name_y),
                                egui::Align2::LEFT_CENTER,
                                name_disp,
                                font_medium(15.5),
                                TEXT_PRIMARY,
                            );
                            ui.painter().text(
                                egui::pos2(right, name_y),
                                egui::Align2::RIGHT_CENTER,
                                ts_str,
                                font_regular(11.5),
                                if chat.unread_count > 0 {
                                    ACCENT_GREEN
                                } else {
                                    TEXT_SECONDARY
                                },
                            );

                            // Klaster kanan baris bawah: chevron (hover),
                            // badge unread, pin, mute, lock. Lebar chevron
                            // dianimasikan agar badge/ikon bergeser halus,
                            // bukan melompat, saat chevron muncul.
                            let chev_w = 24.0 * hover_t;
                            let badge_w = if chat.unread_count > 0 { 20.0 } else { 0.0 };
                            let pin_w = if chat.is_pinned { 11.0 } else { 0.0 };
                            let mute_w = if is_muted { 12.0 } else { 0.0 };
                            let lock_w = if chat.is_locked { 11.0 } else { 0.0 };
                            let cluster_w = [chev_w, badge_w, pin_w, mute_w, lock_w]
                                .iter()
                                .filter(|w| **w > 0.5)
                                .fold(0.0_f32, |acc, w| if acc > 0.0 { acc + 5.0 + w } else { *w });

                            // Baris bawah: preview 13 (ellipsis piksel),
                            // draf, dan centang dari field nyata
                            // last_message_from_me/ack (bukan prefiks teks).
                            // pesan terakhir; lihat laporan Fase 4).
                            let preview_max = (right - text_x - cluster_w - 8.0).max(40.0);
                            if let Some(draft) = draft_text {
                                let draft_lbl_w = text_w(ui, "Draf: ", font_medium(13.0));
                                ui.painter().text(
                                    egui::pos2(text_x, preview_y),
                                    egui::Align2::LEFT_CENTER,
                                    "Draf:",
                                    font_medium(13.0),
                                    ACCENT_GREEN,
                                );
                                let draft_disp = ellipsize_px(
                                    ui,
                                    draft,
                                    font_regular(13.0),
                                    (preview_max - draft_lbl_w).max(24.0),
                                );
                                ui.painter().text(
                                    egui::pos2(text_x + draft_lbl_w, preview_y),
                                    egui::Align2::LEFT_CENTER,
                                    draft_disp,
                                    font_regular(13.0),
                                    ICON_MUTED,
                                );
                            } else {
                                let prev_raw = chat.last_message_preview.as_deref().unwrap_or("");
                                let prev = prev_raw;
                                let tick = match chat.last_tick_ack() {
                                    Some(0) => Some((Icon::Clock, ICON_MUTED)),
                                    Some(1) => Some((Icon::CheckSingle, ICON_MUTED)),
                                    Some(2) => Some((Icon::CheckDouble, ICON_MUTED)),
                                    Some(_) => Some((Icon::CheckDouble, ACCENT_BLUE)),
                                    None => None,
                                };
                                let mut px = text_x;
                                let mut avail = preview_max;
                                if let Some((tick_icon, tick_color)) = tick {
                                    paint_icon(
                                        ui,
                                        tick_icon,
                                        egui::Rect::from_center_size(
                                            egui::pos2(px + 8.0, preview_y),
                                            egui::vec2(16.0, 16.0),
                                        ),
                                        tick_color,
                                    );
                                    px += 20.0;
                                    avail = (avail - 20.0).max(24.0);
                                }
                                let prev_disp = ellipsize_px(ui, prev, font_regular(13.0), avail);
                                ui.painter().text(
                                    egui::pos2(px, preview_y),
                                    egui::Align2::LEFT_CENTER,
                                    prev_disp,
                                    font_regular(13.0),
                                    ICON_MUTED,
                                );
                            }

                            // Gambar klaster kanan dari kanan ke kiri.
                            let mut cx = right;
                            if hover_t > 0.01 || row_resp.has_focus() {
                                // Chevron fade + geser 4px dari kanan.
                                // Fokus keyboard juga menampilkannya.
                                let chev_center =
                                    egui::pos2(cx - 10.0 + (1.0 - hover_t) * 4.0, preview_y);
                                let chev_rect = egui::Rect::from_center_size(
                                    chev_center,
                                    egui::vec2(20.0, 20.0),
                                );
                                let chev_resp = ui.interact(
                                    chev_rect,
                                    egui::Id::new((
                                        "wahadesk_chat_row_chevron",
                                        chat.chat_id.as_str(),
                                    )),
                                    egui::Sense::click(),
                                );
                                crate::ui::responsive::a11y(
                                    &chev_resp,
                                    egui::WidgetType::Button,
                                    format!("Menu cepat obrolan {}", chat.name),
                                    None,
                                );
                                crate::ui::responsive::focus_ring(ui, &chev_resp, 10.0, 0.0);
                                if chev_resp.hovered() || chev_resp.has_focus() {
                                    ui.painter().circle_filled(
                                        chev_center,
                                        10.0,
                                        fade(
                                            BG_HOVER_SUBTLE,
                                            if chev_resp.has_focus() { 1.0 } else { hover_t },
                                        ),
                                    );
                                }
                                paint_icon(
                                    ui,
                                    Icon::ChevronDown,
                                    egui::Rect::from_center_size(
                                        chev_center,
                                        egui::vec2(13.0, 13.0),
                                    ),
                                    fade(
                                        ICON_MUTED,
                                        if chev_resp.has_focus() || row_resp.has_focus() {
                                            1.0
                                        } else {
                                            hover_t
                                        },
                                    ),
                                );
                                if chev_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Menu cepat obrolan")
                                    .clicked()
                                {
                                    quick_menu_target =
                                        Some((chat.chat_id.clone(), chev_rect.right_bottom()));
                                }
                                cx -= chev_w + 5.0;
                            }
                            if chat.unread_count > 0 {
                                let badge_center = egui::pos2(cx - 10.0, preview_y);
                                ui.painter().circle_filled(badge_center, 10.0, ACCENT_GREEN);
                                ui.painter().text(
                                    badge_center,
                                    egui::Align2::CENTER_CENTER,
                                    chat.unread_count.min(99).to_string(),
                                    font_bold(10.5),
                                    egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                );
                                let _ = ui
                                    .interact(
                                        egui::Rect::from_center_size(
                                            badge_center,
                                            egui::vec2(20.0, 20.0),
                                        ),
                                        egui::Id::new((
                                            "wahadesk_chat_row_badge",
                                            chat.chat_id.as_str(),
                                        )),
                                        egui::Sense::hover(),
                                    )
                                    .on_hover_text(format!(
                                        "{} pesan belum dibaca",
                                        chat.unread_count
                                    ));
                                cx -= badge_w + 5.0;
                            }
                            for (flag, icon, w, tip) in [
                                (chat.is_pinned, Icon::Pin, pin_w, "Disematkan"),
                                (is_muted, Icon::Mute, mute_w, "Disenyapkan"),
                                (chat.is_locked, Icon::Lock, lock_w, "Terkunci"),
                            ] {
                                if flag {
                                    let icon_center = egui::pos2(cx - w / 2.0, preview_y);
                                    paint_icon(
                                        ui,
                                        icon,
                                        egui::Rect::from_center_size(icon_center, egui::vec2(w, w)),
                                        if icon == Icon::Lock {
                                            ACCENT_GREEN
                                        } else {
                                            ICON_MUTED
                                        },
                                    );
                                    let _ = ui
                                        .interact(
                                            egui::Rect::from_center_size(
                                                icon_center,
                                                egui::vec2(w.max(14.0), 18.0),
                                            ),
                                            egui::Id::new((
                                                "wahadesk_chat_row_status_icon",
                                                chat.chat_id.as_str(),
                                                tip,
                                            )),
                                            egui::Sense::hover(),
                                        )
                                        .on_hover_text(tip);
                                    cx -= w + 5.0;
                                }
                            }
                            let _ = cx;

                            // Divider bawah sejajar kolom teks (gaya WhatsApp).
                            ui.painter().line_segment(
                                [
                                    egui::pos2(text_x, row_rect.bottom() - 0.5),
                                    egui::pos2(row_rect.right(), row_rect.bottom() - 0.5),
                                ],
                                egui::Stroke::new(
                                    1.0_f32,
                                    fade(BORDER_DIVIDER_SOFT, 1.0 - selected_t * 0.5),
                                ),
                            );

                            if row_resp.secondary_clicked() {
                                let pos = ui
                                    .input(|i| i.pointer.interact_pos())
                                    .unwrap_or_else(|| row_rect.right_bottom());
                                quick_menu_target = Some((chat.chat_id.clone(), pos));
                            } else if row_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                                && quick_menu_target.is_none()
                            {
                                clicked_chat_id = Some(chat.chat_id.clone());
                            }
                        }
                    });
                ui.spacing_mut().item_spacing = prev_item_spacing;

                // Paginasi daftar chat: muat halaman berikut saat
                // mendekati bawah + label total/loading jujur.
                {
                    let near_bottom = chat_scroll_out.content_size.y
                        - chat_scroll_out.state.offset.y
                        - chat_scroll_out.inner_rect.height()
                        < 500.0;
                    let can_load_more = self.nav_tab == NavTab::Chats
                        && self.chat_filter == ChatFilter::All
                        && self.search_query.trim().is_empty()
                        && self.selected_label.is_none()
                        && self.chats_has_more
                        && !self.chats_loading_more;
                    if near_bottom && can_load_more {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            self.chats_loading_more = true;
                            self.chats_load_more_error = None;
                            let offset = if self.chats_next_offset > 0 {
                                self.chats_next_offset
                            } else {
                                self.chats.len()
                            };
                            self.send_cmd(AppCommand::LoadMoreChats {
                                account_id: acc_id,
                                offset,
                            });
                        }
                    }
                    if self.chats_loading_more
                        || self.chats_load_more_error.is_some()
                        || self.chats_total.is_some()
                    {
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            if self.chats_loading_more {
                                ui.spinner();
                                ui.label(rich_regular(
                                    "Memuat chat berikutnya...",
                                    12.0,
                                    TEXT_SECONDARY,
                                ));
                            } else if let Some(err) = self.chats_load_more_error.clone() {
                                ui.label(rich_regular(
                                    format!("Gagal memuat chat berikutnya: {err}"),
                                    12.0,
                                    ACCENT_DANGER,
                                ));
                                if ui.small_button("Coba lagi").clicked() {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        self.chats_loading_more = true;
                                        self.chats_load_more_error = None;
                                        let offset = if self.chats_next_offset > 0 {
                                            self.chats_next_offset
                                        } else {
                                            self.chats.len()
                                        };
                                        self.send_cmd(AppCommand::LoadMoreChats {
                                            account_id: acc_id,
                                            offset,
                                        });
                                    }
                                }
                            } else if let Some(total) = self.chats_total {
                                let hint = if self.chats_has_more {
                                    " - gulir ke bawah untuk memuat lagi"
                                } else {
                                    ""
                                };
                                ui.label(rich_regular(
                                    format!(
                                        "Menampilkan {} dari {} chat{}",
                                        visible_indices.len(),
                                        total,
                                        hint
                                    ),
                                    12.0,
                                    TEXT_SECONDARY,
                                ));
                            }
                        });
                        ui.add_space(4.0);
                    }
                }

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
                    // Chevron/klik-kanan hanya membuka menu: chat TIDAK
                    // dibuka dan tidak ditandai terbaca. Aksi menu bekerja
                    // pada chat_options_target, bukan chat terpilih.
                    self.chat_options_target = Some(cid);
                    self.chat_options_anchor = pos;
                    self.chat_options_open = true;
                    self.chat_options_opened_at = now_secs;
                } else if let Some(cid) = clicked_chat_id {
                    self.open_chat(cid, window_focused);
                    // Frame berikutnya segera: badge unread hilang dan
                    // seleksi tampil tanpa menunggu input lain.
                    ui.ctx().request_repaint();
                }
            });

        // F4-01: Sidebar More Popover Menu — masuk fade+skala semu
        // 0.96->1 selama DUR_POPOVER dari titik jangkar (tepi kanan
        // tetap), keluar fade DUR_POPOVER_EXIT; selama fase keluar
        // aksi klik diabaikan.
        let menu_alpha = popover_alpha(
            ctx,
            "wahadesk_sidebar_menu_entrance",
            self.sidebar_menu_open,
            DUR_POPOVER,
            DUR_POPOVER_EXIT,
        );
        if let Some(menu_alpha) = menu_alpha {
            let menu_closing = !self.sidebar_menu_open;
            let menu_scale = 0.96 + 0.04 * menu_alpha;
            let mut close_menu = false;
            egui::Area::new(egui::Id::new("sidebar_more_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(
                    (self.sidebar_menu_anchor.x - 222.0 * menu_scale).max(70.0),
                    self.sidebar_menu_anchor.y + 4.0 - (1.0 - menu_alpha) * 4.0,
                ))
                .show(ctx, |ui| {
                    let resp = egui::Frame::new()
                        .fill(fade(BG_POPOVER, menu_alpha))
                        .corner_radius(egui::CornerRadius::same(12))
                        .stroke(egui::Stroke::new(1.0_f32, fade(BORDER_SUBTLE, menu_alpha)))
                        .inner_margin(egui::Margin::symmetric(6, 6))
                        .show(ui, |ui| {
                            ui.set_width(210.0 * menu_scale);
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
                                let row_hover_t = anim_hover(
                                    ui.ctx(),
                                    bresp.id.with("wahadesk_sidebar_menu_row_hover"),
                                    bresp.hovered(),
                                );
                                if row_hover_t > 0.01 {
                                    ui.painter().rect_filled(
                                        r,
                                        8.0,
                                        fade(BG_HOVER_SUBTLE, row_hover_t * menu_alpha),
                                    );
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
                                    fade(ic_color, menu_alpha),
                                );
                                ui.painter().text(
                                    egui::pos2(r.left() + 42.0, r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    lbl,
                                    font_regular(13.5),
                                    fade(
                                        if code == 6 {
                                            crate::theme::ACCENT_DANGER
                                        } else if code == 3 {
                                            // Belum tersedia: tampil redup.
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_PRIMARY
                                        },
                                        menu_alpha,
                                    ),
                                );
                                let bresp = if code == 3 {
                                    bresp.on_hover_text(
                                        "Pesan berbintang belum tersedia di WahaDesk",
                                    )
                                } else {
                                    bresp
                                };
                                if bresp.clicked() && !menu_closing {
                                    match code {
                                        1 => self.show_new_chat = true,
                                        2 => {
                                            self.nav_tab = NavTab::Settings;
                                            self.settings_section =
                                                SettingsSection::AccountsAndDevices;
                                        }
                                        3 => {
                                            // Jujur: belum ada daftar pesan
                                            // berbintang; jangan pura-pura
                                            // mengaktifkan filter.
                                            self.banner_info = Some(
                                                "Pesan berbintang belum tersedia di WahaDesk."
                                                    .into(),
                                            );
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
                                            // Logout menghapus cache akun:
                                            // wajib konfirmasi dulu (dialog
                                            // dirender di app_state).
                                            self.confirm_logout_account_id =
                                                self.selected_account_id.clone();
                                        }
                                        _ => {}
                                    }
                                    close_menu = true;
                                }
                            }
                        });
                    if ui.input(|i| i.key_pressed(egui::Key::Escape))
                        || popover_outside_click_closes(
                            self.sidebar_menu_opened_at,
                            ui.input(|i| i.time),
                            ui.input(|i| i.pointer.any_click()),
                            resp.response.rect.contains(
                                ui.input(|i| i.pointer.interact_pos().unwrap_or_default()),
                            ),
                        )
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

/// Lebar teks (px) menurut galley font asli egui.
fn text_w(ui: &egui::Ui, text: &str, font: egui::FontId) -> f32 {
    ui.ctx()
        .fonts(|f| f.layout_no_wrap(text.to_string(), font, egui::Color32::WHITE))
        .size()
        .x
}

/// Ellipsis berbasis lebar piksel: teks dipotong dengan "…" hanya bila
/// lebar galley aslinya melebihi `max_w`. Menggantikan pemotongan
/// 22/27 karakter lama yang tidak memperhitungkan lebar font/ruang ikon.
fn ellipsize_px(ui: &egui::Ui, text: &str, font: egui::FontId, max_w: f32) -> String {
    let single_line = text.replace('\n', " ");
    ellipsize_with(&single_line, max_w, |t| text_w(ui, t, font.clone()))
}

/// Inti ellipsis yang dapat diuji tanpa font: `measure` mengembalikan
/// lebar teks dalam satuan yang sama dengan `max_w`. Binary search atas
/// batas karakter (aman UTF-8) agar pengukuran galley per baris sedikit.
fn ellipsize_with(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    if max_w <= 0.0 {
        return String::new();
    }
    if measure(text) <= max_w {
        return text.to_string();
    }
    let ellipsis_w = measure("…");
    if ellipsis_w > max_w {
        return String::new();
    }
    // Indeks byte setiap batas karakter.
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    // Cari jumlah karakter terbanyak yang muat bersama ellipsis.
    let (mut lo, mut hi) = (0usize, bounds.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = &text[..bounds[mid]];
        if measure(candidate) + ellipsis_w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out = text[..bounds[lo]].trim_end().to_string();
    out.push('…');
    out
}

/// Chip filter 32px r16: aktif `#103529`/`#D9FDD3` dengan transisi warna
/// DUR_TAB, hover memudar DUR_HOVER, border memudar saat menjadi aktif.
/// Mengembalikan `(diklik, rect)` agar pemanggil bisa menjangkar dropdown.
fn filter_chip_rect(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    salt: &str,
) -> (bool, egui::Rect) {
    let label_w = text_w(ui, label, font_medium(12.5));
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(label_w + 24.0, 32.0), egui::Sense::click());
    let active_t = anim_bool(
        ui.ctx(),
        egui::Id::new(("wahadesk_filter_chip_active", salt)),
        active,
        DUR_TAB,
    );
    let hover_t = anim_hover(
        ui.ctx(),
        egui::Id::new(("wahadesk_filter_chip_hover", salt)),
        resp.hovered(),
    );
    if hover_t > 0.01 && active_t < 0.99 {
        ui.painter().rect_filled(
            rect,
            16.0,
            fade(BG_HOVER_SUBTLE, hover_t * (1.0 - active_t)),
        );
    }
    if active_t > 0.01 {
        ui.painter()
            .rect_filled(rect, 16.0, fade(ACTIVE_PILL_BG, active_t));
    }
    if active_t < 0.99 {
        ui.painter().rect_stroke(
            rect,
            16.0,
            egui::Stroke::new(1.0_f32, fade(BORDER_SUBTLE, 1.0 - active_t)),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font_medium(12.5),
        lerp_color(ICON_MUTED, ACTIVE_PILL_TEXT, active_t),
    );
    crate::ui::responsive::a11y(
        &resp,
        egui::WidgetType::Button,
        format!("Filter {label}"),
        Some(active),
    );
    crate::ui::responsive::focus_ring(ui, &resp, 16.0, 0.0);
    let clicked = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    (clicked, rect)
}

fn filter_chip(ui: &mut egui::Ui, label: &str, active: bool, salt: &str) -> bool {
    filter_chip_rect(ui, label, active, salt).0
}

#[cfg(test)]
mod tests {
    use super::ellipsize_with;

    /// Pengukur palsu: setiap karakter selebar 10 satuan.
    fn measure10(t: &str) -> f32 {
        t.chars().count() as f32 * 10.0
    }

    #[test]
    fn ellipsize_keeps_text_that_fits() {
        assert_eq!(ellipsize_with("Halo", 40.0, measure10), "Halo");
        assert_eq!(ellipsize_with("", 40.0, measure10), "");
    }

    #[test]
    fn ellipsize_truncates_to_pixel_budget() {
        // Anggaran 50: 4 karakter + ellipsis (10) = 50.
        assert_eq!(ellipsize_with("Halo dunia", 50.0, measure10), "Halo…");
        // Spasi di ujung potongan dibuang sebelum ellipsis.
        assert_eq!(ellipsize_with("Halo dunia", 60.0, measure10), "Halo…");
    }

    #[test]
    fn ellipsize_respects_wide_and_narrow_glyphs() {
        // 'W' lebar 20, 'i' lebar 4: anggaran yang sama memuat lebih
        // banyak 'i' daripada 'W' — inilah yang tidak bisa dilakukan
        // pemotongan berbasis jumlah karakter.
        let measure = |t: &str| {
            t.chars()
                .map(|c| match c {
                    'W' => 20.0,
                    'i' => 4.0,
                    '…' => 10.0,
                    _ => 10.0,
                })
                .sum()
        };
        assert_eq!(ellipsize_with("WWWWWW", 50.0, measure), "WW…");
        assert_eq!(ellipsize_with("iiiiiiiiii", 50.0, measure), "iiiiiiiiii");
    }

    #[test]
    fn ellipsize_handles_utf8_and_tiny_budget() {
        assert_eq!(ellipsize_with("héllo wörld", 50.0, measure10), "héll…");
        assert_eq!(ellipsize_with("Halo", 5.0, measure10), "");
        assert_eq!(ellipsize_with("Halo", 0.0, measure10), "");
        assert_eq!(ellipsize_with("Halo", -10.0, measure10), "");
    }
}
