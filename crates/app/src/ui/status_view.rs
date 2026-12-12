use crate::theme::*;
use crate::ui::icons::{inline_icon, paint_icon, Icon};
use crate::ui::StatusItem;
use eframe::egui;
use std::collections::HashMap;

/// Screen 8: Col 2 — Status List Drawer (412px, bg #161717)
/// Returns Some(index) if user clicked a status to open Screen 9 (Status Viewer).
pub enum StatusSidebarAction {
    None,
    OpenStatus(usize),
    Refresh,
}

pub fn render_status_sidebar(
    ui: &mut egui::Ui,
    statuses: &[StatusItem],
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    my_name: &str,
) -> StatusSidebarAction {
    let mut action = StatusSidebarAction::None;

    // 64px Status Header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(36.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Status")
                        .strong()
                        .size(21.0)
                        .color(TEXT_BRIGHT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("↻").size(17.0).color(ICON_MUTED),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Segarkan pembaruan status asli")
                        .clicked()
                    {
                        action = StatusSidebarAction::Refresh;
                    }
                });
            });
        });

    egui::ScrollArea::vertical()
        .id_salt("figcraft_status_list")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // Row - Status saya (74px)
            let (my_r, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 74.0), egui::Sense::hover());
            let av_center = egui::pos2(my_r.left() + 44.0, my_r.center().y);
            ui.painter()
                .circle_filled(av_center, 24.0, egui::Color32::from_rgb(0x2A, 0x4B, 0x5C));
            let initial = my_name
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .to_string();
            ui.painter().text(
                av_center,
                egui::Align2::CENTER_CENTER,
                initial,
                egui::FontId::proportional(17.0),
                TEXT_BRIGHT,
            );
            // Small green "+" badge
            let plus_pos = egui::pos2(av_center.x + 17.0, av_center.y + 17.0);
            ui.painter().circle_filled(plus_pos, 9.0, ACCENT_GREEN);
            ui.painter().text(
                plus_pos,
                egui::Align2::CENTER_CENTER,
                "+",
                egui::FontId::proportional(12.0),
                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
            );
            ui.painter().text(
                egui::pos2(my_r.left() + 82.0, my_r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                "Status saya",
                egui::FontId::proportional(15.5),
                TEXT_PRIMARY,
            );
            ui.painter().text(
                egui::pos2(my_r.left() + 82.0, my_r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                "Klik untuk menambahkan pembaruan status",
                egui::FontId::proportional(12.5),
                TEXT_SECONDARY,
            );

            // 8px Section Divider (#1D1F1F)
            let (d1, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
            ui.painter().rect_filled(d1, 0.0, BG_NAV_RAIL);

            // Section TERBARU (#00A884)
            let (sec1, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
            ui.painter().text(
                egui::pos2(sec1.left() + 20.0, sec1.center().y),
                egui::Align2::LEFT_CENTER,
                "TERBARU",
                egui::FontId::proportional(12.5),
                ACCENT_TEAL,
            );

            if statuses.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Belum ada pembaruan status dari kontak Anda")
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Status WhatsApp baru akan muncul otomatis di sini.")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                });
            } else {
                for (idx, st) in statuses.iter().enumerate().filter(|(_, s)| !s.viewed) {
                    if status_row(ui, st, avatar_textures.get(&st.sender_jid), true) {
                        action = StatusSidebarAction::OpenStatus(idx);
                    }
                }

                // Section TELAH DILIHAT (#8696A0)
                let (sec2, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Sense::hover(),
                );
                ui.painter().text(
                    egui::pos2(sec2.left() + 20.0, sec2.center().y),
                    egui::Align2::LEFT_CENTER,
                    "TELAH DILIHAT",
                    egui::FontId::proportional(12.5),
                    TEXT_SECONDARY,
                );

                for (idx, st) in statuses.iter().enumerate().filter(|(_, s)| s.viewed) {
                    if status_row(ui, st, avatar_textures.get(&st.sender_jid), false) {
                        action = StatusSidebarAction::OpenStatus(idx);
                    }
                }
            }
        });

    action
}

