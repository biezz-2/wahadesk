use crate::theme::*;
use crate::ui::helpers::truncate_preview;
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::message_bubble::{format_human_file_size, is_dangerous_executable_ext};
use crate::ui::{extract_urls, MediaHubTab};
use chrono::{Local, TimeZone};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use wahadesk_core::{MediaHubItem, MediaHubSort, MediaHubTabKind};

#[derive(Debug, Clone)]
pub enum MediaHubAction {
    None,
    Reload {
        tab: MediaHubTabKind,
        query: Option<String>,
        sort: MediaHubSort,
        cursor_ts: Option<i64>,
    },
    OpenLocalFile(String),
    SaveAsFile {
        source_path: String,
        suggested_name: String,
    },
    ShowInFolder(String),
    OpenUrl(String),
    CopyText(String),
    JumpToMessage {
        chat_id: String,
        message_id: String,
    },
    ExportSelected(Vec<MediaHubItem>),
    DangerousFileBlocked(String),
    FetchMediaIfMissing {
        message_id: String,
    },
}

#[derive(Default)]
pub struct MediaHubUiState {
    pub search_open: bool,
    pub search_query: String,
    pub sort: MediaHubSort,
    pub sort_menu_open: bool,
    pub select_mode: bool,
    pub selected_ids: HashSet<String>,
    pub lightbox_idx: Option<usize>,
    pub last_loaded_key: Option<(Option<String>, MediaHubTabKind, String, MediaHubSort)>,
}

impl MediaHubUiState {
    pub fn reset_selection_query_sort(&mut self) {
        self.search_open = false;
        self.search_query.clear();
        self.sort = MediaHubSort::default();
        self.sort_menu_open = false;
        self.select_mode = false;
        self.selected_ids.clear();
        self.lightbox_idx = None;
    }
}

pub fn tab_to_kind(tab: MediaHubTab) -> MediaHubTabKind {
    match tab {
        MediaHubTab::Media => MediaHubTabKind::Media,
        MediaHubTab::Documents => MediaHubTabKind::Documents,
        MediaHubTab::Links => MediaHubTabKind::Links,
    }
}

pub fn sort_label(sort: MediaHubSort) -> &'static str {
    match sort {
        MediaHubSort::Newest => "Terbaru",
        MediaHubSort::Oldest => "Terlama",
        MediaHubSort::NameAsc => "A–Z",
        MediaHubSort::SizeDesc => "Ukuran",
    }
}

pub fn extract_domain(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or("link")
        .to_string()
}

