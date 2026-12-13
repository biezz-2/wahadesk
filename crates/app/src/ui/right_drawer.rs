use crate::theme::*;
use crate::ui::avatar::{draw_circle_avatar, paint_squircle_avatar};
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::{
    month_name_id, popover_outside_click_closes, CalendarPickerState, MediaHubTab, RightDrawerMode,
};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use wahadesk_core::{Chat, GroupMetadata, Message};

pub enum RightDrawerAction {
    None,
    Close,
    OpenSearch,
    OpenMediaHub(MediaHubTab),
    OpenCommunity(String),
    JumpToMessage(String),
    /// "Kirim pesan" ke kontak/anggota: buka (atau buat) DM orang ini.
    OpenDirectChat {
        jid: String,
        name: String,
    },
    /// "Kirim pesan" pada info grup yang sedang terbuka: tutup drawer,
    /// fokus composer grup ini.
    FocusComposer,
    GroupAdmin(Vec<crate::ui::groups_admin::GroupAdminAction>),
    BlockContact { jid: String, name: String, blocked: bool },
}

#[derive(Default)]
pub struct GroupInfoUiState {
    pub desc_expanded: bool,
    pub member_search_open: bool,
    pub member_search_query: String,
    pub show_all_members: bool,
}

/// Col 4 — Right Drawer (412 x 900, bg #161717)
/// Supports:
/// - Screen 04: Info Grup / Info Kontak 1:1 (F5-01..F5-04)
/// - Screen 10 & 11: Cari Pesan + Kalender Popover (F6-04..F6-06)
#[allow(clippy::too_many_arguments)]
pub fn render_right_drawer(
    ctx: &egui::Context,
    mode: RightDrawerMode,
    animated_width: f32,
    full_width: f32,
    overlay: bool,
    chat: Option<&Chat>,
    group_meta: Option<&GroupMetadata>,
    my_jid: Option<&str>,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    info_state: &mut GroupInfoUiState,
    admin_state: &mut crate::ui::groups_admin::GroupAdminUiState,
    contacts: &[(String, String)],
    invite_link: Option<&str>,
    contact_blocked: bool,
    caps: &wahadesk_core::EngineCapabilities,
    drawer_search_query: &mut String,
    calendar: &mut CalendarPickerState,
    focus_search: &mut bool,
) -> RightDrawerAction {
    // Animasi keluar: pemanggil mengecilkan `animated_width` selama
    // DUR_DRAWER_EXIT setelah mode menjadi None; mode terakhir disimpan
    // di data sementara agar isi drawer tetap tergambar selama slide
    // keluar (sebelumnya drawer hilang seketika saat ditutup).
    let last_mode_id = egui::Id::new("wahadesk_right_drawer_last_mode");
    let mode = if mode != RightDrawerMode::None {
        ctx.data_mut(|d| d.insert_temp(last_mode_id, mode));
        mode
    } else if animated_width > 4.0 {
        match ctx.data_mut(|d| d.get_temp::<RightDrawerMode>(last_mode_id)) {
            Some(m) if m != RightDrawerMode::None => m,
            _ => return RightDrawerAction::None,
        }
    } else {
        return RightDrawerAction::None;
    };

    let mut action = RightDrawerAction::None;

    // Isi drawer sama untuk mode kolom (>=1200, menggeser kanvas) dan
    // mode overlay (<1200, melayang di atas percakapan dengan scrim;
    // kanvas tidak terjepit sampai belasan piksel).
    let mut body = |ui: &mut egui::Ui| {
        let rect = ui.max_rect();
        ui.painter().line_segment(
            [rect.left_top(), rect.left_bottom()],
            egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        // Isi dirender pada lebar tetap full_width yang menempel
        // di tepi kanan dan di-clip ke panel yang sedang menganimasi,
        // jadi teks/baris tidak reflow selama slide masuk/keluar
        // (sebelumnya lebar isi mengikuti animated_width).
        let content_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - full_width, rect.top()),
            egui::vec2(full_width, rect.height()),
        );
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        content_ui.set_clip_rect(rect);
        // Selama slide, bagian isi yang masih ter-clip tidak boleh
        // menangkap klik di atas percakapan.
        if animated_width < full_width - 1.0 {
            content_ui.disable();
        }
        let ui = &mut content_ui;

        match mode {
            RightDrawerMode::GroupInfo => {
                action = render_group_info_drawer(
                    ui,
                    chat,
                    group_meta,
                    my_jid,
                    messages,
                    media_textures,
                    avatar_textures,
                    info_state,
                    admin_state,
                    contacts,
                    invite_link,
                    contact_blocked,
                    caps,
                );
            }
            RightDrawerMode::SearchMessages => {
                action = render_search_messages_drawer(
                    ctx,
                    ui,
                    chat,
                    messages,
                    drawer_search_query,
                    calendar,
                    focus_search,
                );
            }
            RightDrawerMode::None => {}
        }
    };

    if overlay {
        let screen = ctx.screen_rect();
        // Scrim: klik di luar drawer menutupnya. Hanya menangkap klik
        // saat drawer terbuka penuh agar slide tidak memblokir kanvas.
        let ratio = (animated_width / full_width.max(1.0)).clamp(0.0, 1.0);
        let scrim_w = (screen.width() - animated_width).max(0.0);
        let scrim_resp = egui::Area::new(egui::Id::new("figcraft_right_drawer_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let sense = if animated_width >= full_width - 1.0 {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                };
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(scrim_w, screen.height()), sense);
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    egui::Color32::from_black_alpha((90.0 * ratio) as u8),
                );
                resp
            })
            .inner;
        egui::Area::new(egui::Id::new("figcraft_right_drawer_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.right() - animated_width, screen.top()))
            .show(ctx, |ui| {
                ui.set_width(animated_width.max(1.0));
                ui.set_height(screen.height());
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .shadow(egui::epaint::Shadow {
                        offset: [-4, 0],
                        blur: 16,
                        spread: 0,
                        color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                    })
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_width(animated_width.max(1.0));
                        ui.set_height(screen.height());
                        body(ui);
                    });
            });
        if scrim_resp.clicked() {
            action = RightDrawerAction::Close;
        }
    } else {
        egui::SidePanel::right("figcraft_right_drawer")
            .resizable(false)
            .exact_width(animated_width.max(1.0))
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| body(ui));
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn render_group_info_drawer(
    ui: &mut egui::Ui,
    chat: Option<&Chat>,
    group_meta: Option<&GroupMetadata>,
    my_jid: Option<&str>,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    info_state: &mut GroupInfoUiState,
    admin_state: &mut crate::ui::groups_admin::GroupAdminUiState,
    contacts: &[(String, String)],
    invite_link: Option<&str>,
    contact_blocked: bool,
    caps: &wahadesk_core::EngineCapabilities,
) -> RightDrawerAction {
    let mut action = RightDrawerAction::None;
    let is_group = chat
        .map(|c| c.chat_id.ends_with("@g.us") || c.chat_id.ends_with("@newsletter"))
        .unwrap_or(false);
    let title = group_meta
        .filter(|g| !g.name.is_empty())
        .map(|g| g.name.as_str())
        .or_else(|| chat.map(|c| c.name.as_str()))
        .unwrap_or("Info obrolan");
    let chat_id = chat.map(|c| c.chat_id.as_str()).unwrap_or("");

    // 64px Drawer Header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(18, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(40.0);
            ui.horizontal(|ui| {
                if icon_button(
                    ui,
                    Icon::Close,
                    16.0,
                    egui::vec2(32.0, 32.0),
                    TEXT_PRIMARY,
                    BG_HOVER_SUBTLE,
                    "Tutup info",
                )
                .clicked()
                {
                    action = RightDrawerAction::Close;
                }
                ui.add_space(10.0);
                ui.label(rich_semibold(
                    if is_group { "Info grup" } else { "Info kontak" },
                    16.0,
                    TEXT_BRIGHT,
                ));
            });
        });

    let (hdiv, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(hdiv, 0.0, BORDER_SUBTLE);

    egui::ScrollArea::vertical()
        .id_salt(("figcraft_group_info", chat_id))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // F5-01: Profile section: 104px avatar, 22px Bold name, subtitle, 60x44 Cari pill
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 22))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        draw_circle_avatar(ui, 104.0, title, avatar_textures.get(chat_id), None);
                        ui.add_space(14.0);
                        ui.label(rich_bold(title, 22.0, TEXT_BRIGHT));
                        ui.add_space(4.0);

                        let member_count = group_meta
                            .map(|g| g.participant_count.max(g.members.len()))
                            .filter(|&n| n > 0)
                            .or_else(|| {
                                chat.map(|c| c.participant_count.max(0) as usize)
                                    .filter(|&n| n > 0)
                            })
                            .unwrap_or(0);
                        let sub = if is_group {
                            if let Some(comm_name) =
                                group_meta.and_then(|g| g.community_name.as_deref())
                            {
                                format!("Grup di {comm_name} · {member_count} anggota")
                            } else if member_count > 0 {
                                format!("Grup · {member_count} anggota")
                            } else {
                                format!("Grup · {} pesan tersinkron", messages.len())
                            }
                        } else {
                            wahadesk_core::format_phone_from_jid(chat_id)
                                .unwrap_or_else(|| wahadesk_core::display_label_for_jid(chat_id))
                        };
                        ui.label(rich_regular(sub, 13.0, TEXT_SECONDARY));
                        ui.add_space(16.0);

                        // Pill aksi: Kirim pesan (kontak/grup) + Cari.
                        let is_channel = chat_id.ends_with("@newsletter");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if !is_channel {
                                let (msg_r, msg_resp) = ui.allocate_exact_size(
                                    egui::vec2(96.0, 48.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    msg_r,
                                    12.0,
                                    if msg_resp.hovered() {
                                        BG_HOVER_SUBTLE
                                    } else {
                                        BG_ELEVATED
                                    },
                                );
                                ui.painter().rect_stroke(
                                    msg_r,
                                    12.0,
                                    egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
                                    egui::StrokeKind::Inside,
                                );
                                paint_icon(
                                    ui,
                                    Icon::Chat,
                                    egui::Rect::from_center_size(
                                        egui::pos2(msg_r.center().x, msg_r.top() + 16.0),
                                        egui::vec2(16.0, 16.0),
                                    ),
                                    ACCENT_GREEN,
                                );
                                ui.painter().text(
                                    egui::pos2(msg_r.center().x, msg_r.bottom() - 12.0),
                                    egui::Align2::CENTER_CENTER,
                                    "Kirim pesan",
                                    font_medium(11.5),
                                    TEXT_PRIMARY,
                                );
                                if msg_resp.on_hover_text("Kirim pesan").clicked() {
                                    action = if is_group {
                                        RightDrawerAction::FocusComposer
                                    } else {
                                        RightDrawerAction::OpenDirectChat {
                                            jid: chat_id.to_string(),
                                            name: title.to_string(),
                                        }
                                    };
                                }
                            }
                            // F5-01: 60x44 Cari pill button
                            let (pill_r, pill_resp) = ui
                                .allocate_exact_size(egui::vec2(64.0, 48.0), egui::Sense::click());
                            ui.painter().rect_filled(
                                pill_r,
                                12.0,
                                if pill_resp.hovered() {
                                    BG_HOVER_SUBTLE
                                } else {
                                    BG_ELEVATED
                                },
                            );
                            ui.painter().rect_stroke(
                                pill_r,
                                12.0,
                                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
                                egui::StrokeKind::Inside,
                            );
                            paint_icon(
                                ui,
                                Icon::Search,
                                egui::Rect::from_center_size(
                                    egui::pos2(pill_r.center().x, pill_r.top() + 16.0),
                                    egui::vec2(16.0, 16.0),
                                ),
                                ACCENT_GREEN,
                            );
                            ui.painter().text(
                                egui::pos2(pill_r.center().x, pill_r.bottom() - 12.0),
                                egui::Align2::CENTER_CENTER,
                                "Cari",
                                font_medium(11.5),
                                TEXT_PRIMARY,
                            );
                            if pill_resp.clicked() {
                                action = RightDrawerAction::OpenSearch;
                            }
                        });
                    });
                });

            section_divider_8px(ui);

            // F5-02: Community Card (44x44 squircle #092642) & Expandable Description
            if is_group {
                let comm_jid = group_meta
                    .and_then(|g| g.community_jid.as_deref())
                    .or_else(|| chat.and_then(|c| c.community_jid.as_deref()));
                let comm_name = group_meta
                    .and_then(|g| g.community_name.as_deref())
                    .unwrap_or("Komunitas induk");

                if let Some(cjid) = comm_jid {
                    let (cr, cresp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 68.0),
                        egui::Sense::click(),
                    );
                    if cresp.hovered() {
                        ui.painter().rect_filled(cr, 0.0, BG_HOVER_SUBTLE);
                    }
                    let inner = cr.shrink2(egui::vec2(20.0, 12.0));
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let (sq, _) = ui
                                .allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                            if let Some(tex) = avatar_textures.get(cjid) {
                                paint_squircle_avatar(ui, sq, 10.0, comm_name, Some(tex));
                            } else {
                                ui.painter().rect_filled(
                                    sq,
                                    10.0,
                                    egui::Color32::from_rgb(0x09, 0x26, 0x42),
                                );
                                paint_icon(
                                    ui,
                                    Icon::Communities,
                                    egui::Rect::from_center_size(
                                        sq.center(),
                                        egui::vec2(22.0, 22.0),
                                    ),
                                    egui::Color32::from_rgb(0x53, 0xA6, 0xFD),
                                );
                            }
                            ui.vertical(|ui| {
                                ui.label(rich_medium(comm_name, 14.5, TEXT_PRIMARY));
                                ui.label(rich_regular("Lihat komunitas", 12.0, TEXT_SECONDARY));
                            });
                        });
                    });
                    if cresp.clicked() {
                        action = RightDrawerAction::OpenCommunity(cjid.to_string());
                    }
                    let (d, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(d, 0.0, BORDER_DIVIDER_SOFT);
                }
            }

            // Description with "Baca selengkapnya / Sembunyikan" #21C063
            let raw_desc = group_meta
                .map(|g| g.description.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| chat.and_then(|c| c.description.as_deref()))
                .unwrap_or(if is_group {
                    "Belum ada deskripsi grup."
                } else {
                    "Enkripsi end-to-end aktif untuk obrolan ini."
                });
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(rich_regular(
                        if is_group { "Deskripsi grup" } else { "Info" },
                        12.5,
                        TEXT_SECONDARY,
                    ));
                    ui.add_space(6.0);
                    let char_len = raw_desc.chars().count();
                    if char_len > 110 && !info_state.desc_expanded {
                        let snippet: String = raw_desc.chars().take(108).collect();
                        ui.label(rich_regular(format!("{snippet}…"), 13.5, TEXT_PRIMARY));
                        if ui
                            .add(
                                egui::Button::new(rich_medium(
                                    "Baca selengkapnya",
                                    13.0,
                                    ACCENT_GREEN,
                                ))
                                .frame(false),
                            )
                            .clicked()
                        {
                            info_state.desc_expanded = true;
                        }
                    } else {
                        ui.label(rich_regular(raw_desc, 13.5, TEXT_PRIMARY));
                        if char_len > 110
                            && ui
                                .add(
                                    egui::Button::new(rich_medium(
                                        "Sembunyikan",
                                        13.0,
                                        ACCENT_GREEN,
                                    ))
                                    .frame(false),
                                )
                                .clicked()
                        {
                            info_state.desc_expanded = false;
                        }
                    }
                });

            section_divider_8px(ui);

            // F5-03: Media, tautan, dan dokumen: total + 4 thumbnails 88x76 (r=8, gap 6) -> Media Hub chat ini
            let media_msgs: Vec<&Message> = messages
                .iter()
                .filter(|m| matches!(m.msg_type.as_str(), "image" | "sticker" | "video" | "gif"))
                .collect();
            let doc_count = messages.iter().filter(|m| m.msg_type == "document").count();
            let link_count = messages
                .iter()
                .filter(|m| !crate::ui::extract_urls(&m.body).is_empty())
                .count();
            let total_media_count = media_msgs.len() + doc_count + link_count;

            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(rich_regular(
                            "Media, tautan, dan dokumen",
                            13.5,
                            TEXT_SECONDARY,
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(rich_medium(
                                        format!("{total_media_count}  ›"),
                                        13.5,
                                        TEXT_SECONDARY,
                                    ))
                                    .frame(false),
                                )
                                .clicked()
                            {
                                action = RightDrawerAction::OpenMediaHub(MediaHubTab::Media);
                            }
                        });
                    });
                    ui.add_space(10.0);

                    if media_msgs.is_empty() {
                        if ui
                            .add(
                                egui::Button::new(rich_medium(
                                    "Buka Media Hub obrolan ini",
                                    12.5,
                                    ACCENT_GREEN,
                                ))
                                .fill(BG_INPUT)
                                .corner_radius(egui::CornerRadius::same(10)),
                            )
                            .clicked()
                        {
                            action = RightDrawerAction::OpenMediaHub(MediaHubTab::Media);
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for m in media_msgs.iter().rev().take(4) {
                                let (thumb_r, resp) = ui.allocate_exact_size(
                                    egui::vec2(88.0, 76.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(thumb_r, 8.0, BG_MEDIA_CARD);
                                if let Some(tex) = media_textures.get(&m.message_id) {
                                    ui.painter().image(
                                        tex.id(),
                                        thumb_r,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    paint_icon(
                                        ui,
                                        Icon::Media,
                                        egui::Rect::from_center_size(
                                            thumb_r.center(),
                                            egui::vec2(22.0, 22.0),
                                        ),
                                        ICON_MUTED,
                                    );
                                }
                                if resp.clicked() {
                                    action = RightDrawerAction::OpenMediaHub(MediaHubTab::Media);
                                }
                            }
                        });
                    }
                    // Pintu langsung tab Dokumen/Tautan di Media Hub.
                    ui.add_space(10.0);
                    for (label, count, tab, icon) in [
                        ("Dokumen", doc_count, MediaHubTab::Documents, Icon::Document),
                        ("Tautan", link_count, MediaHubTab::Links, Icon::Link),
                    ] {
                        let (row_r, row_resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 40.0),
                            egui::Sense::click(),
                        );
                        if row_resp.hovered() {
                            ui.painter().rect_filled(row_r, 8.0, BG_HOVER_SUBTLE);
                        }
                        paint_icon(
                            ui,
                            icon,
                            egui::Rect::from_center_size(
                                egui::pos2(row_r.left() + 18.0, row_r.center().y),
                                egui::vec2(20.0, 20.0),
                            ),
                            ICON_MUTED,
                        );
                        ui.painter().text(
                            egui::pos2(row_r.left() + 42.0, row_r.center().y),
                            egui::Align2::LEFT_CENTER,
                            label,
                            font_regular(14.0),
                            TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            egui::pos2(row_r.right() - 8.0, row_r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("{count}"),
                            font_regular(13.0),
                            TEXT_SECONDARY,
                        );
                        if row_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action = RightDrawerAction::OpenMediaHub(tab);
                        }
                    }
                });

            // F5-04: Group Members Section (1:1 contact info omits this entire section!)
            if is_group {
                section_divider_8px(ui);

                // Assemble real member list from engine GroupMetadata (fallback to observed senders if metadata hasn't arrived yet)
                let mut members = group_meta.map(|g| g.members.clone()).unwrap_or_default();
                if members.is_empty() {
                    let mut seen = HashSet::new();
                    for m in messages.iter().rev() {
                        // Hanya pengirim dengan JID pengguna nyata; nama
                        // tampilan tidak pernah dijadikan alamat anggota.
                        let Some(jid) = m
                            .sender_jid
                            .as_deref()
                            .and_then(crate::worker::canonical_user_jid)
                        else {
                            continue;
                        };
                        if seen.insert(jid.clone()) {
                            members.push(wahadesk_core::GroupMember {
                                jid,
                                name: m
                                    .sender_name
                                    .clone()
                                    .filter(|n| !n.trim().is_empty())
                                    .or_else(|| m.sender_phone.clone())
                                    .unwrap_or_else(|| "Anggota grup".to_string()),
                                phone: m.sender_phone.clone().unwrap_or_default(),
                                is_admin: false,
                                is_super_admin: false,
                                error: 0,
                            });
                        }
                    }
                }

                // Sort: "Anda" first, then admins, then alphabetical
                members.sort_by(|a, b| {
                    let a_me = my_jid.map(|mj| a.jid == mj).unwrap_or(false) || a.name == "Anda";
                    let b_me = my_jid.map(|mj| b.jid == mj).unwrap_or(false) || b.name == "Anda";
                    b_me.cmp(&a_me)
                        .then_with(|| b.is_admin.cmp(&a.is_admin))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                let total_members = group_meta
                    .map(|g| g.participant_count.max(members.len()))
                    .unwrap_or(members.len());

                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(20, 14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(rich_medium(
                                format!("{total_members} anggota"),
                                13.5,
                                TEXT_SECONDARY,
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(
                                        ui,
                                        Icon::Search,
                                        15.0,
                                        egui::vec2(28.0, 28.0),
                                        if info_state.member_search_open {
                                            ACCENT_GREEN
                                        } else {
                                            ICON_MUTED
                                        },
                                        BG_HOVER_SUBTLE,
                                        "Cari anggota grup",
                                    )
                                    .clicked()
                                    {
                                        info_state.member_search_open =
                                            !info_state.member_search_open;
                                        if !info_state.member_search_open {
                                            info_state.member_search_query.clear();
                                        }
                                    }
                                },
                            );
                        });

                        if info_state.member_search_open {
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(BG_INPUT)
                                .corner_radius(egui::CornerRadius::same(16))
                                .inner_margin(egui::Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        inline_icon(ui, Icon::Search, 13.0, ICON_MUTED);
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut info_state.member_search_query,
                                            )
                                            .frame(false)
                                            .hint_text("Cari anggota...")
                                            .desired_width(ui.available_width() - 24.0),
                                        );
                                    });
                                });
                        }

                        ui.add_space(10.0);
                        let mq = info_state.member_search_query.trim().to_ascii_lowercase();
                        let filtered: Vec<&wahadesk_core::GroupMember> = members
                            .iter()
                            .filter(|m| {
                                mq.is_empty()
                                    || m.name.to_ascii_lowercase().contains(&mq)
                                    || m.phone.to_ascii_lowercase().contains(&mq)
                            })
                            .collect();

                        let cap = if info_state.show_all_members || !mq.is_empty() {
                            filtered.len()
                        } else {
                            6.min(filtered.len())
                        };

                        for member in filtered.iter().take(cap) {
                            let is_me = my_jid.map(|mj| member.jid == mj).unwrap_or(false)
                                || member.name == "Anda";
                            let ring = if is_me {
                                Some((2.0_f32, BORDER_AVATAR_RING))
                            } else {
                                None
                            };
                            ui.horizontal(|ui| {
                                draw_circle_avatar(
                                    ui,
                                    40.0,
                                    &member.name,
                                    avatar_textures.get(&member.jid),
                                    ring,
                                );
                                ui.add_space(10.0);
                                let can_dm = !is_me && crate::worker::is_user_jid(&member.jid);
                                ui.vertical(|ui| {
                                    let w = ui.available_width() - if can_dm { 104.0 } else { 0.0 };
                                    ui.set_width(w.max(80.0));
                                    ui.horizontal(|ui| {
                                        ui.label(rich_medium(
                                            if is_me { "Anda" } else { &member.name },
                                            14.5,
                                            TEXT_PRIMARY,
                                        ));
                                        if member.is_admin {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    egui::Frame::new()
                                                        .fill(ACTIVE_PILL_BG)
                                                        .corner_radius(egui::CornerRadius::same(4))
                                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                                        .show(ui, |ui| {
                                                            ui.label(rich_medium(
                                                                "Admin Grup",
                                                                10.5,
                                                                ACTIVE_PILL_TEXT,
                                                            ));
                                                        });
                                                },
                                            );
                                        }
                                    });
                                    let sub_txt = if is_me {
                                        "Tambah tag anggota"
                                    } else if !member.phone.is_empty() {
                                        &member.phone
                                    } else {
                                        "Anggota grup"
                                    };
                                    ui.label(rich_regular(sub_txt, 12.0, TEXT_SECONDARY));
                                });
                                if !is_me && crate::worker::is_user_jid(&member.jid) {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(rich_medium(
                                                        "Kirim pesan",
                                                        12.0,
                                                        ACCENT_GREEN,
                                                    ))
                                                    .frame(false),
                                                )
                                                .on_hover_text(format!(
                                                    "Kirim pesan ke {}",
                                                    member.name
                                                ))
                                                .clicked()
                                            {
                                                action = RightDrawerAction::OpenDirectChat {
                                                    jid: member.jid.clone(),
                                                    name: member.name.clone(),
                                                };
                                            }
                                        },
                                    );
                                }
                            });
                            ui.add_space(10.0);
                        }

                        if !info_state.show_all_members && filtered.len() > 6 && mq.is_empty() {
                            let rest = filtered.len() - 6;
                            if ui
                                .add(
                                    egui::Button::new(rich_medium(
                                        format!("Lihat semua ({rest} lainnya)"),
                                        13.0,
                                        ACCENT_GREEN,
                                    ))
                                    .frame(false),
                                )
                                .clicked()
                            {
                                info_state.show_all_members = true;
                            }
                        } else if info_state.show_all_members
                            && filtered.len() > 6
                            && ui
                                .add(
                                    egui::Button::new(rich_medium(
                                        "Tampilkan lebih sedikit",
                                        13.0,
                                        TEXT_SECONDARY,
                                    ))
                                    .frame(false),
                                )
                                .clicked()
                        {
                            info_state.show_all_members = false;
                        }
                    });
            }
            // Admin grup / blokir-laporkan (engine groups_admin.go)
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 8))
                .show(ui, |ui| {
                    if is_group && !chat_id.ends_with("@newsletter") {
                        if let Some(meta) = group_meta {
                            let acts = crate::ui::groups_admin::render_group_admin_section(
                                ui, meta, admin_state, contacts, invite_link, caps,
                            );
                            if !acts.is_empty() {
                                action = RightDrawerAction::GroupAdmin(acts);
                            }
                        } else {
                            ui.label(rich_regular(
                                "Pengaturan grup tersedia setelah info grup dimuat.",
                                12.5,
                                TEXT_SECONDARY,
                            ));
                        }
                    } else if !is_group {
                        if crate::ui::groups_admin::render_contact_block_section(
                            ui,
                            contact_blocked,
                            caps,
                        ) {
                            action = RightDrawerAction::BlockContact {
                                jid: chat_id.to_string(),
                                name: title.to_string(),
                                blocked: !contact_blocked,
                            };
                        }
                    }
                });
        });

    action
}