fn status_row(
    ui: &mut egui::Ui,
    st: &StatusItem,
    avatar: Option<&egui::TextureHandle>,
    is_new: bool,
) -> bool {
    let (r, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 68.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            r,
            0.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        );
    }
    let center = egui::pos2(r.left() + 44.0, r.center().y);
    let ring_color = if is_new { ACCENT_GREEN } else { TEXT_SECONDARY };
    ui.painter()
        .circle_stroke(center, 24.0, egui::Stroke::new(2.2_f32, ring_color));
    if let Some(tex) = avatar {
        let av_rect = egui::Rect::from_center_size(center, egui::vec2(41.0, 41.0));
        ui.painter().image(
            tex.id(),
            av_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        ui.painter().circle_filled(center, 20.5, st.accent);
        let initials: String = st
            .name
            .split_whitespace()
            .take(2)
            .filter_map(|w| w.chars().next())
            .collect::<String>()
            .to_uppercase();
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            initials,
            egui::FontId::proportional(13.5),
            TEXT_BRIGHT,
        );
    }

    ui.painter().text(
        egui::pos2(r.left() + 82.0, r.center().y - 10.0),
        egui::Align2::LEFT_CENTER,
        &st.name,
        egui::FontId::proportional(15.0),
        TEXT_PRIMARY,
    );
    ui.painter().text(
        egui::pos2(r.left() + 82.0, r.center().y + 11.0),
        egui::Align2::LEFT_CENTER,
        &st.timestamp_label,
        egui::FontId::proportional(12.5),
        TEXT_SECONDARY,
    );
    resp.clicked()
}

/// Screen 8: Col 3 — Bagikan Status Empty Panel (964px, bg #161717)
pub fn render_status_empty_panel(ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
                    paint_icon(
                        ui,
                        Icon::Status,
                        egui::Rect::from_center_size(r.center(), egui::vec2(56.0, 56.0)),
                        ICON_MUTED,
                    );
                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new("Bagikan pembaruan status")
                            .size(26.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "Bagikan foto, video, dan teks yang akan hilang setelah 24 jam.\nKlik salah satu status di sebelah kiri untuk melihatnya.",
                        )
                        .size(13.5)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        inline_icon(ui, Icon::Lock, 12.0, TEXT_SECONDARY);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(
                                "Pembaruan status Anda terenkripsi secara end-to-end",
                            )
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                        );
                    });
                });
            });
        });
}

pub enum StatusViewerAction {
    None,
    OpenMedia {
        status_id: String,
    },
    SendReply {
        sender_jid: String,
        sender_name: String,
        text: String,
    },
}