pub fn format_duration_mmss(secs: i64) -> String {
    let s = secs.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

/// F7-01..F7-06 (Screens 14, 15, 16): Cross-chat & per-chat Media Hub Modal
/// (`1152x812`, `r=18`, scrim `rgba(11,12,12,0.72)`).
#[allow(clippy::too_many_arguments)]
pub fn render_media_hub_modal(
    ctx: &egui::Context,
    open: &mut bool,
    active_tab: &mut MediaHubTab,
    scope_chat_id: Option<&str>,
    scope_title: &str,
    items: &[MediaHubItem],
    media_textures: &HashMap<String, egui::TextureHandle>,
    ui_state: &mut MediaHubUiState,
) -> MediaHubAction {
    if !*open {
        ui_state.reset_selection_query_sort();
        ui_state.last_loaded_key = None;
        return MediaHubAction::None;
    }

    let mut action = MediaHubAction::None;
    let screen = ctx.screen_rect();
    let dialog_w = MEDIA_HUB_W.min(screen.width() - 48.0).max(680.0);
    let dialog_h = MEDIA_HUB_H.min(screen.height() - 48.0).max(480.0);
    let dialog_rect = egui::Rect::from_center_size(screen.center(), egui::vec2(dialog_w, dialog_h));

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if ui_state.lightbox_idx.is_some() {
            ui_state.lightbox_idx = None;
        } else if ui_state.select_mode {
            ui_state.select_mode = false;
            ui_state.selected_ids.clear();
        } else {
            *open = false;
        }
        return MediaHubAction::None;
    }

    // Ganti scope: seleksi/query/sort lama tidak boleh terbawa.
    if let Some((prev_scope, _, _, _)) = &ui_state.last_loaded_key {
        if prev_scope.as_deref() != scope_chat_id {
            ui_state.reset_selection_query_sort();
        }
    }
    // Trigger keyset load whenever scope / tab / search / sort changes
    let curr_kind = tab_to_kind(*active_tab);
    let curr_key = (
        scope_chat_id.map(str::to_string),
        curr_kind,
        ui_state.search_query.trim().to_string(),
        ui_state.sort,
    );
    if ui_state.last_loaded_key.as_ref() != Some(&curr_key) {
        ui_state.last_loaded_key = Some(curr_key);
        action = MediaHubAction::Reload {
            tab: curr_kind,
            query: if ui_state.search_query.trim().is_empty() {
                None
            } else {
                Some(ui_state.search_query.trim().to_string())
            },
            sort: ui_state.sort,
            cursor_ts: None,
        };
    }

    egui::Area::new(egui::Id::new("figcraft_media_hub_modal"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.painter().rect_filled(screen, 0.0, BG_SCRIM);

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

                        // F7-01: 72px Modal Header
                        egui::Frame::new()
                            .fill(BG_SURFACE)
                            .inner_margin(egui::Margin::symmetric(24, 15))
                            .show(ui, |ui| {
                                ui.set_width(dialog_w - 48.0);
                                ui.set_min_height(42.0);
                                ui.horizontal(|ui| {
                                    // Left: Title + scope
                                    ui.vertical(|ui| {
                                        ui.label(rich_semibold("Media", 17.0, TEXT_BRIGHT));
                                        ui.label(rich_regular(scope_title, 12.0, TEXT_SECONDARY));
                                    });

                                    // Center: Segmented Tab Bar (269x42, #202222, r=20; active #103529 + #21C063)
                                    let spacer = ((dialog_w - 48.0) - 620.0).max(16.0) * 0.5;
                                    ui.add_space(spacer);
                                    egui::Frame::new()
                                        .fill(BG_ELEVATED)
                                        .corner_radius(egui::CornerRadius::same(20))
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
                                                        egui::Button::new(rich_medium(
                                                            label,
                                                            13.0,
                                                            if sel {
                                                                ACCENT_GREEN
                                                            } else {
                                                                TEXT_SECONDARY
                                                            },
                                                        ))
                                                        .fill(if sel {
                                                            ACTIVE_PILL_BG
                                                        } else {
                                                            egui::Color32::TRANSPARENT
                                                        })
                                                        .corner_radius(egui::CornerRadius::same(16))
                                                        .min_size(egui::vec2(84.0, 34.0)),
                                                    );
                                                    if btn.clicked() && *active_tab != tab {
                                                        *active_tab = tab;
                                                        ui_state.reset_selection_query_sort();
                                                    }
                                                }
                                            });
                                        });

                                    // Right: 4 x 36x36 action buttons (Search, Sort, Select, Close)
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            if icon_button(
                                                ui,
                                                Icon::Close,
                                                16.0,
                                                egui::vec2(36.0, 36.0),
                                                TEXT_PRIMARY,
                                                BG_ELEVATED,
                                                "Tutup Media Hub (Esc)",
                                            )
                                            .clicked()
                                            {
                                                *open = false;
                                            }
                                            if icon_button(
                                                ui,
                                                Icon::SelectCheck,
                                                16.0,
                                                egui::vec2(36.0, 36.0),
                                                if ui_state.select_mode {
                                                    ACCENT_GREEN
                                                } else {
                                                    ICON_MUTED
                                                },
                                                if ui_state.select_mode {
                                                    ACTIVE_PILL_BG
                                                } else {
                                                    BG_ELEVATED
                                                },
                                                "Pilih beberapa item",
                                            )
                                            .clicked()
                                            {
                                                ui_state.select_mode = !ui_state.select_mode;
                                                if !ui_state.select_mode {
                                                    ui_state.selected_ids.clear();
                                                }
                                            }
                                            if icon_button(
                                                ui,
                                                Icon::FilterSort,
                                                16.0,
                                                egui::vec2(36.0, 36.0),
                                                if ui_state.sort != MediaHubSort::Newest {
                                                    ACCENT_GREEN
                                                } else {
                                                    ICON_MUTED
                                                },
                                                BG_ELEVATED,
                                                &format!("Urutkan: {}", sort_label(ui_state.sort)),
                                            )
                                            .clicked()
                                            {
                                                ui_state.sort_menu_open = !ui_state.sort_menu_open;
                                            }
                                            if icon_button(
                                                ui,
                                                Icon::Search,
                                                16.0,
                                                egui::vec2(36.0, 36.0),
                                                if ui_state.search_open {
                                                    ACCENT_GREEN
                                                } else {
                                                    ICON_MUTED
                                                },
                                                if ui_state.search_open {
                                                    ACTIVE_PILL_BG
                                                } else {
                                                    BG_ELEVATED
                                                },
                                                "Cari media, dokumen, atau tautan",
                                            )
                                            .clicked()
                                            {
                                                ui_state.search_open = !ui_state.search_open;
                                                if !ui_state.search_open {
                                                    ui_state.search_query.clear();
                                                }
                                            }
                                        },
                                    );
                                });
                            });

                        // Optional inline Search / Sort toolbar
                        if ui_state.search_open || ui_state.sort_menu_open {
                            egui::Frame::new()
                                .fill(BG_TABLE_HEADER)
                                .inner_margin(egui::Margin::symmetric(24, 8))
                                .show(ui, |ui| {
                                    ui.set_width(dialog_w - 48.0);
                                    ui.horizontal(|ui| {
                                        if ui_state.search_open {
                                            inline_icon(ui, Icon::Search, 14.0, ICON_MUTED);
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut ui_state.search_query,
                                                )
                                                .hint_text(
                                                    "Cari nama file, pengirim, chat, atau URL...",
                                                )
                                                .desired_width(340.0),
                                            );
                                            if !ui_state.search_query.is_empty()
                                                && ui.small_button("Bersihkan").clicked()
                                            {
                                                ui_state.search_query.clear();
                                            }
                                        }
                                        if ui_state.sort_menu_open {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    for s in [
                                                        MediaHubSort::SizeDesc,
                                                        MediaHubSort::NameAsc,
                                                        MediaHubSort::Oldest,
                                                        MediaHubSort::Newest,
                                                    ] {
                                                        let active = ui_state.sort == s;
                                                        if ui
                                                            .selectable_label(active, sort_label(s))
                                                            .clicked()
                                                        {
                                                            ui_state.sort = s;
                                                            ui_state.sort_menu_open = false;
                                                        }
                                                    }
                                                    ui.label(rich_regular(
                                                        "Urutkan:",
                                                        12.0,
                                                        TEXT_SECONDARY,
                                                    ));
                                                },
                                            );
                                        }
                                    });
                                });
                        }

                        // 1px Header Divider
                        let (div, _) =
                            ui.allocate_exact_size(egui::vec2(dialog_w, 1.0), egui::Sense::hover());
                        ui.painter().rect_filled(div, 0.0, BORDER_MODAL);

                        let toolbar_h = if ui_state.search_open || ui_state.sort_menu_open {
                            42.0
                        } else {
                            0.0
                        };
                        let select_bar_h = if ui_state.select_mode { 56.0 } else { 0.0 };
                        let body_h = (dialog_h - 74.0 - toolbar_h - select_bar_h).max(200.0);

                        // In-modal prev/next lightbox for Media tab (F7-02)
                        if let Some(lb_idx) = ui_state.lightbox_idx {
                            if lb_idx < items.len() {
                                let lb_act = render_media_lightbox_stage(
                                    ui,
                                    dialog_w,
                                    body_h,
                                    items,
                                    lb_idx,
                                    media_textures,
                                    &mut ui_state.lightbox_idx,
                                );
                                if !matches!(lb_act, MediaHubAction::None) {
                                    action = lb_act;
                                }
                            } else {
                                ui_state.lightbox_idx = None;
                            }
                        } else {
                            let body_act = match *active_tab {
                                MediaHubTab::Media => render_media_tab(
                                    ui,
                                    dialog_w,
                                    body_h,
                                    scope_chat_id.is_none(),
                                    items,
                                    media_textures,
                                    ui_state,
                                ),
                                MediaHubTab::Documents => render_documents_tab(
                                    ui,
                                    dialog_w,
                                    body_h,
                                    scope_chat_id.is_none(),
                                    items,
                                    ui_state,
                                ),
                                MediaHubTab::Links => render_links_tab(
                                    ui,
                                    dialog_w,
                                    body_h,
                                    scope_chat_id.is_none(),
                                    items,
                                    ui_state,
                                ),
                            };
                            if !matches!(body_act, MediaHubAction::None) {
                                action = body_act;
                            }
                        }

                        // F7-06: Multi-select bottom action bar (Salin / Ekspor / Batal)
                        if ui_state.select_mode {
                            let sel_count = ui_state.selected_ids.len();
                            egui::Frame::new()
                                .fill(BG_TABLE_HEADER)
                                .inner_margin(egui::Margin::symmetric(24, 12))
                                .show(ui, |ui| {
                                    ui.set_width(dialog_w - 48.0);
                                    ui.horizontal(|ui| {
                                        ui.label(rich_semibold(
                                            format!("{sel_count} item dipilih"),
                                            13.5,
                                            TEXT_BRIGHT,
                                        ));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("Batal").clicked() {
                                                    ui_state.select_mode = false;
                                                    ui_state.selected_ids.clear();
                                                }
                                                if ui
                                                    .add_enabled(
                                                        sel_count > 0,
                                                        egui::Button::new("Salin daftar"),
                                                    )
                                                    .clicked()
                                                {
                                                    let picked: Vec<MediaHubItem> = items
                                                        .iter()
                                                        .filter(|it| {
                                                            ui_state
                                                                .selected_ids
                                                                .contains(&it.message_id)
                                                        })
                                                        .cloned()
                                                        .collect();
                                                    action = MediaHubAction::ExportSelected(picked);
                                                    ui_state.select_mode = false;
                                                    ui_state.selected_ids.clear();
                                                }
                                                if ui
                                                    .add_enabled(
                                                        sel_count > 0,
                                                        egui::Button::new("Salin"),
                                                    )
                                                    .clicked()
                                                {
                                                    let joined: String = items
                                                        .iter()
                                                        .filter(|it| {
                                                            ui_state
                                                                .selected_ids
                                                                .contains(&it.message_id)
                                                        })
                                                        .map(|it| {
                                                            it.file_name
                                                                .as_deref()
                                                                .unwrap_or(it.body.as_str())
                                                        })
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    action = MediaHubAction::CopyText(joined);
                                                    ui_state.select_mode = false;
                                                    ui_state.selected_ids.clear();
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });
            });
        });

    action
}