fn render_search_messages_drawer(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    chat: Option<&Chat>,
    messages: &[Message],
    query: &mut String,
    calendar: &mut CalendarPickerState,
    focus_search: &mut bool,
) -> RightDrawerAction {
    let mut action = RightDrawerAction::None;
    let chat_name = chat.map(|c| c.name.as_str()).unwrap_or("obrolan ini");

    // 64px Search Drawer Header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(18, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(40.0);
            ui.horizontal(|ui| {
                if icon_button(
                    ui,
                    Icon::Close,
                    16.0,
                    egui::vec2(32.0, 32.0),
                    TEXT_PRIMARY,
                    BG_HOVER_SUBTLE,
                    "Tutup pencarian",
                )
                .clicked()
                {
                    calendar.open = false;
                    action = RightDrawerAction::Close;
                }
                ui.add_space(10.0);
                ui.label(rich_semibold("Cari pesan", 16.0, TEXT_BRIGHT));
            });
        });

    let (hdiv, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(hdiv, 0.0, BORDER_SUBTLE);

    // F6-04: Search Bar Row (Calendar icon + 336x38 #242626 pill with Icon::Search & clear ×)
    let mut cal_btn_pos = egui::pos2(0.0, 0.0);
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (cal_rect, cal_btn) =
                    ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::click());
                ui.painter().rect_filled(
                    cal_rect,
                    19.0,
                    if calendar.open {
                        ACTIVE_PILL_BG
                    } else {
                        BG_INPUT
                    },
                );
                paint_icon(
                    ui,
                    Icon::Calendar,
                    egui::Rect::from_center_size(cal_rect.center(), egui::vec2(18.0, 18.0)),
                    if calendar.open || calendar.selected_date.is_some() {
                        ACCENT_GREEN
                    } else {
                        ICON_MUTED
                    },
                );
                cal_btn_pos = cal_btn.rect.left_bottom();
                if cal_btn.on_hover_text("Cari berdasarkan tanggal").clicked() {
                    calendar.open = !calendar.open;
                    if calendar.open {
                        calendar.opened_at = ctx.input(|i| i.time);
                    }
                }

                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(BG_INPUT)
                    .corner_radius(egui::CornerRadius::same(19))
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width()).max(180.0));
                        ui.set_min_height(24.0);
                        ui.horizontal(|ui| {
                            inline_icon(ui, Icon::Search, 14.0, ICON_MUTED);
                            let clear_pad = if query.is_empty() { 4.0 } else { 24.0 };
                            let search_resp = ui.add(
                                egui::TextEdit::singleline(query)
                                    .id_salt("drawer_search_input")
                                    .frame(false)
                                    .font(font_regular(13.5))
                                    .hint_text("Cari...")
                                    .desired_width((ui.available_width() - clear_pad).max(80.0)),
                            );
                            if *focus_search {
                                search_resp.request_focus();
                                *focus_search = false;
                            }
                            if !query.is_empty()
                                && icon_button(
                                    ui,
                                    Icon::Close,
                                    12.0,
                                    egui::vec2(20.0, 20.0),
                                    ICON_MUTED,
                                    BG_HOVER_SUBTLE,
                                    "Bersihkan kata kunci",
                                )
                                .clicked()
                            {
                                query.clear();
                            }
                        });
                    });
            });

            if let Some((sel_year, sel_month, day)) = calendar.selected_date {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(ACTIVE_PILL_BG)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(rich_medium(
                                format!(
                                    "Tanggal: {} {} {}",
                                    day,
                                    month_name_id(sel_month),
                                    sel_year
                                ),
                                12.0,
                                ACTIVE_PILL_TEXT,
                            ));
                        });
                    if icon_button(
                        ui,
                        Icon::Close,
                        12.0,
                        egui::vec2(22.0, 22.0),
                        TEXT_SECONDARY,
                        BG_HOVER_SUBTLE,
                        "Reset tanggal",
                    )
                    .clicked()
                    {
                        calendar.selected_date = None;
                    }
                });
            }
        });

    // F6-05: Calendar Popover (316x284, 5-6 weeks, prev-month #54656F, next-month #3B4A54, dates-with-messages #E9EDEF, selected 30px #00A884)
    if calendar.open {
        let dates_with_msgs: HashSet<NaiveDate> = messages
            .iter()
            .filter_map(|m| {
                Local
                    .timestamp_opt(m.timestamp, 0)
                    .single()
                    .map(|dt| dt.date_naive())
            })
            .collect();
        render_calendar_popover(ctx, calendar, cal_btn_pos, &dates_with_msgs);
    }

    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.add(
            egui::Label::new(rich_regular(
                format!(
                    "Cakupan: {} pesan yang sudah dimuat di obrolan ini. Gulir ke atas di percakapan untuk memuat riwayat lebih lama agar ikut dicari.",
                    messages.len()
                ),
                11.5,
                TEXT_SECONDARY,
            ))
            .wrap(),
        );
    });
    ui.add_space(6.0);

    let q = query.trim().to_lowercase();
    let target_date = calendar
        .selected_date
        .and_then(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d));

    let matches: Vec<&Message> = messages
        .iter()
        .rev()
        .filter(|m| {
            let text_ok = q.is_empty()
                || m.body.to_lowercase().contains(&q)
                || m.sender_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q);
            let date_ok = if let Some(td) = target_date {
                Local
                    .timestamp_opt(m.timestamp, 0)
                    .single()
                    .map(|dt| dt.date_naive() == td)
                    .unwrap_or(false)
            } else {
                true
            };
            text_ok && date_ok
        })
        .take(80)
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("figcraft_search_results")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if q.is_empty() && target_date.is_none() {
                ui.add_space(72.0);
                ui.vertical_centered(|ui| {
                    ui.label(rich_regular(
                        format!("Cari pesan di {chat_name}."),
                        13.5,
                        TEXT_SECONDARY,
                    ));
                });
            } else if matches.is_empty() {
                ui.add_space(72.0);
                ui.vertical_centered(|ui| {
                    ui.label(rich_regular(
                        "Tidak ada pesan yang cocok",
                        13.5,
                        TEXT_SECONDARY,
                    ));
                });
            } else {
                for m in matches {
                    let row = egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(18, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let ts_str = Local
                                .timestamp_opt(m.timestamp, 0)
                                .single()
                                .map(|dt| dt.format("%d/%m/%Y %H:%M").to_string())
                                .unwrap_or_default();
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    m.sender_name.as_deref().unwrap_or("Pesan"),
                                    12.5,
                                    ACCENT_GREEN,
                                ));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(rich_regular(ts_str, 11.0, TEXT_SECONDARY));
                                    },
                                );
                            });
                            ui.label(rich_regular(&m.body, 13.0, TEXT_PRIMARY));
                        })
                        .response
                        .interact(egui::Sense::click());
                    if row.hovered() {
                        ui.painter().rect_filled(row.rect, 0.0, BG_HOVER_SUBTLE);
                    }
                    if row.clicked() {
                        action = RightDrawerAction::JumpToMessage(m.message_id.clone());
                    }
                    let (d, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(d, 0.0, BORDER_DIVIDER_SOFT);
                }
            }
        });

    action
}