/// Screen 9: Status Viewer Fullscreen Overlay (1440x900, bg #0B0C0C)
/// Renders REAL WhatsApp Status photo/video media, caption, and live WhatsApp reply bar.
pub fn render_status_viewer_overlay(
    ctx: &egui::Context,
    statuses: &mut [StatusItem],
    active_idx: &mut Option<usize>,
    media_textures: &HashMap<String, egui::TextureHandle>,
    reply_draft: &mut String,
) -> StatusViewerAction {
    let Some(idx) = *active_idx else {
        return StatusViewerAction::None;
    };
    if idx >= statuses.len() {
        *active_idx = None;
        return StatusViewerAction::None;
    }
    statuses[idx].viewed = true;

    let mut action = StatusViewerAction::None;
    let screen = ctx.screen_rect();

    egui::Area::new(egui::Id::new("figcraft_status_viewer_overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let painter = ui.painter();
            painter.rect_filled(screen, 0.0, BG_STATUS_VIEWER);

            // Top-left Back Button (40x40, #1E2020)
            let back_rect = egui::Rect::from_min_size(
                egui::pos2(screen.left() + 24.0, screen.top() + 24.0),
                egui::vec2(40.0, 40.0),
            );
            let back_resp = ui.interact(
                back_rect,
                egui::Id::new("status_viewer_back"),
                egui::Sense::click(),
            );
            painter.circle_filled(back_rect.center(), 20.0, BG_STATUS_BTN);
            painter.text(
                back_rect.center(),
                egui::Align2::CENTER_CENTER,
                "←",
                egui::FontId::proportional(20.0),
                TEXT_PRIMARY,
            );
            if back_resp.clicked() {
                *active_idx = None;
            }

            // Top-right Close Button (40x40, #1E2020)
            let close_rect = egui::Rect::from_min_size(
                egui::pos2(screen.right() - 64.0, screen.top() + 24.0),
                egui::vec2(40.0, 40.0),
            );
            let close_resp = ui.interact(
                close_rect,
                egui::Id::new("status_viewer_close"),
                egui::Sense::click(),
            );
            painter.circle_filled(close_rect.center(), 20.0, BG_STATUS_BTN);
            painter.text(
                close_rect.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                egui::FontId::proportional(22.0),
                TEXT_PRIMARY,
            );
            if close_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                *active_idx = None;
            }

            // Right Next Status Button (48x48, #1E2020)
            if idx + 1 < statuses.len() {
                let next_rect = egui::Rect::from_center_size(
                    egui::pos2(screen.right() - 48.0, screen.center().y),
                    egui::vec2(48.0, 48.0),
                );
                let next_resp = ui.interact(
                    next_rect,
                    egui::Id::new("status_viewer_next"),
                    egui::Sense::click(),
                );
                painter.circle_filled(next_rect.center(), 24.0, BG_STATUS_BTN);
                painter.text(
                    next_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "›",
                    egui::FontId::proportional(26.0),
                    TEXT_PRIMARY,
                );
                if next_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                    *active_idx = Some(idx + 1);
                }
            }

            // Left Prev Status Button
            if idx > 0 {
                let prev_rect = egui::Rect::from_center_size(
                    egui::pos2(screen.left() + 48.0, screen.center().y),
                    egui::vec2(48.0, 48.0),
                );
                let prev_resp = ui.interact(
                    prev_rect,
                    egui::Id::new("status_viewer_prev"),
                    egui::Sense::click(),
                );
                painter.circle_filled(prev_rect.center(), 24.0, BG_STATUS_BTN);
                painter.text(
                    prev_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "‹",
                    egui::FontId::proportional(26.0),
                    TEXT_PRIMARY,
                );
                if prev_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                    *active_idx = Some(idx - 1);
                }
            }

            // Centered Status Stage Container (460 x min(840, h-40), #141617)
            let stage_w = 460.0_f32.min(screen.width() - 160.0);
            let stage_h = 840.0_f32.min(screen.height() - 40.0);
            let stage_rect =
                egui::Rect::from_center_size(screen.center(), egui::vec2(stage_w, stage_h));

            let st = &statuses[idx];
            ui.scope_builder(egui::UiBuilder::new().max_rect(stage_rect), |ui| {
                egui::Frame::new()
                    .fill(BG_STATUS_STAGE)
                    .corner_radius(egui::CornerRadius::same(16))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(stage_w - 32.0, stage_h - 32.0));

                        // Progress segment bar
                        let (bar_r, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 3.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(bar_r, 1.5, ACCENT_GREEN);
                        ui.add_space(12.0);

                        // Sender header
                        ui.horizontal(|ui| {
                            let (av, _) = ui
                                .allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
                            ui.painter().circle_filled(av.center(), 19.0, st.accent);
                            ui.painter().text(
                                av.center(),
                                egui::Align2::CENTER_CENTER,
                                st.name
                                    .chars()
                                    .next()
                                    .unwrap_or('S')
                                    .to_uppercase()
                                    .to_string(),
                                egui::FontId::proportional(15.0),
                                TEXT_BRIGHT,
                            );
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&st.name)
                                        .strong()
                                        .size(15.0)
                                        .color(TEXT_BRIGHT),
                                );
                                ui.label(
                                    egui::RichText::new(&st.timestamp_label)
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        });

                        // Center stage content (real photo/video media + caption)
                        let mid_h = (stage_h - 190.0).max(160.0);
                        let is_media = matches!(st.msg_type.as_str(), "image" | "video" | "gif");
                        let is_video = matches!(st.msg_type.as_str(), "video" | "gif");
                        let avail_w = ui.available_width();

                        ui.allocate_ui_with_layout(
                            egui::vec2(avail_w, mid_h),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.add_space(12.0);
                                if let Some(tex) = media_textures.get(&st.id) {
                                    let tex_sz = tex.size_vec2();
                                    let max_w = (avail_w - 16.0).max(160.0);
                                    let max_h = (mid_h - 110.0).max(160.0);
                                    let scale = (max_w / tex_sz.x.max(1.0))
                                        .min(max_h / tex_sz.y.max(1.0))
                                        .min(1.5);
                                    let disp = egui::vec2(tex_sz.x * scale, tex_sz.y * scale);
                                    let img_resp = ui.add(
                                        egui::Image::new((tex.id(), disp))
                                            .corner_radius(egui::CornerRadius::same(12))
                                            .sense(egui::Sense::click()),
                                    );
                                    if img_resp
                                        .on_hover_text("Klik untuk membuka media penuh")
                                        .clicked()
                                    {
                                        action = StatusViewerAction::OpenMedia {
                                            status_id: st.id.clone(),
                                        };
                                    }
                                    if is_video {
                                        ui.add_space(10.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("▶ Putar Video Status")
                                                        .strong()
                                                        .size(13.0)
                                                        .color(egui::Color32::from_rgb(
                                                            0x0A, 0x0A, 0x0A,
                                                        )),
                                                )
                                                .fill(ACCENT_GREEN)
                                                .corner_radius(egui::CornerRadius::same(18))
                                                .min_size(egui::vec2(170.0, 34.0)),
                                            )
                                            .clicked()
                                        {
                                            action = StatusViewerAction::OpenMedia {
                                                status_id: st.id.clone(),
                                            };
                                        }
                                    }
                                    let clean_cap = st
                                        .caption
                                        .trim_start_matches("[Gambar]")
                                        .trim_start_matches("[Video]")
                                        .trim_start_matches("[GIF]")
                                        .trim();
                                    if !clean_cap.is_empty() {
                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new(clean_cap)
                                                .size(15.0)
                                                .color(TEXT_BRIGHT),
                                        );
                                    }
                                } else if is_media {
                                    ui.add_space(80.0);
                                    ui.spinner();
                                    ui.add_space(12.0);
                                    ui.label(
                                        egui::RichText::new(if is_video {
                                            "Memuat video status..."
                                        } else {
                                            "Memuat foto status..."
                                        })
                                        .size(14.0)
                                        .color(TEXT_SECONDARY),
                                    );
                                    ui.add_space(12.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(if is_video {
                                                    "Unduh & Putar Video"
                                                } else {
                                                    "Unduh & Buka Foto"
                                                })
                                                .strong()
                                                .size(13.0)
                                                .color(egui::Color32::from_rgb(0x0A, 0x0A, 0x0A)),
                                            )
                                            .fill(ACCENT_GREEN)
                                            .corner_radius(egui::CornerRadius::same(18))
                                            .min_size(egui::vec2(180.0, 36.0)),
                                        )
                                        .clicked()
                                    {
                                        action = StatusViewerAction::OpenMedia {
                                            status_id: st.id.clone(),
                                        };
                                    }
                                    if !st.caption.is_empty() {
                                        ui.add_space(12.0);
                                        ui.label(
                                            egui::RichText::new(&st.caption)
                                                .size(14.5)
                                                .color(TEXT_PRIMARY),
                                        );
                                    }
                                } else {
                                    ui.add_space(60.0);
                                    egui::Frame::new()
                                        .fill(st.accent)
                                        .corner_radius(egui::CornerRadius::same(14))
                                        .inner_margin(egui::Margin::same(28))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(&st.caption)
                                                    .size(22.0)
                                                    .color(TEXT_BRIGHT),
                                            );
                                        });
                                }
                            },
                        );

                        // Bottom reply input (sends real WhatsApp message!)
                        ui.horizontal(|ui| {
                            let resp = ui.add_sized(
                                [ui.available_width() - 78.0, 38.0],
                                egui::TextEdit::singleline(reply_draft)
                                    .hint_text("Balas status...")
                                    .margin(egui::Margin::symmetric(12, 8)),
                            );
                            let send = ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Kirim")
                                            .strong()
                                            .size(12.5)
                                            .color(egui::Color32::from_rgb(0x0A, 0x0A, 0x0A)),
                                    )
                                    .fill(ACCENT_GREEN)
                                    .corner_radius(egui::CornerRadius::same(18))
                                    .min_size(egui::vec2(66.0, 36.0)),
                                )
                                .clicked()
                                || (resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            if send && !reply_draft.trim().is_empty() {
                                action = StatusViewerAction::SendReply {
                                    sender_jid: st.sender_jid.clone(),
                                    sender_name: st.name.clone(),
                                    text: reply_draft.trim().to_string(),
                                };
                                reply_draft.clear();
                            }
                        });
                    });
            });
        });

    action
}