fn render_media_lightbox_stage(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    items: &[MediaHubItem],
    idx: usize,
    media_textures: &HashMap<String, egui::TextureHandle>,
    lightbox_idx: &mut Option<usize>,
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let item = &items[idx];
    egui::Frame::new()
        .fill(BG_STATUS_CANVAS)
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_min_size(egui::vec2(dialog_w - 40.0, body_h - 40.0));
            ui.horizontal(|ui| {
                if ui.button("Kembali ke Grid").clicked() {
                    *lightbox_idx = None;
                }
                ui.add_space(12.0);
                ui.label(rich_semibold(
                    format!(
                        "{} · {} ({}/{})",
                        item.sender_name.as_deref().unwrap_or("Kontak"),
                        item.chat_name,
                        idx + 1,
                        items.len()
                    ),
                    13.5,
                    TEXT_BRIGHT,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Lompat ke pesan").clicked() {
                        action = MediaHubAction::JumpToMessage {
                            chat_id: item.chat_id.clone(),
                            message_id: item.message_id.clone(),
                        };
                    }
                    if let Some(ref p) = item.media_ref {
                        if ui.button("Buka Penuh").clicked() {
                            action = MediaHubAction::OpenLocalFile(p.clone());
                        }
                    }
                });
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if idx > 0
                    && icon_button(
                        ui,
                        Icon::ChevronLeft,
                        20.0,
                        egui::vec2(44.0, 44.0),
                        TEXT_BRIGHT,
                        BG_ELEVATED,
                        "Sebelumnya",
                    )
                    .clicked()
                {
                    *lightbox_idx = Some(idx - 1);
                }
                ui.centered_and_justified(|ui| {
                    if let Some(tex) = media_textures.get(&item.message_id) {
                        let sz = tex.size_vec2();
                        let scale = ((dialog_w - 220.0) / sz.x.max(1.0))
                            .min((body_h - 140.0) / sz.y.max(1.0))
                            .min(1.5);
                        ui.image((tex.id(), sz * scale));
                    } else {
                        ui.vertical_centered(|ui| {
                            ui.label(rich_medium(&item.body, 15.0, TEXT_PRIMARY));
                            if ui.button("Unduh Pratinjau").clicked() {
                                action = MediaHubAction::FetchMediaIfMissing {
                                    message_id: item.message_id.clone(),
                                };
                            }
                        });
                    }
                });
                if idx + 1 < items.len()
                    && icon_button(
                        ui,
                        Icon::ChevronRight,
                        20.0,
                        egui::vec2(44.0, 44.0),
                        TEXT_BRIGHT,
                        BG_ELEVATED,
                        "Berikutnya",
                    )
                    .clicked()
                {
                    *lightbox_idx = Some(idx + 1);
                }
            });
        });
    action
}

