use crate::theme::*;
use crate::ui::{extract_urls, MediaHubTab};
use chrono::{Local, TimeZone};
use eframe::egui;
use std::collections::HashMap;
use std::path::Path;
use wahadesk_core::Message;

pub enum MediaHubAction {
    None,
    OpenLocalFile(String),
    OpenUrl(String),
}

/// Screens 14, 15, 16: Media Hub Modal
/// - Backdrop Scrim: rgba(11, 12, 12, 0.72)
/// - Dialog: 1152 x 812 (clamped cleanly to viewport), bg #161717, radius 18px
/// - Modal Header: 72px, Segmented Tab Bar (#202222) with [Media | Dokumen | Tautan]
/// - 1px divider #2A2E2E
/// - Tab 1: Media Grid (images/videos/stickers)
/// - Tab 2: Dokumen Table (40px header #1A1C1C: Dokumen | Keterangan | Dikirim oleh, 56px rows #1B1E1E alt)
/// - Tab 3: Tautan Table (40px header #1A1C1C: Tautan | Pesan | Dikirim oleh, 64px rows #1B1E1E alt)
pub fn render_media_hub_modal(
    ctx: &egui::Context,
    open: &mut bool,
    active_tab: &mut MediaHubTab,
    chat_title: &str,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
) -> MediaHubAction {
    if !*open {
        return MediaHubAction::None;
    }

    let mut action = MediaHubAction::None;
    let screen = ctx.screen_rect();
    let dialog_w = MEDIA_HUB_W.min(screen.width() - 48.0).max(640.0);
    let dialog_h = MEDIA_HUB_H.min(screen.height() - 48.0).max(460.0);
    let dialog_rect =
        egui::Rect::from_center_size(screen.center(), egui::vec2(dialog_w, dialog_h));

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
        return MediaHubAction::None;
    }

    egui::Area::new(egui::Id::new("figcraft_media_hub_modal"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            // Dark scrim rgba(11,12,12,0.72)
            ui.painter().rect_filled(screen, 0.0, BG_SCRIM);

            // Click outside closes modal
            let bg_resp = ui.interact(
                screen,
                egui::Id::new("figcraft_media_hub_scrim"),
                egui::Sense::click(),
            );
            if bg_resp.clicked() {
                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                    if !dialog_rect.contains(pos) {
                        *open = false;
                    }
                }
            }

            // Dialog box (1152 x 812, radius 18px)
            ui.scope_builder(egui::UiBuilder::new().max_rect(dialog_rect), |ui| {
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .corner_radius(egui::CornerRadius::same(MEDIA_HUB_RADIUS as u8))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_MODAL))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 40,
                        spread: 0,
                        color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 180),
                    })
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(dialog_w, dialog_h));

                        // 72px Modal Header
                        egui::Frame::new()
                            .fill(BG_SURFACE)
                            .inner_margin(egui::Margin::symmetric(24, 15))
                            .show(ui, |ui| {
                                ui.set_width(dialog_w - 48.0);
                                ui.set_min_height(42.0);
                                ui.horizontal(|ui| {
                                    // Left: Title Group
                                    ui.vertical(|ui| {
                                        let heading = match *active_tab {
                                            MediaHubTab::Media => "Media",
                                            MediaHubTab::Documents => "Dokumen",
                                            MediaHubTab::Links => "Tautan",
                                        };
                                        ui.label(
                                            egui::RichText::new(heading)
                                                .strong()
                                                .size(17.0)
                                                .color(TEXT_BRIGHT),
                                        );
                                        ui.label(
                                            egui::RichText::new(chat_title)
                                                .size(12.0)
                                                .color(TEXT_SECONDARY),
                                        );
                                    });

                                    // Center: Segmented Tab Bar (269x42, bg #202222)
                                    let spacer = ((dialog_w - 48.0) - 520.0).max(20.0) * 0.5;
                                    ui.add_space(spacer);
                                    egui::Frame::new()
                                        .fill(BG_ELEVATED)
                                        .corner_radius(egui::CornerRadius::same(21))
                                        .inner_margin(egui::Margin::same(4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                for (tab, label) in [
                                                    (MediaHubTab::Media, "Media"),
                                                    (MediaHubTab::Documents, "Dokumen"),
                                                    (MediaHubTab::Links, "Tautan"),
                                                ] {
                                                    let sel = *active_tab == tab;
                                                    let btn = ui.add(
                                                        egui::Button::new(
                                                            egui::RichText::new(label)
                                                                .size(13.0)
                                                                .color(if sel {
                                                                    ACTIVE_PILL_TEXT
                                                                } else {
                                                                    TEXT_SECONDARY
                                                                }),
                                                        )
                                                        .fill(if sel {
                                                            ACTIVE_PILL_BG
                                                        } else {
                                                            egui::Color32::TRANSPARENT
                                                        })
                                                        .corner_radius(egui::CornerRadius::same(17))
                                                        .min_size(egui::vec2(82.0, 32.0)),
                                                    );
                                                    if btn.clicked() {
                                                        *active_tab = tab;
                                                    }
                                                }
                                            });
                                        });

                                    // Right: Close button
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("×")
                                                            .size(22.0)
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(BG_ELEVATED)
                                                    .corner_radius(egui::CornerRadius::same(18))
                                                    .min_size(egui::vec2(36.0, 36.0)),
                                                )
                                                .clicked()
                                            {
                                                *open = false;
                                            }
                                        },
                                    );
                                });
                            });

                        // 1px Header Divider (#2A2E2E)
                        let (div, _) = ui.allocate_exact_size(
                            egui::vec2(dialog_w, 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(div, 0.0, BORDER_MODAL);

                        // Body
                        let body_h = (dialog_h - 74.0).max(200.0);
                        match *active_tab {
                            MediaHubTab::Media => {
                                action = render_media_tab(
                                    ui,
                                    dialog_w,
                                    body_h,
                                    messages,
                                    media_textures,
                                );
                            }
                            MediaHubTab::Documents => {
                                action = render_documents_tab(ui, dialog_w, body_h, messages);
                            }
                            MediaHubTab::Links => {
                                action = render_links_tab(ui, dialog_w, body_h, messages);
                            }
                        }
                    });
            });
        });

    action
}

