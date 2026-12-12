use crate::theme::*;
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::{month_name_id, CalendarPickerState, MediaHubTab, RightDrawerMode};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use eframe::egui;
use std::collections::HashMap;
use wahadesk_core::{Chat, Message};

pub enum RightDrawerAction {
    None,
    Close,
    OpenMediaHub(MediaHubTab),
}

/// Col 4 — Right Drawer (412 x 900, bg #161717)
/// Supports:
/// - Screen 5: Info Grup / Info Kontak
/// - Screen 10: Cari Pesan
/// - Screen 11: Cari Pesan + Kalender Popover (316x284, #232626)
#[allow(clippy::too_many_arguments)]
pub fn render_right_drawer(
    ctx: &egui::Context,
    mode: RightDrawerMode,
    chat: Option<&Chat>,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    drawer_search_query: &mut String,
    calendar: &mut CalendarPickerState,
) -> RightDrawerAction {
    if mode == RightDrawerMode::None {
        return RightDrawerAction::None;
    }

    let mut action = RightDrawerAction::None;

    egui::SidePanel::right("figcraft_right_drawer")
        .resizable(false)
        .exact_width(RIGHT_DRAWER_W)
        .frame(
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            // Left 1px subtle border
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [rect.left_top(), rect.left_bottom()],
                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
            );

            match mode {
                RightDrawerMode::GroupInfo => {
                    action = render_group_info_drawer(
                        ui,
                        chat,
                        messages,
                        media_textures,
                        avatar_textures,
                    );
                }
                RightDrawerMode::SearchMessages => {
                    action = render_search_messages_drawer(
                        ctx,
                        ui,
                        messages,
                        drawer_search_query,
                        calendar,
                    );
                }
                RightDrawerMode::None => {}
            }
        });

    action
}