/// F7-02 (Screen 14): 5-column grid, 210x214 #1F2222 r=12 gap 13 (210x150 preview + 210x64 meta)
fn render_media_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    is_global: bool,
    items: &[MediaHubItem],
    media_textures: &HashMap<String, egui::TextureHandle>,
    ui_state: &mut MediaHubUiState,
) -> MediaHubAction {
    let mut action = MediaHubAction::None;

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
                            ui.label(rich_regular(
                                "Belum ada foto atau video yang cocok.",
                                15.0,
                                TEXT_SECONDARY,
                            ));
                        });
                        return;
                    }

                    let avail = dialog_w - 48.0;
                    let gap = 13.0_f32;
                    let cols = if avail >= 1080.0 {
                        5usize
                    } else {
                        ((avail + gap) / (210.0 + gap)).floor().max(2.0) as usize
                    };
                    let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).min(216.0);
                    let preview_h = 150.0_f32;
                    let meta_h = 64.0_f32;
                    let card_h = preview_h + meta_h;

                    for (row_idx, chunk) in items.chunks(cols).enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (col_idx, item) in chunk.iter().enumerate() {
                                let global_idx = row_idx * cols + col_idx;
                                let is_checked = ui_state.selected_ids.contains(&item.message_id);

                                let (card_r, resp) = ui.allocate_exact_size(
                                    egui::vec2(card_w, card_h),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(card_r, 12.0, BG_MEDIA_CARD);
                                if is_checked {
                                    ui.painter().rect_stroke(
                                        card_r,
                                        12.0,
                                        egui::Stroke::new(2.0_f32, ACCENT_GREEN),
                                        egui::StrokeKind::Inside,
                                    );
                                }

                                // 210x150 Preview region
                                let prev_r = egui::Rect::from_min_size(
                                    card_r.min,
                                    egui::vec2(card_w, preview_h),
                                );
                                if let Some(tex) = media_textures.get(&item.message_id) {
                                    ui.painter().image(
                                        tex.id(),
                                        prev_r,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    ui.painter().rect_filled(prev_r, 12.0, BG_INPUT);
                                    let is_vid = matches!(item.msg_type.as_str(), "video" | "gif");
                                    paint_icon(
                                        ui,
                                        if is_vid { Icon::Video } else { Icon::Media },
                                        egui::Rect::from_center_size(
                                            prev_r.center(),
                                            egui::vec2(28.0, 28.0),
                                        ),
                                        ICON_MUTED,
                                    );
                                }

                                // Video play badge + duration OR GIF badge
                                if item.msg_type == "video" {
                                    let badge_r = egui::Rect::from_min_size(
                                        egui::pos2(prev_r.left() + 8.0, prev_r.bottom() - 26.0),
                                        egui::vec2(64.0, 20.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_r,
                                        10.0,
                                        rgba_const(0, 0, 0, 178),
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Play,
                                        egui::Rect::from_center_size(
                                            egui::pos2(badge_r.left() + 12.0, badge_r.center().y),
                                            egui::vec2(10.0, 10.0),
                                        ),
                                        TEXT_BRIGHT,
                                    );
                                    let dur = format_duration_mmss(item.duration_s.unwrap_or(0));
                                    ui.painter().text(
                                        egui::pos2(badge_r.left() + 24.0, badge_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        dur,
                                        font_medium(10.5),
                                        TEXT_BRIGHT,
                                    );
                                } else if item.msg_type == "gif" {
                                    let badge_r = egui::Rect::from_min_size(
                                        egui::pos2(prev_r.left() + 8.0, prev_r.bottom() - 26.0),
                                        egui::vec2(38.0, 20.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_r,
                                        10.0,
                                        rgba_const(0, 0, 0, 178),
                                    );
                                    ui.painter().text(
                                        badge_r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "GIF",
                                        font_bold(10.0),
                                        TEXT_BRIGHT,
                                    );
                                }

                                // Multi-select check overlay
                                if ui_state.select_mode {
                                    let chk_c =
                                        egui::pos2(prev_r.right() - 16.0, prev_r.top() + 16.0);
                                    ui.painter().circle_filled(
                                        chk_c,
                                        10.0,
                                        if is_checked {
                                            ACCENT_GREEN
                                        } else {
                                            rgba_const(0, 0, 0, 150)
                                        },
                                    );
                                    if is_checked {
                                        paint_icon(
                                            ui,
                                            Icon::Check,
                                            egui::Rect::from_center_size(
                                                chk_c,
                                                egui::vec2(12.0, 12.0),
                                            ),
                                            egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                        );
                                    }
                                }

                                // 210x64 Meta footer (sender 12px + 2-line caption 11px)
                                let meta_r = egui::Rect::from_min_size(
                                    egui::pos2(card_r.left(), card_r.top() + preview_h),
                                    egui::vec2(card_w, meta_h),
                                )
                                .shrink2(egui::vec2(10.0, 8.0));
                                let sender_lbl = if is_global {
                                    format!(
                                        "{} · {}",
                                        item.sender_name.as_deref().unwrap_or("Kontak"),
                                        item.chat_name
                                    )
                                } else {
                                    item.sender_name
                                        .clone()
                                        .unwrap_or_else(|| "Kontak".to_string())
                                };
                                ui.painter().text(
                                    meta_r.min,
                                    egui::Align2::LEFT_TOP,
                                    truncate_preview(&sender_lbl, 24),
                                    font_medium(12.0),
                                    TEXT_PRIMARY,
                                );
                                ui.painter().text(
                                    egui::pos2(meta_r.left(), meta_r.top() + 19.0),
                                    egui::Align2::LEFT_TOP,
                                    truncate_preview(&item.body, 42),
                                    font_regular(11.0),
                                    TEXT_SECONDARY,
                                );

                                if resp.clicked() {
                                    if ui_state.select_mode {
                                        if !ui_state.selected_ids.remove(&item.message_id) {
                                            ui_state.selected_ids.insert(item.message_id.clone());
                                        }
                                    } else {
                                        ui_state.lightbox_idx = Some(global_idx);
                                    }
                                }
                            }
                        });
                        ui.add_space(gap);
                    }

                    // Keyset Load More button (F7-05)
                    if items.len() >= 60 {
                        if let Some(last_ts) = items.last().map(|i| i.timestamp) {
                            ui.add_space(8.0);
                            ui.vertical_centered(|ui| {
                                if ui.button("Muat lebih banyak").clicked() {
                                    action = MediaHubAction::Reload {
                                        tab: MediaHubTabKind::Media,
                                        query: if ui_state.search_query.trim().is_empty() {
                                            None
                                        } else {
                                            Some(ui_state.search_query.trim().to_string())
                                        },
                                        sort: ui_state.sort,
                                        cursor_ts: Some(last_ts),
                                    };
                                }
                            });
                        }
                    }
                });
        });

    action
}