fn render_media_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let items: Vec<&Message> = messages
        .iter()
        .rev()
        .filter(|m| {
            m.media_ref.is_some() && matches!(m.msg_type.as_str(), "image" | "video" | "gif" | "sticker")
        })
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("figcraft_media_hub_media_grid")
        .max_height(body_h)
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::same(24))
                .show(ui, |ui| {
                    if items.is_empty() {
                        ui.add_space(120.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("Belum ada foto atau video di obrolan ini")
                                    .size(15.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        return;
                    }

                    let cols = ((dialog_w - 48.0) / 220.0).floor().max(2.0) as usize;
                    let cell_w = ((dialog_w - 48.0) - (cols as f32 - 1.0) * 14.0) / cols as f32;
                    let cell_h = 200.0;

                    for chunk in items.chunks(cols) {
                        ui.horizontal(|ui| {
                            for m in chunk {
                                let (r, resp) = ui.allocate_exact_size(
                                    egui::vec2(cell_w, cell_h),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(r, 12.0, BG_INPUT);
                                if let Some(tex) = media_textures.get(&m.message_id) {
                                    ui.painter().image(
                                        tex.id(),
                                        r,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        if matches!(m.msg_type.as_str(), "video" | "gif") {
                                            "🎬 Video"
                                        } else {
                                            "🖼 Foto"
                                        },
                                        egui::FontId::proportional(14.0),
                                        TEXT_SECONDARY,
                                    );
                                }
                                if resp.clicked() {
                                    if let Some(path) = m.media_ref.as_ref() {
                                        action = MediaHubAction::OpenLocalFile(path.clone());
                                    }
                                }
                                ui.add_space(14.0);
                            }
                        });
                        ui.add_space(14.0);
                    }
                });
        });

    action
}

