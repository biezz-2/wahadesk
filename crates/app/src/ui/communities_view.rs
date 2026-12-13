use eframe::egui;
use std::collections::HashMap;
use wahadesk_core::{Chat, CommunitySummary};

use crate::theme::*;
use crate::ui::avatar::{draw_circle_avatar, paint_squircle_avatar};
use crate::ui::helpers::truncate_preview;
use crate::ui::icons::{icon_button, paint_icon, Icon};

/// Nama grup untuk ditampilkan: nama dari GroupInfo/detail lebih dulu, lalu
/// nama chat bila bukan JID mentah, terakhir label generik. JID tidak pernah
/// ditampilkan sebagai nama.
fn display_group_name<'a>(
    detail_name: &'a str,
    chat: Option<&'a Chat>,
    fallback: &'a str,
) -> &'a str {
    if !detail_name.trim().is_empty() && !detail_name.ends_with("@g.us") {
        return detail_name;
    }
    if let Some(c) = chat {
        if !c.name.trim().is_empty() && c.name != c.chat_id && !c.name.ends_with("@g.us") {
            return &c.name;
        }
    }
    fallback
}

pub enum CommunitiesAction {
    None,
    BackToChats,
    SelectCommunity(Option<String>),
    OpenChat(String),
    Refresh,
    CreateCommunity,
    CreateGroupInCommunity(String),
}

/// F5-05 (Layar 06 — Komunitas): Full Column 2 drawer (`412px`) with list view and detail view:
/// - Header `←` name `⋮`
/// - `84px` hero (`48x48 #1D3B53` squircle)
/// - `82px` Pengumuman row (`44x44 #103529` squircle + `Icon::Megaphone` + unread badge)
/// - `"GRUP YANG ANDA IKUTI"`, admin-only `"+ Tambah grup"` (`40x40`), `395x72` subgroups
/// - `"Grup yang bisa Anda ikuti"` (join disabled + tooltip when engine lacks support)
#[allow(clippy::too_many_arguments)]
pub fn render_communities_sidebar(
    ctx: &egui::Context,
    communities: &[CommunitySummary],
    loading: bool,
    error: Option<&str>,
    chats: &[Chat],
    selected_community_jid: Option<&str>,
    selected_chat_id: Option<&str>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    is_community_admin: bool,
    can_join_subgroup: bool,
) -> CommunitiesAction {
    let mut action = CommunitiesAction::None;

    egui::SidePanel::left("wahadesk_communities_sidebar")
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

            let active_comm =
                selected_community_jid.and_then(|jid| communities.iter().find(|c| c.jid == jid));

            if let Some(comm) = active_comm {
                action = render_community_detail(
                    ui,
                    comm,
                    chats,
                    selected_chat_id,
                    avatar_textures,
                    is_community_admin,
                    can_join_subgroup,
                );
            } else {
                // Communities List Header (64px)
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
                                "Kembali ke Obrolan",
                            )
                            .clicked()
                            {
                                action = CommunitiesAction::BackToChats;
                            }
                            ui.add_space(6.0);
                            ui.label(rich_semibold("Komunitas", 18.0, TEXT_BRIGHT));
                            if ui.button("Komunitas baru").clicked() {
                                action = CommunitiesAction::CreateCommunity;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(
                                        ui,
                                        Icon::Refresh,
                                        16.0,
                                        egui::vec2(34.0, 34.0),
                                        ICON_MUTED,
                                        BG_HOVER_SUBTLE,
                                        "Muat ulang komunitas",
                                    )
                                    .clicked()
                                    {
                                        action = CommunitiesAction::Refresh;
                                    }
                                },
                            );
                        });
                    });

                let (div, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(div, 0.0, BORDER_SUBTLE);

                if communities.is_empty() && loading {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(rich_medium("Memuat komunitas\u{2026}", 15.0, TEXT_PRIMARY));
                        ui.add_space(6.0);
                        ui.label(rich_regular(
                            "Mengambil komunitas dan grupnya dari WhatsApp.",
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    });
                    return;
                }

                if communities.is_empty() {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        if let Some(err) = error {
                            ui.label(rich_medium("Komunitas gagal dimuat", 15.0, TEXT_PRIMARY));
                            ui.add_space(6.0);
                            ui.label(rich_regular(err, 12.5, TEXT_SECONDARY));
                            ui.add_space(12.0);
                            if ui.button("Coba lagi").clicked() {
                                action = CommunitiesAction::Refresh;
                            }
                            return;
                        }
                        ui.label(rich_medium("Belum ada komunitas", 15.0, TEXT_PRIMARY));
                        ui.add_space(6.0);
                        ui.label(rich_regular(
                            "Komunitas yang Anda ikuti akan tampil di sini.",
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    });
                    return;
                }

                if let Some(err) = error {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.label(rich_regular(
                                format!("Gagal memperbarui komunitas: {err}"),
                                12.5,
                                TEXT_SECONDARY,
                            ));
                            if ui.small_button("Coba lagi").clicked() {
                                action = CommunitiesAction::Refresh;
                            }
                        });
                } else if loading {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(rich_regular(
                                    "Memperbarui komunitas\u{2026}",
                                    12.5,
                                    TEXT_SECONDARY,
                                ));
                            });
                        });
                }

                egui::ScrollArea::vertical()
                    .id_salt("communities_list_scroll")
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        for comm in communities {
                            let (r, resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 74.0),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.painter().rect_filled(r, 0.0, BG_HOVER_SUBTLE);
                            }
                            let inner = r.shrink2(egui::vec2(16.0, 12.0));
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    let (sq, _) = ui.allocate_exact_size(
                                        egui::vec2(48.0, 48.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        sq,
                                        12.0,
                                        egui::Color32::from_rgb(0x1D, 0x3B, 0x53),
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Communities,
                                        egui::Rect::from_center_size(
                                            sq.center(),
                                            egui::vec2(24.0, 24.0),
                                        ),
                                        TEXT_BRIGHT,
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(rich_semibold(&comm.name, 15.0, TEXT_BRIGHT));
                                        let total_g = comm.joined_subgroups.len()
                                            + comm.joinable_subgroups.len();
                                        ui.label(rich_regular(
                                            if comm.error.is_some() {
                                                format!(
                                                    "{total_g} grup \u{00b7} sebagian gagal dimuat"
                                                )
                                            } else {
                                                format!("{total_g} grup")
                                            },
                                            12.5,
                                            TEXT_SECONDARY,
                                        ));
                                    });
                                });
                            });
                            ui.painter().line_segment(
                                [
                                    egui::pos2(r.left() + 76.0, r.bottom() - 0.5),
                                    egui::pos2(r.right(), r.bottom() - 0.5),
                                ],
                                egui::Stroke::new(1.0_f32, BORDER_DIVIDER_SOFT),
                            );
                            if resp.clicked() {
                                action = CommunitiesAction::SelectCommunity(Some(comm.jid.clone()));
                            }
                        }
                    });
            }
        });

    action
}