/// F7-03 (Screen 15): Documents Table (40px header, cols 456/280/300, 56px alternating #1B1E1E rows,
/// 36x36 colored badge, "20 kB · DOCX", actions: Simpan sebagai / Buka / Tampilkan di folder / Lompat)
fn render_documents_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    is_global: bool,
    items: &[MediaHubItem],
    ui_state: &mut MediaHubUiState,
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let row_w = dialog_w - 48.0;
    let c1 = row_w * (456.0 / 1036.0);
    let c2 = row_w * (280.0 / 1036.0);

    egui::Frame::new()
        .fill(BG_TABLE_HEADER)
        .inner_margin(egui::Margin::symmetric(24, 10))
        .show(ui, |ui| {
            ui.set_width(row_w);
            ui.set_min_height(20.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(c1, 20.0), |ui| {
                    ui.label(rich_medium("Dokumen", 12.5, TEXT_SECONDARY));
                });
                ui.allocate_ui(egui::vec2(c2, 20.0), |ui| {
                    ui.label(rich_medium("Keterangan", 12.5, TEXT_SECONDARY));
                });
                ui.label(rich_medium("Dikirim oleh", 12.5, TEXT_SECONDARY));
            });
        });

    let (d, _) = ui.allocate_exact_size(egui::vec2(dialog_w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(d, 0.0, BORDER_MODAL);

    egui::ScrollArea::vertical()
        .id_salt("figcraft_media_hub_docs")
        .max_height((body_h - 42.0).max(160.0))
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if items.is_empty() {
                ui.add_space(120.0);
                ui.vertical_centered(|ui| {
                    ui.label(rich_regular(
                        "Belum ada dokumen yang cocok.",
                        15.0,
                        TEXT_SECONDARY,
                    ));
                });
                return;
            }

            for (idx, item) in items.iter().enumerate() {
                let bg = if idx % 2 == 0 {
                    BG_TABLE_ROW_ALT
                } else {
                    BG_SURFACE
                };
                let fname = item
                    .file_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        item.media_ref
                            .as_deref()
                            .and_then(|p| Path::new(p).file_name())
                            .and_then(|n| n.to_str())
                    })
                    .unwrap_or(item.body.as_str());
                let ext = fname
                    .rsplit('.')
                    .next()
                    .filter(|e| *e != fname && e.len() <= 5)
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_else(|| "FILE".to_string());
                let dangerous = is_dangerous_executable_ext(fname);
                let badge_col = if dangerous {
                    ACCENT_DANGER
                } else {
                    file_badge_color(&ext)
                };
                let size_s = format_human_file_size(item.file_size_bytes);
                let meta_s = if size_s.is_empty() {
                    ext.clone()
                } else {
                    format!("{size_s} · {ext}")
                };
                let ts_str = Local
                    .timestamp_opt(item.timestamp, 0)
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
                            if ui_state.select_mode {
                                let mut chk = ui_state.selected_ids.contains(&item.message_id);
                                if ui.checkbox(&mut chk, "").changed() {
                                    if chk {
                                        ui_state.selected_ids.insert(item.message_id.clone());
                                    } else {
                                        ui_state.selected_ids.remove(&item.message_id);
                                    }
                                }
                            }
                            ui.allocate_ui(egui::vec2(c1, 36.0), |ui| {
                                ui.horizontal(|ui| {
                                    let (br, _) = ui.allocate_exact_size(
                                        egui::vec2(36.0, 36.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(br, 8.0, badge_col);
                                    ui.painter().text(
                                        br.center(),
                                        egui::Align2::CENTER_CENTER,
                                        &ext,
                                        font_bold(10.0),
                                        egui::Color32::WHITE,
                                    );
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.label(rich_medium(
                                            truncate_preview(fname, 40),
                                            13.5,
                                            TEXT_PRIMARY,
                                        ));
                                        ui.label(rich_regular(
                                            &meta_s,
                                            11.5,
                                            if dangerous {
                                                ACCENT_DANGER
                                            } else {
                                                TEXT_SECONDARY
                                            },
                                        ));
                                    });
                                });
                            });
                            ui.allocate_ui(egui::vec2(c2, 36.0), |ui| {
                                ui.label(rich_regular(
                                    if is_global { &item.chat_name } else { &meta_s },
                                    12.5,
                                    TEXT_SECONDARY,
                                ));
                            });
                            ui.vertical(|ui| {
                                ui.label(rich_regular(
                                    item.sender_name.as_deref().unwrap_or("Anda"),
                                    13.0,
                                    TEXT_PRIMARY,
                                ));
                                ui.label(rich_regular(&ts_str, 11.5, TEXT_SECONDARY));
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click());

                resp.context_menu(|ui| {
                    if ui.button("Buka").clicked() {
                        if dangerous {
                            action = MediaHubAction::DangerousFileBlocked(fname.to_string());
                        } else if let Some(ref p) = item.media_ref {
                            action = MediaHubAction::OpenLocalFile(p.clone());
                        } else {
                            action = MediaHubAction::FetchMediaIfMissing {
                                message_id: item.message_id.clone(),
                            };
                        }
                        ui.close_menu();
                    }
                    if let Some(ref p) = item.media_ref {
                        if ui.button("Simpan sebagai...").clicked() {
                            action = MediaHubAction::SaveAsFile {
                                source_path: p.clone(),
                                suggested_name: fname.to_string(),
                            };
                            ui.close_menu();
                        }
                        if ui.button("Tampilkan di folder").clicked() {
                            action = MediaHubAction::ShowInFolder(p.clone());
                            ui.close_menu();
                        }
                    }
                    if ui.button("Lompat ke pesan").clicked() {
                        action = MediaHubAction::JumpToMessage {
                            chat_id: item.chat_id.clone(),
                            message_id: item.message_id.clone(),
                        };
                        ui.close_menu();
                    }
                });

                if resp.clicked() {
                    if ui_state.select_mode {
                        if !ui_state.selected_ids.remove(&item.message_id) {
                            ui_state.selected_ids.insert(item.message_id.clone());
                        }
                    } else if dangerous {
                        action = MediaHubAction::DangerousFileBlocked(fname.to_string());
                    } else if let Some(ref p) = item.media_ref {
                        action = MediaHubAction::OpenLocalFile(p.clone());
                    } else {
                        action = MediaHubAction::JumpToMessage {
                            chat_id: item.chat_id.clone(),
                            message_id: item.message_id.clone(),
                        };
                    }
                }
            }
        });

    action
}