fn render_group_info_drawer(
    ui: &mut egui::Ui,
    chat: Option<&Chat>,
    messages: &[Message],
    media_textures: &HashMap<String, egui::TextureHandle>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
) -> RightDrawerAction {
    let mut action = RightDrawerAction::None;
    let is_group = chat
        .map(|c| c.chat_id.ends_with("@g.us") || c.chat_id.ends_with("@newsletter"))
        .unwrap_or(false);
    let title = chat.map(|c| c.name.as_str()).unwrap_or("Info obrolan");
    let chat_id = chat.map(|c| c.chat_id.as_str()).unwrap_or("");

    // 64px Drawer Header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(40.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("×").size(22.0).color(TEXT_PRIMARY))
                            .frame(false),
                    )
                    .clicked()
                {
                    action = RightDrawerAction::Close;
                }
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(if is_group { "Info grup" } else { "Info kontak" })
                        .strong()
                        .size(16.0)
                        .color(TEXT_BRIGHT),
                );
            });
        });

    // Bottom border of header
    let (hdiv, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(hdiv, 0.0, BORDER_SUBTLE);

    egui::ScrollArea::vertical()
        .id_salt(("figcraft_group_info", chat_id))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // Group Profile Section (282px target)
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        let (av_r, _) =
                            ui.allocate_exact_size(egui::vec2(128.0, 128.0), egui::Sense::hover());
                        if let Some(tex) = avatar_textures.get(chat_id) {
                            ui.painter().image(
                                tex.id(),
                                av_r,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                        } else {
                            ui.painter()
                                .circle_filled(av_r.center(), 64.0, ACTIVE_PILL_BG);
                            let init: String = title
                                .split_whitespace()
                                .take(2)
                                .filter_map(|w| w.chars().next())
                                .collect::<String>()
                                .to_uppercase();
                            ui.painter().text(
                                av_r.center(),
                                egui::Align2::CENTER_CENTER,
                                init,
                                egui::FontId::proportional(38.0),
                                ACTIVE_PILL_TEXT,
                            );
                        }

                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new(title)
                                .strong()
                                .size(20.0)
                                .color(TEXT_BRIGHT),
                        );
                        ui.add_space(4.0);
                        let sub = if is_group {
                            format!("Grup • {} pesan tersinkron", messages.len())
                        } else {
                            chat_id.split('@').next().unwrap_or(chat_id).to_string()
                        };
                        ui.label(egui::RichText::new(sub).size(13.0).color(TEXT_SECONDARY));
                    });
                });

            section_divider_8px(ui);

            // Community & Description Section
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("Deskripsi")
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(if is_group {
                            "Obrolan grup tersinkron langsung melalui WahaDesk native engine."
                        } else {
                            "Enkripsi end-to-end aktif untuk obrolan pribadi ini."
                        })
                        .size(14.0)
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(chat_id)
                            .monospace()
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                    );
                });

            section_divider_8px(ui);

            // Media, Tautan, dan Dokumen Section (clickable to open Media Hub!)
            let media_msgs: Vec<&Message> = messages
                .iter()
                .filter(|m| {
                    m.media_ref.is_some()
                        && matches!(m.msg_type.as_str(), "image" | "sticker" | "video" | "gif")
                })
                .collect();
            let doc_count = messages
                .iter()
                .filter(|m| m.media_ref.is_some() && m.msg_type == "document")
                .count();
            let total_media_count = media_msgs.len() + doc_count;

            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Media, tautan, dan dokumen")
                                .size(13.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!("{total_media_count}  ›"))
                                            .size(13.5)
                                            .color(TEXT_SECONDARY),
                                    )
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
                                egui::Button::new(
                                    egui::RichText::new("Buka Media Hub (Media, Dokumen, Tautan)")
                                        .size(12.5)
                                        .color(ACCENT_GREEN),
                                )
                                .fill(BG_INPUT)
                                .corner_radius(egui::CornerRadius::same(10)),
                            )
                            .clicked()
                        {
                            action = RightDrawerAction::OpenMediaHub(MediaHubTab::Media);
                        }
                    } else {
                        ui.horizontal(|ui| {
                            for m in media_msgs.iter().rev().take(4) {
                                let (thumb_r, resp) = ui.allocate_exact_size(
                                    egui::vec2(84.0, 84.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(thumb_r, 8.0, BG_INPUT);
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
                                }
                                if resp.clicked() {
                                    action = RightDrawerAction::OpenMediaHub(MediaHubTab::Media);
                                }
                            }
                        });
                    }
                });

            section_divider_8px(ui);

            // Members Section (unique senders observed in messages)
            let mut members: Vec<String> = Vec::new();
            for m in messages.iter().rev() {
                if let Some(s) = m.sender_name.as_deref() {
                    if !s.is_empty() && !members.iter().any(|x| x == s) {
                        members.push(s.to_string());
                    }
                }
                if members.len() >= 16 {
                    break;
                }
            }
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(format!("{} anggota aktif", members.len()))
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(10.0);
                    for name in &members {
                        ui.horizontal(|ui| {
                            let (av, _) = ui
                                .allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                            ui.painter().circle_filled(av.center(), 17.0, BG_SELECTED);
                            ui.painter().text(
                                av.center(),
                                egui::Align2::CENTER_CENTER,
                                name.chars()
                                    .next()
                                    .unwrap_or('?')
                                    .to_uppercase()
                                    .to_string(),
                                egui::FontId::proportional(13.0),
                                TEXT_BRIGHT,
                            );
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(name).size(14.0).color(TEXT_PRIMARY));
                        });
                        ui.add_space(8.0);
                    }
                });
        });

    action
}