fn render_calendar_popover(
    ctx: &egui::Context,
    cal: &mut CalendarPickerState,
    anchor: egui::Pos2,
    dates_with_msgs: &HashSet<NaiveDate>,
) {
    let screen = ctx.screen_rect();
    let x = anchor.x.min(screen.right() - 328.0).max(80.0);
    let y = anchor.y + 8.0;

    egui::Area::new(egui::Id::new("figcraft_calendar_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x, y))
        .show(ctx, |ui| {
            let pop_resp = egui::Frame::new()
                .fill(BG_POPOVER)
                .corner_radius(egui::CornerRadius::same(14))
                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 160),
                })
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(284.0);

                    ui.horizontal(|ui| {
                        if icon_button(
                            ui,
                            Icon::ChevronLeft,
                            16.0,
                            egui::vec2(28.0, 28.0),
                            TEXT_PRIMARY,
                            BG_HOVER_SUBTLE,
                            "Bulan sebelumnya",
                        )
                        .clicked()
                        {
                            if cal.month == 1 {
                                cal.month = 12;
                                cal.year -= 1;
                            } else {
                                cal.month -= 1;
                            }
                        }
                        ui.with_layout(
                            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                ui.label(rich_semibold(
                                    format!("{} {}", month_name_id(cal.month), cal.year),
                                    14.5,
                                    TEXT_BRIGHT,
                                ));
                            },
                        );
                        if icon_button(
                            ui,
                            Icon::ChevronRight,
                            16.0,
                            egui::vec2(28.0, 28.0),
                            TEXT_PRIMARY,
                            BG_HOVER_SUBTLE,
                            "Bulan berikutnya",
                        )
                        .clicked()
                        {
                            if cal.month == 12 {
                                cal.month = 1;
                                cal.year += 1;
                            } else {
                                cal.month += 1;
                            }
                        }
                    });

                    ui.add_space(10.0);

                    let days_hdr = ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"];
                    egui::Grid::new("figcraft_cal_grid")
                        .num_columns(7)
                        .spacing([4.0, 6.0])
                        .show(ui, |ui| {
                            for d in days_hdr {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(36.0, 22.0),
                                    egui::Layout::centered_and_justified(
                                        egui::Direction::LeftToRight,
                                    ),
                                    |ui| {
                                        ui.label(rich_medium(d, 11.5, TEXT_SECONDARY));
                                    },
                                );
                            }
                            ui.end_row();

                            let first = NaiveDate::from_ymd_opt(cal.year, cal.month, 1)
                                .unwrap_or_else(|| Local::now().date_naive());
                            let start_col = first.weekday().num_days_from_sunday() as i64;
                            let next_month_first = if cal.month == 12 {
                                NaiveDate::from_ymd_opt(cal.year + 1, 1, 1)
                            } else {
                                NaiveDate::from_ymd_opt(cal.year, cal.month + 1, 1)
                            }
                            .unwrap_or(first);
                            let days_in_month = (next_month_first - first).num_days().max(28);
                            let total_cells = if start_col + days_in_month > 35 {
                                42
                            } else {
                                35
                            };

                            for cell_idx in 0..total_cells {
                                let day_offset = cell_idx as i64 - start_col;
                                let date = first + chrono::Duration::days(day_offset);
                                let is_prev_month = day_offset < 0;
                                let is_next_month = day_offset >= days_in_month;
                                let is_curr_month = !is_prev_month && !is_next_month;
                                let is_sel = cal.selected_date
                                    == Some((date.year(), date.month(), date.day()));
                                let has_msg = dates_with_msgs.contains(&date);

                                let (r, resp) = ui.allocate_exact_size(
                                    egui::vec2(36.0, 32.0),
                                    egui::Sense::click(),
                                );
                                if is_sel {
                                    // F6-05: 30px circle #00A884
                                    ui.painter().circle_filled(r.center(), 15.0, ACCENT_TEAL);
                                } else if is_curr_month && resp.hovered() {
                                    ui.painter().circle_filled(r.center(), 15.0, BG_SELECTED);
                                }
                                let txt_color = if is_sel {
                                    egui::Color32::WHITE
                                } else if is_prev_month {
                                    egui::Color32::from_rgb(0x54, 0x65, 0x6F)
                                } else if is_next_month {
                                    TEXT_CAL_OVERFLOW
                                } else if has_msg {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                };
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    date.day().to_string(),
                                    if has_msg || is_sel {
                                        font_semibold(13.0)
                                    } else {
                                        font_regular(13.0)
                                    },
                                    txt_color,
                                );
                                if resp.clicked() {
                                    cal.selected_date =
                                        Some((date.year(), date.month(), date.day()));
                                    cal.year = date.year();
                                    cal.month = date.month();
                                    cal.open = false;
                                }
                                if (cell_idx + 1) % 7 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                });

            // F6-05: Close calendar popover on Esc or click outside
            // (guard: klik pembuka pada frame yang sama tidak menutup).
            if ui.input(|i| i.key_pressed(egui::Key::Escape))
                || popover_outside_click_closes(
                    cal.opened_at,
                    ui.input(|i| i.time),
                    ui.input(|i| i.pointer.any_click()),
                    pop_resp
                        .response
                        .rect
                        .contains(ui.input(|i| i.pointer.interact_pos().unwrap_or_default())),
                )
            {
                cal.open = false;
            }
        });
}

fn section_divider_8px(ui: &mut egui::Ui) {
    let (r, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, BG_NAV_RAIL);
}