#[allow(clippy::too_many_arguments)]
fn render_community_detail(
    ui: &mut egui::Ui,
    comm: &CommunitySummary,
    chats: &[Chat],
    selected_chat_id: Option<&str>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    is_admin: bool,
    can_join_subgroup: bool,
) -> CommunitiesAction {
    let mut action = CommunitiesAction::None;

    // 64px Header: ← {name} ⋮
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(14, 12))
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
                    "Kembali ke daftar komunitas",
                )
                .clicked()
                {
                    action = CommunitiesAction::SelectCommunity(None);
                }
                ui.add_space(6.0);
                ui.label(rich_semibold(
                    truncate_preview(&comm.name, 22),
                    17.0,
                    TEXT_BRIGHT,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(
                        ui,
                        Icon::Refresh,
                        16.0,
                        egui::vec2(34.0, 34.0),
                        ICON_MUTED,
                        BG_HOVER_SUBTLE,
                        "Segarkan komunitas",
                    )
                    .clicked()
                    {
                        action = CommunitiesAction::Refresh;
                    }
                });
            });
        });

    let (div, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(div, 0.0, BORDER_SUBTLE);

    egui::ScrollArea::vertical()
        .id_salt(("community_detail_scroll", &comm.jid))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 84px Hero: 48x48 squircle #1D3B53 + Name + group count
            let (hero_r, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 84.0),
                egui::Sense::hover(),
            );
            let hero_inner = hero_r.shrink2(egui::vec2(18.0, 18.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(hero_inner), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let (sq, _) =
                        ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::hover());
                    if let Some(tex) = avatar_textures.get(&comm.jid) {
                        paint_squircle_avatar(ui, sq, 12.0, &comm.name, Some(tex));
                    } else {
                        ui.painter()
                            .rect_filled(sq, 12.0, egui::Color32::from_rgb(0x1D, 0x3B, 0x53));
                        paint_icon(
                            ui,
                            Icon::Communities,
                            egui::Rect::from_center_size(sq.center(), egui::vec2(24.0, 24.0)),
                            TEXT_BRIGHT,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.label(rich_semibold(&comm.name, 16.5, TEXT_BRIGHT));
                        let total = comm.joined_subgroups.len() + comm.joinable_subgroups.len();
                        ui.label(rich_regular(
                            format!("Komunitas · {total} grup"),
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    });
                });
            });

            if let Some(err) = &comm.error {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .show(ui, |ui| {
                        ui.label(rich_regular(err.as_str(), 12.5, TEXT_SECONDARY));
                        if ui.small_button("Coba lagi").clicked() {
                            action = CommunitiesAction::Refresh;
                        }
                    });
            }

            // 82px Pengumuman row (44x44 #103529 squircle, Icon::Megaphone, unread badge)
            if let Some(ref ann_jid) = comm.announcement_jid {
                let ann_chat = chats.iter().find(|c| &c.chat_id == ann_jid);
                let ann_unread = ann_chat.map(|c| c.unread_count).unwrap_or(0);
                let ann_prev = ann_chat
                    .and_then(|c| c.last_message_preview.as_deref())
                    .unwrap_or("Pengumuman resmi komunitas");

                let (ann_r, ann_resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 82.0),
                    egui::Sense::click(),
                );
                let ann_selected = selected_chat_id == Some(ann_jid.as_str());
                if ann_selected {
                    ui.painter().rect_filled(ann_r, 0.0, BG_SELECTED_OVERLAY);
                } else if ann_resp.hovered() {
                    ui.painter().rect_filled(ann_r, 0.0, BG_HOVER_SUBTLE);
                }
                let inner = ann_r.shrink2(egui::vec2(18.0, 14.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (ic_box, _) =
                            ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                        ui.painter().rect_filled(ic_box, 12.0, ACTIVE_PILL_BG);
                        paint_icon(
                            ui,
                            Icon::Megaphone,
                            egui::Rect::from_center_size(ic_box.center(), egui::vec2(20.0, 20.0)),
                            ACCENT_GREEN,
                        );
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let ann_title = display_group_name(
                                    comm.announcement_name.as_deref().unwrap_or(""),
                                    ann_chat,
                                    "Pengumuman",
                                );
                                ui.label(rich_semibold(
                                    truncate_preview(ann_title, 24),
                                    15.0,
                                    TEXT_PRIMARY,
                                ));
                                if ann_unread > 0 {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (br, _) = ui.allocate_exact_size(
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
                                                ann_unread.min(99).to_string(),
                                                font_bold(10.5),
                                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                            );
                                        },
                                    );
                                }
                            });
                            ui.label(rich_regular(
                                truncate_preview(ann_prev, 32),
                                13.0,
                                ICON_MUTED,
                            ));
                        });
                    });
                });
                if ann_resp.clicked() {
                    action = CommunitiesAction::OpenChat(ann_jid.clone());
                }
            }

            // 8px section divider
            let (sdiv, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
            ui.painter().rect_filled(sdiv, 0.0, BG_NAV_RAIL);

            // Section: GRUP YANG ANDA IKUTI
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    ui.label(rich_medium("GRUP YANG ANDA IKUTI", 11.5, TEXT_SECONDARY));
                });

            // Admin-only "+ Tambah grup" (40x40 circular icon)
            if is_admin {
                let (add_r, add_resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 58.0),
                    egui::Sense::click(),
                );
                let add_resp = add_resp
                    .on_hover_text("Buat grup baru di dalam komunitas ini");
                if add_resp.clicked() {
                    action = CommunitiesAction::CreateGroupInCommunity(comm.jid.clone());
                }
                let inner = add_r.shrink2(egui::vec2(18.0, 9.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (c_r, _) =
                            ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(c_r.center(), 20.0, ACTIVE_PILL_BG);
                        paint_icon(
                            ui,
                            Icon::Plus,
                            egui::Rect::from_center_size(c_r.center(), egui::vec2(18.0, 18.0)),
                            ACCENT_GREEN,
                        );
                        ui.label(rich_medium("Tambah grup", 14.5, TEXT_PRIMARY));
                    });
                });
            }

            // 395x72 Joined Subgroups. Nama dari detail GroupInfo agar
            // subgrup di luar jendela chat / belum punya percakapan tetap
            // tampil bernama, bukan JID mentah.
            let joined_rows: Vec<(String, String)> =
                if !comm.joined_subgroup_details.is_empty() {
                    comm.joined_subgroup_details
                        .iter()
                        .map(|d| (d.chat_id.clone(), d.name.clone()))
                        .collect()
                } else {
                    comm.joined_subgroups
                        .iter()
                        .map(|j| (j.clone(), String::new()))
                        .collect()
                };
            for (sub_jid_owned, detail_name) in &joined_rows {
                let sub_jid = sub_jid_owned;
                let sub_chat = chats.iter().find(|c| &c.chat_id == sub_jid);
                let sub_name = display_group_name(detail_name, sub_chat, "Grup komunitas");
                let sub_prev = sub_chat
                    .and_then(|c| c.last_message_preview.as_deref())
                    .unwrap_or("Ketuk untuk membuka obrolan grup");
                let sub_unread = sub_chat.map(|c| c.unread_count).unwrap_or(0);
                let is_sel = selected_chat_id == Some(sub_jid.as_str());

                let (r, resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 72.0),
                    egui::Sense::click(),
                );
                if is_sel {
                    ui.painter().rect_filled(r, 0.0, BG_SELECTED_OVERLAY);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 0.0, BG_HOVER_SUBTLE);
                }
                let inner = r.shrink2(egui::vec2(16.0, 12.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        draw_circle_avatar(ui, 44.0, sub_name, avatar_textures.get(sub_jid), None);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(rich_medium(
                                    truncate_preview(sub_name, 24),
                                    15.0,
                                    TEXT_PRIMARY,
                                ));
                                if sub_unread > 0 {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (br, _) = ui.allocate_exact_size(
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
                                                sub_unread.min(99).to_string(),
                                                font_bold(10.5),
                                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                            );
                                        },
                                    );
                                }
                            });
                            ui.label(rich_regular(
                                truncate_preview(sub_prev, 32),
                                13.0,
                                ICON_MUTED,
                            ));
                        });
                    });
                });
                if resp.clicked() {
                    action = CommunitiesAction::OpenChat(sub_jid.clone());
                }
            }

            // Section: Grup yang bisa Anda ikuti
            if !comm.joinable_subgroups.is_empty() {
                let (sdiv2, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 8.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(sdiv2, 0.0, BG_NAV_RAIL);

                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.label(rich_medium(
                            "Grup yang bisa Anda ikuti",
                            12.0,
                            TEXT_SECONDARY,
                        ));
                    });

                for g in &comm.joinable_subgroups {
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 68.0),
                        egui::Sense::hover(),
                    );
                    let inner = r.shrink2(egui::vec2(16.0, 12.0));
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let joinable_name =
                                display_group_name(&g.name, None, "Grup komunitas");
                            draw_circle_avatar(
                                ui,
                                42.0,
                                joinable_name,
                                avatar_textures.get(&g.chat_id),
                                None,
                            );
                            ui.vertical(|ui| {
                                ui.label(rich_medium(
                                    truncate_preview(joinable_name, 20),
                                    14.5,
                                    TEXT_PRIMARY,
                                ));
                                ui.label(rich_regular(
                                    if g.participant_count > 0 {
                                        format!("{} anggota", g.participant_count)
                                    } else if !g.description.trim().is_empty() {
                                        truncate_preview(&g.description, 36)
                                    } else {
                                        "Grup komunitas".to_string()
                                    },
                                    12.0,
                                    TEXT_SECONDARY,
                                ));
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let btn = ui
                                        .add_enabled(
                                            can_join_subgroup,
                                            egui::Button::new(rich_medium(
                                                "Gabung",
                                                12.0,
                                                if can_join_subgroup {
                                                    ACCENT_GREEN
                                                } else {
                                                    TEXT_DIM
                                                },
                                            ))
                                            .corner_radius(egui::CornerRadius::same(14)),
                                        )
                                        .on_disabled_hover_text(
                                            "Bergabung ke subgrup komunitas belum didukung di engine ini; gabung lewat ponsel Anda.",
                                        );
                                    if btn.clicked() {
                                        action = CommunitiesAction::OpenChat(g.chat_id.clone());
                                    }
                                },
                            );
                        });
                    });
                }
            }
        });

    action
}