fn render_documents_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    messages: &[Message],
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let docs: Vec<&Message> = messages
        .iter()
        .rev()
        .filter(|m| {
            m.media_ref.is_some() && m.msg_type == "document"
        })
        .collect();

    // 40px Table Header Row (#1A1C1C)
    egui::Frame::new()
        .fill(BG_TABLE_HEADER)
        .inner_margin(egui::Margin::symmetric(24, 10))
        .show(ui, |ui| {
            ui.set_width(dialog_w - 48.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2((dialog_w - 48.0) * 0.44, 20.0), |ui| {
                    ui.label(egui::RichText::new("Dokumen").size(12.5).color(TEXT_SECONDARY));
                });
                ui.allocate_ui(egui::vec2((dialog_w - 48.0) * 0.28, 20.0), |ui| {
                    ui.label(
                        egui::RichText::new("Keterangan")
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.label(
                    egui::RichText::new("Dikirim oleh")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            });
        });

    let (d, _) = ui.allocate_exact_size(egui::vec2(dialog_w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(d, 0.0, BORDER_MODAL);

    egui::ScrollArea::vertical()
        .id_salt("figcraft_media_hub_docs")
        .max_height((body_h - 42.0).max(160.0))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if docs.is_empty() {
                ui.add_space(120.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Belum ada dokumen di obrolan ini")
                            .size(15.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                return;
            }

            let row_w = dialog_w - 48.0;
            for (idx, m) in docs.iter().enumerate() {
                let bg = if idx % 2 == 0 {
                    BG_TABLE_ROW_ALT
                } else {
                    BG_SURFACE
                };
                let fname = m
                    .media_ref
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("Dokumen");
                let ts_str = Local
                    .timestamp_opt(m.timestamp, 0)
                    .single()
                    .map(|dt| dt.format("%d/%m/%Y %H:%M").to_string())
                    .unwrap_or_default();

                let resp = egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(24, 10))
                    .show(ui, |ui| {
                        ui.set_width(row_w);
                        ui.set_min_height(36.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(row_w * 0.44, 36.0), |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("📄")
                                            .size(18.0)
                                            .color(ACCENT_GREEN),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(fname)
                                            .strong()
                                            .size(13.5)
                                            .color(TEXT_PRIMARY),
                                    );
                                });
                            });
                            ui.allocate_ui(egui::vec2(row_w * 0.28, 36.0), |ui| {
                                ui.label(
                                    egui::RichText::new(
                                        m.msg_type.as_str(),
                                    )
                                    .size(12.5)
                                    .color(TEXT_SECONDARY),
                                );
                            });
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        m.sender_name.as_deref().unwrap_or("Anda"),
                                    )
                                    .size(13.0)
                                    .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    egui::RichText::new(ts_str)
                                        .size(11.5)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click());

                if resp.clicked() {
                    if let Some(p) = m.media_ref.as_ref() {
                        action = MediaHubAction::OpenLocalFile(p.clone());
                    }
                }
            }
        });

    action
}

fn render_links_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    messages: &[Message],
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let mut rows: Vec<(String, &Message)> = Vec::new();
    for m in messages.iter().rev() {
        for url in extract_urls(&m.body) {
            rows.push((url, m));
        }
    }

    // 40px Table Header Row (#1A1C1C)
    egui::Frame::new()
        .fill(BG_TABLE_HEADER)
        .inner_margin(egui::Margin::symmetric(24, 10))
        .show(ui, |ui| {
            ui.set_width(dialog_w - 48.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2((dialog_w - 48.0) * 0.42, 20.0), |ui| {
                    ui.label(egui::RichText::new("Tautan").size(12.5).color(TEXT_SECONDARY));
                });
                ui.allocate_ui(egui::vec2((dialog_w - 48.0) * 0.30, 20.0), |ui| {
                    ui.label(egui::RichText::new("Pesan").size(12.5).color(TEXT_SECONDARY));
                });
                ui.label(
                    egui::RichText::new("Dikirim oleh")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            });
        });

    let (d, _) = ui.allocate_exact_size(egui::vec2(dialog_w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(d, 0.0, BORDER_MODAL);

    egui::ScrollArea::vertical()
        .id_salt("figcraft_media_hub_links")
        .max_height((body_h - 42.0).max(160.0))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.add_space(120.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Belum ada tautan di obrolan ini")
                            .size(15.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                return;
            }

            let row_w = dialog_w - 48.0;
            for (idx, (url, m)) in rows.iter().enumerate() {
                let bg = if idx % 2 == 0 {
                    BG_TABLE_ROW_ALT
                } else {
                    BG_SURFACE
                };
                let ts_str = Local
                    .timestamp_opt(m.timestamp, 0)
                    .single()
                    .map(|dt| dt.format("%d/%m/%Y %H:%M").to_string())
                    .unwrap_or_default();

                let resp = egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(24, 12))
                    .show(ui, |ui| {
                        ui.set_width(row_w);
                        ui.set_min_height(40.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui(egui::vec2(row_w * 0.42, 40.0), |ui| {
                                ui.label(
                                    egui::RichText::new(url)
                                        .size(13.0)
                                        .color(ACCENT_BLUE),
                                );
                            });
                            ui.allocate_ui(egui::vec2(row_w * 0.30, 40.0), |ui| {
                                let preview: String = m.body.chars().take(64).collect();
                                ui.label(
                                    egui::RichText::new(preview)
                                        .size(12.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        m.sender_name.as_deref().unwrap_or("Anda"),
                                    )
                                    .size(13.0)
                                    .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    egui::RichText::new(ts_str)
                                        .size(11.5)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click());

                if resp.clicked() {
                    action = MediaHubAction::OpenUrl(url.clone());
                }
            }
        });

    action
}