fn render_search_messages_drawer(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    messages: &[Message],
    query: &mut String,
    calendar: &mut CalendarPickerState,
) -> RightDrawerAction {
    let mut action = RightDrawerAction::None;

    // 64px Search Drawer Header
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(40.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("×").size(22.0).color(TEXT_PRIMARY))
                            .frame(false),
                    )
                    .clicked()
                {
                    calendar.open = false;
                    action = RightDrawerAction::Close;
                }
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("Cari pesan")
                        .strong()
                        .size(16.0)
                        .color(TEXT_BRIGHT),
                );
            });
        });

    let (hdiv, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(hdiv, 0.0, BORDER_SUBTLE);

    // 58px Search Bar Row (Calendar icon + Search input)
    let mut cal_btn_pos = egui::pos2(0.0, 0.0);
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (cal_rect, cal_btn) =
                    ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                ui.painter().rect_filled(
                    cal_rect,
                    18.0,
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
                    if calendar.open || calendar.selected_day.is_some() {
                        ACCENT_GREEN
                    } else {
                        ICON_MUTED
                    },
                );
                cal_btn_pos = cal_btn.rect.left_bottom();
                if cal_btn.on_hover_text("Cari berdasarkan tanggal").clicked() {
                    calendar.open = !calendar.open;
                }

                ui.add_space(6.0);
                ui.add_sized(
                    [ui.available_width(), 36.0],
                    egui::TextEdit::singleline(query)
                        .hint_text("Cari...")
                        .margin(egui::Margin::symmetric(12, 8)),
                );
            });

            if let Some(day) = calendar.selected_day {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(ACTIVE_PILL_BG)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Tanggal: {} {} {}",
                                    day,
                                    month_name_id(calendar.month),
                                    calendar.year
                                ))
                                .size(12.0)
                                .color(ACTIVE_PILL_TEXT),
                            );
                        });
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("✕ Reset")
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        calendar.selected_day = None;
                    }
                });
            }
        });

    // Screen 11: Popover — Kalender Desember 2026 (316x284, bg #232626)
    if calendar.open {
        render_calendar_popover(ctx, calendar, cal_btn_pos);
    }

    // Filtered results
    let q = query.trim().to_lowercase();
    let target_date = calendar
        .selected_day
        .and_then(|d| NaiveDate::from_ymd_opt(calendar.year, calendar.month, d));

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
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Cari pesan dalam obrolan ini")
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                    );
                });
            } else if matches.is_empty() {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Tidak ada pesan yang cocok")
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                    );
                });
            } else {
                for m in matches {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(18, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let ts_str = Local
                                .timestamp_opt(m.timestamp, 0)
                                .single()
                                .map(|dt| dt.format("%d/%m/%Y %H:%M").to_string())
                                .unwrap_or_default();
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        m.sender_name.as_deref().unwrap_or("Pesan"),
                                    )
                                    .strong()
                                    .size(12.5)
                                    .color(ACCENT_GREEN),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(ts_str)
                                                .size(11.0)
                                                .color(TEXT_SECONDARY),
                                        );
                                    },
                                );
                            });
                            ui.label(egui::RichText::new(&m.body).size(13.0).color(TEXT_PRIMARY));
                        });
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

fn render_calendar_popover(ctx: &egui::Context, cal: &mut CalendarPickerState, anchor: egui::Pos2) {
    let screen = ctx.screen_rect();
    let x = anchor.x.min(screen.right() - 328.0).max(80.0);
    let y = anchor.y + 8.0;

    egui::Area::new(egui::Id::new("figcraft_calendar_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x, y))
        .show(ctx, |ui| {
            egui::Frame::new()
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

                    // Month Header
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("‹").size(18.0).color(TEXT_PRIMARY),
                                )
                                .frame(false),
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
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} {}",
                                        month_name_id(cal.month),
                                        cal.year
                                    ))
                                    .strong()
                                    .size(14.5)
                                    .color(TEXT_BRIGHT),
                                );
                            },
                        );
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("›").size(18.0).color(TEXT_PRIMARY),
                                )
                                .frame(false),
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

                    // Weekday header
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
                                        ui.label(
                                            egui::RichText::new(d).size(11.5).color(TEXT_SECONDARY),
                                        );
                                    },
                                );
                            }
                            ui.end_row();

                            let first = NaiveDate::from_ymd_opt(cal.year, cal.month, 1)
                                .unwrap_or_else(|| Local::now().date_naive());
                            let start_col = first.weekday().num_days_from_sunday() as usize;
                            let next_month_first = if cal.month == 12 {
                                NaiveDate::from_ymd_opt(cal.year + 1, 1, 1)
                            } else {
                                NaiveDate::from_ymd_opt(cal.year, cal.month + 1, 1)
                            }
                            .unwrap_or(first);
                            let days_in_month =
                                (next_month_first - first).num_days().max(28) as u32;

                            let mut col = 0usize;
                            for _ in 0..start_col {
                                ui.allocate_exact_size(
                                    egui::vec2(36.0, 32.0),
                                    egui::Sense::hover(),
                                );
                                col += 1;
                            }
                            for day in 1..=days_in_month {
                                let is_sel = cal.selected_day == Some(day);
                                let (r, resp) = ui.allocate_exact_size(
                                    egui::vec2(36.0, 32.0),
                                    egui::Sense::click(),
                                );
                                if is_sel {
                                    ui.painter().circle_filled(r.center(), 15.0, ACCENT_GREEN);
                                } else if resp.hovered() {
                                    ui.painter().circle_filled(r.center(), 15.0, BG_SELECTED);
                                }
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    day.to_string(),
                                    egui::FontId::proportional(13.0),
                                    if is_sel {
                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A)
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                );
                                if resp.clicked() {
                                    cal.selected_day = Some(day);
                                    cal.open = false;
                                }
                                col += 1;
                                if col == 7 {
                                    ui.end_row();
                                    col = 0;
                                }
                            }
                        });
                });
        });
}

fn section_divider_8px(ui: &mut egui::Ui) {
    let (r, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, BG_NAV_RAIL);
}