/// F7-04 (Screen 16): Links Table (cols 456/310/280, 64px rows, 44x44 domain badge,
/// title, domain, #D1D7DB snippet, actions: Buka / Salin URL / Lompat)
fn render_links_tab(
    ui: &mut egui::Ui,
    dialog_w: f32,
    body_h: f32,
    is_global: bool,
    items: &[MediaHubItem],
    ui_state: &mut MediaHubUiState,
) -> MediaHubAction {
    let mut action = MediaHubAction::None;
    let mut rows: Vec<(String, &MediaHubItem)> = Vec::new();
    for item in items {
        for url in extract_urls(&item.body) {
            rows.push((url, item));
        }
    }

    let row_w = dialog_w - 48.0;
    let c1 = row_w * (456.0 / 1046.0);
    let c2 = row_w * (310.0 / 1046.0);

    egui::Frame::new()
        .fill(BG_TABLE_HEADER)
        .inner_margin(egui::Margin::symmetric(24, 10))
        .show(ui, |ui| {
            ui.set_width(row_w);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(c1, 20.0), |ui| {
                    ui.label(rich_medium("Tautan", 12.5, TEXT_SECONDARY));
                });
                ui.allocate_ui(egui::vec2(c2, 20.0), |ui| {
                    ui.label(rich_medium("Pesan", 12.5, TEXT_SECONDARY));
                });
                ui.label(rich_medium("Dikirim oleh", 12.5, TEXT_SECONDARY));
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
                    ui.label(rich_regular(
                        "Belum ada tautan yang cocok.",
                        15.0,
                        TEXT_SECONDARY,
                    ));
                });
                return;
            }

            for (idx, (url, item)) in rows.iter().enumerate() {
                let bg = if idx % 2 == 0 {
                    BG_TABLE_ROW_ALT
                } else {
                    BG_SURFACE
                };
                let domain = extract_domain(url);
                let ts_str = Local
                    .timestamp_opt(item.timestamp, 0)
                    .single()
                    .map(|dt| dt.format("%d/%m/%Y %H:%M").to_string())
                    .unwrap_or_default();

                let resp = egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(24, 10))
                    .show(ui, |ui| {
                        ui.set_width(row_w);
                        ui.set_min_height(44.0);
                        ui.horizontal(|ui| {
                            if ui_state.select_mode {
                                let mut chk = ui_state.selected_ids.contains(&item.message_id);
                                if ui.checkbox(&mut chk, "").changed() {
                                    if chk {
                                        ui_state.selected_ids.insert(item.message_id.clone());
                                    } else {
                                        ui_state.selected_ids.remove(&item.message_id);
                                    }
                                }
                            }
                            ui.allocate_ui(egui::vec2(c1, 44.0), |ui| {
                                ui.horizontal(|ui| {
                                    // 44x44 domain badge
                                    let (br, _) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::hover(),
                                    );
                                    let (db_bg, db_fg) = avatar_pair(&domain);
                                    ui.painter().rect_filled(br, 10.0, db_bg);
                                    paint_icon(
                                        ui,
                                        Icon::Link,
                                        egui::Rect::from_center_size(
                                            br.center(),
                                            egui::vec2(20.0, 20.0),
                                        ),
                                        db_fg,
                                    );
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.label(rich_medium(
                                            truncate_preview(url, 42),
                                            13.0,
                                            ACCENT_BLUE,
                                        ));
                                        ui.label(rich_regular(&domain, 11.5, TEXT_SECONDARY));
                                    });
                                });
                            });
                            ui.allocate_ui(egui::vec2(c2, 44.0), |ui| {
                                ui.label(rich_regular(
                                    truncate_preview(&item.body, 58),
                                    12.5,
                                    TEXT_SNIPPET,
                                ));
                            });
                            ui.vertical(|ui| {
                                let who = if is_global {
                                    format!(
                                        "{} · {}",
                                        item.sender_name.as_deref().unwrap_or("Anda"),
                                        item.chat_name
                                    )
                                } else {
                                    item.sender_name
                                        .clone()
                                        .unwrap_or_else(|| "Anda".to_string())
                                };
                                ui.label(rich_regular(
                                    truncate_preview(&who, 24),
                                    12.5,
                                    TEXT_PRIMARY,
                                ));
                                ui.label(rich_regular(&ts_str, 11.5, TEXT_SECONDARY));
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click());

                resp.context_menu(|ui| {
                    if ui.button("Buka Tautan").clicked() {
                        action = MediaHubAction::OpenUrl(url.clone());
                        ui.close_menu();
                    }
                    if ui.button("Salin URL").clicked() {
                        action = MediaHubAction::CopyText(url.clone());
                        ui.close_menu();
                    }
                    if ui.button("Lompat ke pesan").clicked() {
                        action = MediaHubAction::JumpToMessage {
                            chat_id: item.chat_id.clone(),
                            message_id: item.message_id.clone(),
                        };
                        ui.close_menu();
                    }
                });

                if resp.clicked() {
                    if ui_state.select_mode {
                        if !ui_state.selected_ids.remove(&item.message_id) {
                            ui_state.selected_ids.insert(item.message_id.clone());
                        }
                    } else {
                        action = MediaHubAction::OpenUrl(url.clone());
                    }
                }
            }
        });

    action
}
