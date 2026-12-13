use crate::app_state::PageLoadState;
use crate::theme::*;
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::StatusItem;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;

pub enum StatusSidebarAction {
    None,
    OpenStatus(usize),
    OpenTextComposer,
    OpenMediaComposer,
    Refresh,
}

pub enum StatusEmptyAction {
    None,
    OpenTextComposer,
    OpenMediaComposer,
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
    SendHeartReaction {
        sender_jid: String,
        sender_name: String,
    },
}

#[derive(Default)]
pub struct StatusViewerUiState {
    pub paused: bool,
    pub muted: bool,
    pub elapsed_s: f32,
    pub last_idx: Option<usize>,
    pub text_composer_open: bool,
    pub text_draft: String,
    pub text_bg_idx: usize,
    pub media_composer_path: Option<PathBuf>,
    pub media_caption: String,
}

pub const STATUS_BG_PRESETS: &[(&str, egui::Color32)] = &[
    ("#103529", egui::Color32::from_rgb(0x10, 0x35, 0x29)),
    ("#092642", egui::Color32::from_rgb(0x09, 0x26, 0x42)),
    ("#242447", egui::Color32::from_rgb(0x24, 0x24, 0x47)),
    ("#36192A", egui::Color32::from_rgb(0x36, 0x19, 0x2A)),
    ("#35271E", egui::Color32::from_rgb(0x35, 0x27, 0x1E)),
    ("#1D3B53", egui::Color32::from_rgb(0x1D, 0x3B, 0x53)),
];

pub const STATUS_AUTO_ADVANCE_SECS: f32 = 5.0;

/// Satu baris daftar Status per pengirim (issue 3): status-status
/// seorang kontak tidak lagi tampil sebagai baris terpisah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSenderRow {
    /// Indeks item yang ditampilkan di baris (status terbaru grup).
    pub display_idx: usize,
    /// Indeks yang dibuka viewer (status belum dilihat pertama,
    /// atau yang terbaru bila semua sudah dilihat).
    pub open_idx: usize,
    pub count: usize,
    pub all_viewed: bool,
}

pub fn status_sender_rows(statuses: &[StatusItem]) -> Vec<StatusSenderRow> {
    let mut order: Vec<String> = Vec::new();
    let mut rows: HashMap<String, StatusSenderRow> = HashMap::new();
    for (idx, st) in statuses.iter().enumerate() {
        let entry = rows.entry(st.sender_jid.clone()).or_insert_with(|| {
            order.push(st.sender_jid.clone());
            StatusSenderRow {
                display_idx: idx,
                open_idx: idx,
                count: 0,
                all_viewed: true,
            }
        });
        entry.count += 1;
        entry.display_idx = idx;
        if !st.viewed {
            if entry.all_viewed {
                entry.open_idx = idx;
            }
            entry.all_viewed = false;
        }
    }
    order
        .into_iter()
        .filter_map(|sender| rows.remove(&sender))
        .collect()
}


/// F6-03: Deterministic timer step for the 5-second status viewer auto-advance (tested in unit tests).
pub fn step_status_timer(
    active_idx: &mut Option<usize>,
    total_statuses: usize,
    elapsed_s: &mut f32,
    dt_secs: f32,
    paused: bool,
    input_focused: bool,
) -> bool {
    let Some(idx) = *active_idx else {
        return false;
    };
    if paused || input_focused || total_statuses == 0 {
        return false;
    }
    *elapsed_s += dt_secs.clamp(0.0, 0.25);
    if *elapsed_s >= STATUS_AUTO_ADVANCE_SECS {
        *elapsed_s = 0.0;
        if idx + 1 < total_statuses {
            *active_idx = Some(idx + 1);
        } else {
            *active_idx = None;
        }
        return true;
    }
    false
}

/// F6-01 (Screen 08): Col 2 — Status List Drawer (412px, bg #161717)
/// Features: `⊕` create & `⋮` menu, "Status saya" + last update time, segmented status rings.
pub fn render_status_sidebar(
    ui: &mut egui::Ui,
    statuses: &[StatusItem],
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    my_name: &str,
    my_last_status_time: Option<&str>,
    page_state: &PageLoadState,
) -> StatusSidebarAction {
    let mut action = StatusSidebarAction::None;

    // 64px Status Header with ⊕ (create) and ⋮ (refresh/options)
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(36.0);
            ui.horizontal(|ui| {
                ui.label(rich_bold("Status", 21.0, TEXT_BRIGHT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(
                        ui,
                        Icon::More,
                        18.0,
                        egui::vec2(34.0, 34.0),
                        ICON_MUTED,
                        BG_HOVER_SUBTLE,
                        "Segarkan status",
                    )
                    .clicked()
                    {
                        action = StatusSidebarAction::Refresh;
                    }
                    ui.add_space(4.0);
                    if icon_button(
                        ui,
                        Icon::Camera,
                        17.0,
                        egui::vec2(34.0, 34.0),
                        ICON_MUTED,
                        BG_HOVER_SUBTLE,
                        "Buat status foto atau video",
                    )
                    .clicked()
                    {
                        action = StatusSidebarAction::OpenMediaComposer;
                    }
                    ui.add_space(4.0);
                    if icon_button(
                        ui,
                        Icon::Plus,
                        18.0,
                        egui::vec2(34.0, 34.0),
                        TEXT_BRIGHT,
                        BG_HOVER_SUBTLE,
                        "Buat pembaruan status teks",
                    )
                    .clicked()
                    {
                        action = StatusSidebarAction::OpenTextComposer;
                    }
                });
            });
        });

    let sender_rows = status_sender_rows(statuses);

    egui::ScrollArea::vertical()
        .id_salt("figcraft_status_list")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // Row - Status saya (74px)
            let (my_r, my_resp) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 74.0), egui::Sense::click());
            if my_resp.hovered() {
                ui.painter().rect_filled(my_r, 0.0, BG_HOVER_SUBTLE);
            }
            let av_center = egui::pos2(my_r.left() + 44.0, my_r.center().y);
            crate::ui::avatar::paint_circle_avatar(ui, av_center, 46.0, my_name, None, None);
            let plus_pos = egui::pos2(av_center.x + 17.0, av_center.y + 17.0);
            ui.painter().circle_filled(plus_pos, 9.5, ACCENT_GREEN);
            paint_icon(
                ui,
                Icon::Plus,
                egui::Rect::from_center_size(plus_pos, egui::vec2(11.0, 11.0)),
                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
            );
            ui.painter().text(
                egui::pos2(my_r.left() + 82.0, my_r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                "Status saya",
                font_medium(15.5),
                TEXT_PRIMARY,
            );
            ui.painter().text(
                egui::pos2(my_r.left() + 82.0, my_r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                my_last_status_time.unwrap_or("Klik untuk menambahkan pembaruan status"),
                font_regular(12.5),
                TEXT_SECONDARY,
            );
            if my_resp.clicked() {
                action = StatusSidebarAction::OpenTextComposer;
            }

            // 8px Section Divider (#1D1F1F)
            let (d1, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
            ui.painter().rect_filled(d1, 0.0, BG_NAV_RAIL);

            // Section TERBARU
            let (sec1, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
            ui.painter().text(
                egui::pos2(sec1.left() + 20.0, sec1.center().y),
                egui::Align2::LEFT_CENTER,
                "TERBARU",
                font_semibold(12.0),
                ACCENT_TEAL,
            );

            match page_state {
                PageLoadState::Loading | PageLoadState::Idle => {
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.spinner();
                        ui.label(rich_regular("Memuat status...", 13.0, TEXT_SECONDARY));
                    });
                }
                PageLoadState::Failed(err) => {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(rich_regular(
                            format!("Gagal memuat status: {err}"),
                            13.0,
                            ACCENT_DANGER,
                        ));
                        ui.add_space(8.0);
                        if ui.button("Coba lagi").clicked() {
                            action = StatusSidebarAction::Refresh;
                        }
                    });
                }
                PageLoadState::Loaded => {}
            }

            if statuses.is_empty() {
                if matches!(page_state, PageLoadState::Loaded) {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(rich_regular(
                            "Belum ada pembaruan status dari kontak Anda",
                            13.5,
                            TEXT_SECONDARY,
                        ));
                        ui.add_space(6.0);
                        ui.label(rich_regular(
                            "Hanya status berumur kurang dari 24 jam yang tampil; status baru muncul saat diterima perangkat ini.",
                            12.0,
                            TEXT_DIM,
                        ));
                    });
                }
            } else {
                for row in sender_rows.iter().filter(|r| !r.all_viewed) {
                    let st = &statuses[row.display_idx];
                    if status_row(ui, st, avatar_textures.get(&st.sender_jid), true, row.count) {
                        action = StatusSidebarAction::OpenStatus(row.open_idx);
                    }
                }

                let (sec2, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Sense::hover(),
                );
                ui.painter().text(
                    egui::pos2(sec2.left() + 20.0, sec2.center().y),
                    egui::Align2::LEFT_CENTER,
                    "TELAH DILIHAT",
                    font_semibold(12.0),
                    TEXT_SECONDARY,
                );

                for row in sender_rows.iter().filter(|r| r.all_viewed) {
                    let st = &statuses[row.display_idx];
                    if status_row(ui, st, avatar_textures.get(&st.sender_jid), false, row.count) {
                        action = StatusSidebarAction::OpenStatus(row.open_idx);
                    }
                }
            }
        });

    action
}

fn paint_segmented_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    segments: usize,
    color: egui::Color32,
) {
    let n = segments.clamp(1, 12);
    if n == 1 {
        painter.circle_stroke(center, radius, egui::Stroke::new(2.2_f32, color));
        return;
    }
    let gap = 0.22_f32;
    let span = (std::f32::consts::TAU / n as f32) - gap;
    let stroke = egui::Stroke::new(2.2_f32, color);
    for i in 0..n {
        let a0 = -std::f32::consts::FRAC_PI_2 + i as f32 * (span + gap);
        let steps = 12usize;
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|k| {
                let a = a0 + span * (k as f32 / steps as f32);
                egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }
}

fn status_row(
    ui: &mut egui::Ui,
    st: &StatusItem,
    avatar: Option<&egui::TextureHandle>,
    is_new: bool,
    segments: usize,
) -> bool {
    let (r, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 68.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, BG_HOVER_SUBTLE);
    }
    let center = egui::pos2(r.left() + 44.0, r.center().y);
    let ring_color = if is_new { ACCENT_GREEN } else { TEXT_SECONDARY };
    paint_segmented_ring(ui.painter(), center, 24.5, segments, ring_color);
    crate::ui::avatar::paint_circle_avatar(ui, center, 41.0, &st.name, avatar, None);

    ui.painter().text(
        egui::pos2(r.left() + 82.0, r.center().y - 10.0),
        egui::Align2::LEFT_CENTER,
        &st.name,
        font_medium(15.0),
        TEXT_PRIMARY,
    );
    ui.painter().text(
        egui::pos2(r.left() + 82.0, r.center().y + 11.0),
        egui::Align2::LEFT_CENTER,
        &st.timestamp_label,
        font_regular(12.5),
        TEXT_SECONDARY,
    );
    resp.clicked()
}

/// F6-02 (Screen 08): Col 3 — Bagikan Status Empty Panel with exact 2 vector-icon creation pills:
/// - "Status teks" (`148x40`, `r=20`, `#232626`, stroke `#363939`, `Icon::Pencil`)
/// - "Foto dan video" (`172x40`, `r=20`, `#232626`, stroke `#363939`, `Icon::Camera`)
pub fn render_status_empty_panel(ui: &mut egui::Ui) -> StatusEmptyAction {
    let mut action = StatusEmptyAction::None;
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
                    ui.label(rich_semibold(
                        "Bagikan pembaruan status",
                        26.0,
                        TEXT_PRIMARY,
                    ));
                    ui.add_space(8.0);
                    ui.label(rich_regular(
                        "Bagikan foto, video, dan teks yang akan hilang setelah 24 jam.",
                        13.5,
                        TEXT_SECONDARY,
                    ));
                    ui.add_space(22.0);

                    // Two FigCraft 40px creation pills (r=20, #232626, stroke #363939)
                    ui.horizontal(|ui| {
                        let avail = ui.available_width();
                        let pair_w = 148.0 + 12.0 + 172.0;
                        ui.add_space(((avail - pair_w) * 0.5).max(0.0));

                        if status_create_pill(ui, 148.0, Icon::Pencil, "Status teks") {
                            action = StatusEmptyAction::OpenTextComposer;
                        }
                        ui.add_space(12.0);
                        if status_create_pill(ui, 172.0, Icon::Camera, "Foto dan video") {
                            action = StatusEmptyAction::OpenMediaComposer;
                        }
                    });

                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        let avail = ui.available_width();
                        ui.add_space(((avail - 320.0) * 0.5).max(0.0));
                        inline_icon(ui, Icon::Lock, 12.0, TEXT_SECONDARY);
                        ui.add_space(4.0);
                        ui.label(rich_regular(
                            "Pembaruan status Anda terenkripsi secara end-to-end",
                            12.0,
                            TEXT_SECONDARY,
                        ));
                    });
                });
            });
        });
    action
}

fn status_create_pill(ui: &mut egui::Ui, width: f32, icon: Icon, label: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(width, 40.0), egui::Sense::click());
    ui.painter().rect_filled(
        r,
        20.0,
        if resp.hovered() {
            BG_SELECTED
        } else {
            BG_POPOVER
        },
    );
    ui.painter().rect_stroke(
        r,
        20.0,
        egui::Stroke::new(1.0_f32, BORDER_MENU),
        egui::StrokeKind::Inside,
    );
    paint_icon(
        ui,
        icon,
        egui::Rect::from_center_size(
            egui::pos2(r.left() + 24.0, r.center().y),
            egui::vec2(16.0, 16.0),
        ),
        TEXT_PRIMARY,
    );
    ui.painter().text(
        egui::pos2(r.left() + 42.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_medium(13.5),
        TEXT_PRIMARY,
    );
    resp.clicked()
}

/// F6-03 (Screen 09): Fullscreen Status Viewer Overlay (#0B0C0C)
/// - Multi-segment timed progress bar (5s auto-advance), Pause, Mute, More
/// - Prev/Next 48x48 #1E2020 positioned +/-20px outside 460x840 stage
/// - 460x560 #1A1D1F canvas, 56px #000000@0.75 caption bar
/// - 460x76 #121415 footer with 372x44 "Ketik balasan..." pill + 44x44 Icon::Heart
#[allow(clippy::too_many_arguments)]
pub fn render_status_viewer_overlay(
    ctx: &egui::Context,
    statuses: &mut [StatusItem],
    active_idx: &mut Option<usize>,
    media_textures: &HashMap<String, egui::TextureHandle>,
    avatar_textures: &HashMap<String, egui::TextureHandle>,
    reply_draft: &mut String,
    viewer_state: &mut StatusViewerUiState,
) -> StatusViewerAction {
    let Some(idx) = *active_idx else {
        viewer_state.last_idx = None;
        viewer_state.elapsed_s = 0.0;
        viewer_state.muted = false;
        viewer_state.paused = false;
        reply_draft.clear();
        return StatusViewerAction::None;
    };
    if idx >= statuses.len() {
        *active_idx = None;
        viewer_state.last_idx = None;
        viewer_state.muted = false;
        viewer_state.paused = false;
        reply_draft.clear();
        return StatusViewerAction::None;
    }
    if viewer_state.last_idx != Some(idx) {
        viewer_state.last_idx = Some(idx);
        viewer_state.elapsed_s = 0.0;
        viewer_state.muted = false;
        viewer_state.paused = false;
        reply_draft.clear();
    }
    statuses[idx].viewed = true;

    let mut action = StatusViewerAction::None;
    let screen = ctx.screen_rect();
    let mut reply_has_focus = false;
    // Fokus frame sebelumnya: panah/Esc tidak boleh menavigasi atau
    // menutup viewer saat pengguna mengetik balasan.
    let typing = ctx.memory(|m| m.focused().is_some());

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
            paint_icon(
                ui,
                Icon::Back,
                egui::Rect::from_center_size(back_rect.center(), egui::vec2(18.0, 18.0)),
                TEXT_PRIMARY,
            );
            if back_resp.clicked() {
                *active_idx = None;
                reply_draft.clear();
                viewer_state.muted = false;
                viewer_state.paused = false;
                viewer_state.last_idx = None;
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
            paint_icon(
                ui,
                Icon::Close,
                egui::Rect::from_center_size(close_rect.center(), egui::vec2(16.0, 16.0)),
                TEXT_PRIMARY,
            );
            if close_resp.clicked()
                || (!typing && ui.input(|i| i.key_pressed(egui::Key::Escape)))
            {
                *active_idx = None;
                reply_draft.clear();
                viewer_state.muted = false;
                viewer_state.paused = false;
                viewer_state.last_idx = None;
            }

            // Stage Geometry (460x840) + Prev/Next 48x48 positioned +/-20px from stage edges
            let stage_w = 460.0_f32.min(screen.width() - 160.0);
            let stage_h = 840.0_f32.min(screen.height() - 40.0);
            let stage_rect =
                egui::Rect::from_center_size(screen.center(), egui::vec2(stage_w, stage_h));

            if idx + 1 < statuses.len() {
                let next_rect = egui::Rect::from_center_size(
                    egui::pos2(stage_rect.right() + 44.0, stage_rect.center().y),
                    egui::vec2(48.0, 48.0),
                );
                let next_resp = ui.interact(
                    next_rect,
                    egui::Id::new("status_viewer_next"),
                    egui::Sense::click(),
                );
                painter.circle_filled(next_rect.center(), 24.0, BG_STATUS_BTN);
                paint_icon(
                    ui,
                    Icon::ChevronRight,
                    egui::Rect::from_center_size(next_rect.center(), egui::vec2(20.0, 20.0)),
                    TEXT_PRIMARY,
                );
                if next_resp.clicked()
                    || (!typing && ui.input(|i| i.key_pressed(egui::Key::ArrowRight)))
                {
                    *active_idx = Some(idx + 1);
                    viewer_state.elapsed_s = 0.0;
                    reply_draft.clear();
                }
            }

            if idx > 0 {
                let prev_rect = egui::Rect::from_center_size(
                    egui::pos2(stage_rect.left() - 44.0, stage_rect.center().y),
                    egui::vec2(48.0, 48.0),
                );
                let prev_resp = ui.interact(
                    prev_rect,
                    egui::Id::new("status_viewer_prev"),
                    egui::Sense::click(),
                );
                painter.circle_filled(prev_rect.center(), 24.0, BG_STATUS_BTN);
                paint_icon(
                    ui,
                    Icon::ChevronLeft,
                    egui::Rect::from_center_size(prev_rect.center(), egui::vec2(20.0, 20.0)),
                    TEXT_PRIMARY,
                );
                if prev_resp.clicked()
                    || (!typing && ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)))
                {
                    *active_idx = Some(idx - 1);
                    viewer_state.elapsed_s = 0.0;
                    reply_draft.clear();
                }
            }

            let total_count = statuses.len();
            let st = &statuses[idx];
            let progress_frac = (viewer_state.elapsed_s / STATUS_AUTO_ADVANCE_SECS).clamp(0.0, 1.0);

            ui.scope_builder(egui::UiBuilder::new().max_rect(stage_rect), |ui| {
                egui::Frame::new()
                    .fill(BG_STATUS_STAGE)
                    .corner_radius(egui::CornerRadius::same(16))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(stage_w, stage_h));

                        // Top overlay header (multi-segment bar + sender + pause/mute/more)
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.set_width(stage_w - 28.0);

                                // Multi-segment progress bar
                                let seg_gap = 4.0_f32;
                                let total_w = ui.available_width();
                                let seg_w = ((total_w
                                    - seg_gap * (total_count.saturating_sub(1) as f32))
                                    / total_count.max(1) as f32)
                                    .max(8.0);
                                let (bars_r, _) = ui.allocate_exact_size(
                                    egui::vec2(total_w, 3.0),
                                    egui::Sense::hover(),
                                );
                                for s in 0..total_count {
                                    let sx = bars_r.left() + s as f32 * (seg_w + seg_gap);
                                    let track = egui::Rect::from_min_size(
                                        egui::pos2(sx, bars_r.top()),
                                        egui::vec2(seg_w, 3.0),
                                    );
                                    ui.painter().rect_filled(
                                        track,
                                        1.5,
                                        rgba_const(255, 255, 255, 64),
                                    );
                                    let fill_frac = if s < idx {
                                        1.0
                                    } else if s == idx {
                                        progress_frac
                                    } else {
                                        0.0
                                    };
                                    if fill_frac > 0.0 {
                                        let active_r = egui::Rect::from_min_size(
                                            track.min,
                                            egui::vec2(seg_w * fill_frac, 3.0),
                                        );
                                        ui.painter().rect_filled(active_r, 1.5, TEXT_BRIGHT);
                                    }
                                }

                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    draw_circle_avatar(
                                        ui,
                                        38.0,
                                        &st.name,
                                        avatar_textures.get(&st.sender_jid),
                                        None,
                                    );
                                    ui.add_space(8.0);
                                    ui.vertical(|ui| {
                                        ui.label(rich_semibold(&st.name, 14.5, TEXT_BRIGHT));
                                        ui.label(rich_regular(
                                            &st.timestamp_label,
                                            11.5,
                                            TEXT_SECONDARY,
                                        ));
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let _ = icon_button(
                                                ui,
                                                Icon::More,
                                                16.0,
                                                egui::vec2(30.0, 30.0),
                                                TEXT_PRIMARY,
                                                BG_HOVER_SUBTLE,
                                                "Opsi status belum didukung engine",
                                            );
                                            let _ = icon_button(
                                                ui,
                                                if viewer_state.muted {
                                                    Icon::VolumeOff
                                                } else {
                                                    Icon::Volume
                                                },
                                                16.0,
                                                egui::vec2(30.0, 30.0),
                                                TEXT_PRIMARY,
                                                BG_HOVER_SUBTLE,
                                                "Suara status belum diputar di viewer ini",
                                            );
                                            if icon_button(
                                                ui,
                                                if viewer_state.paused {
                                                    Icon::Play
                                                } else {
                                                    Icon::Pause
                                                },
                                                16.0,
                                                egui::vec2(30.0, 30.0),
                                                TEXT_PRIMARY,
                                                BG_HOVER_SUBTLE,
                                                if viewer_state.paused {
                                                    "Lanjutkan"
                                                } else {
                                                    "Jeda"
                                                },
                                            )
                                            .clicked()
                                            {
                                                viewer_state.paused = !viewer_state.paused;
                                            }
                                        },
                                    );
                                });
                            });

                        // 460x560 #1A1D1F canvas
                        let canvas_h = (stage_h - 76.0 - 56.0 - 78.0).clamp(240.0, 560.0);
                        let is_media = matches!(st.msg_type.as_str(), "image" | "video" | "gif");
                        let is_video = matches!(st.msg_type.as_str(), "video" | "gif");

                        egui::Frame::new()
                            .fill(BG_STATUS_CANVAS)
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(stage_w - 32.0, canvas_h - 24.0));
                                ui.centered_and_justified(|ui| {
                                    if let Some(tex) = media_textures.get(&st.id) {
                                        let tex_sz = tex.size_vec2();
                                        let max_w = (stage_w - 40.0).max(160.0);
                                        let max_h = (canvas_h - 40.0).max(160.0);
                                        let scale = (max_w / tex_sz.x.max(1.0))
                                            .min(max_h / tex_sz.y.max(1.0))
                                            .min(1.4);
                                        let disp = egui::vec2(tex_sz.x * scale, tex_sz.y * scale);
                                        if ui
                                            .add(
                                                egui::Image::new((tex.id(), disp))
                                                    .corner_radius(egui::CornerRadius::same(10))
                                                    .sense(egui::Sense::click()),
                                            )
                                            .clicked()
                                        {
                                            action = StatusViewerAction::OpenMedia {
                                                status_id: st.id.clone(),
                                            };
                                        }
                                    } else if is_media {
                                        ui.vertical_centered(|ui| {
                                            ui.spinner();
                                            ui.add_space(10.0);
                                            if ui
                                                .button(if is_video {
                                                    "Unduh & Putar Video"
                                                } else {
                                                    "Unduh & Buka Foto"
                                                })
                                                .clicked()
                                            {
                                                action = StatusViewerAction::OpenMedia {
                                                    status_id: st.id.clone(),
                                                };
                                            }
                                        });
                                    } else {
                                        egui::Frame::new()
                                            .fill(st.accent)
                                            .corner_radius(egui::CornerRadius::same(14))
                                            .inner_margin(egui::Margin::same(28))
                                            .show(ui, |ui| {
                                                ui.label(rich_semibold(
                                                    &st.caption,
                                                    22.0,
                                                    TEXT_BRIGHT,
                                                ));
                                            });
                                    }
                                });
                            });

                        // 56px #000000@0.75 caption bar
                        let clean_cap = st
                            .caption
                            .trim_start_matches("[Gambar]")
                            .trim_start_matches("[Video]")
                            .trim_start_matches("[GIF]")
                            .trim();
                        egui::Frame::new()
                            .fill(rgba_const(0, 0, 0, 191))
                            .inner_margin(egui::Margin::symmetric(18, 10))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(stage_w - 36.0, 36.0));
                                ui.centered_and_justified(|ui| {
                                    ui.label(rich_regular(clean_cap, 13.5, TEXT_PRIMARY));
                                });
                            });

                        // 460x76 #121415 footer with 372x44 "Ketik balasan..." pill + 44x44 Icon::Heart
                        egui::Frame::new()
                            .fill(BG_STATUS_FOOTER)
                            .inner_margin(egui::Margin::symmetric(16, 16))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(stage_w - 32.0, 44.0));
                                ui.horizontal(|ui| {
                                    egui::Frame::new()
                                        .fill(BG_STATUS_PILL)
                                        .corner_radius(egui::CornerRadius::same(22))
                                        .inner_margin(egui::Margin::symmetric(16, 10))
                                        .show(ui, |ui| {
                                            ui.set_width((stage_w - 92.0).max(200.0));
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(reply_draft)
                                                    .frame(false)
                                                    .font(font_regular(13.5))
                                                    .hint_text("Ketik balasan…")
                                                    .desired_width(ui.available_width()),
                                            );
                                            reply_has_focus = resp.has_focus();
                                            if resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                                && !reply_draft.trim().is_empty()
                                            {
                                                action = StatusViewerAction::SendReply {
                                                    sender_jid: st.sender_jid.clone(),
                                                    sender_name: st.name.clone(),
                                                    text: reply_draft.trim().to_string(),
                                                };
                                                reply_draft.clear();
                                            }
                                        });
                                    ui.add_space(8.0);
                                    let (hr, hresp) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().circle_filled(
                                        hr.center(),
                                        22.0,
                                        if hresp.hovered() {
                                            BG_SELECTED
                                        } else {
                                            BG_STATUS_PILL
                                        },
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Heart,
                                        egui::Rect::from_center_size(
                                            hr.center(),
                                            egui::vec2(20.0, 20.0),
                                        ),
                                        ACCENT_DANGER,
                                    );
                                    if hresp.on_hover_text("Kirim pesan hati ke pengirim (bukan reaksi status)").clicked() {
                                        action = StatusViewerAction::SendHeartReaction {
                                            sender_jid: st.sender_jid.clone(),
                                            sender_name: st.name.clone(),
                                        };
                                    }
                                });
                            });
                    });
            });
        });

    let dt = ctx.input(|i| i.unstable_dt);
    // Reduced-motion: status tidak berpindah otomatis dan tidak ada
    // repaint berkala; navigasi manual tetap bekerja.
    let status_reduced = crate::ui::anim::reduced_motion();
    let _ = step_status_timer(
        active_idx,
        statuses.len(),
        &mut viewer_state.elapsed_s,
        dt,
        viewer_state.paused || status_reduced,
        reply_has_focus,
    );
    if active_idx.is_some() && !viewer_state.paused && !reply_has_focus && !status_reduced {
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f6_03_status_timer_advances_after_five_seconds_and_respects_pause() {
        let mut idx = Some(0usize);
        let mut elapsed = 0.0_f32;
        // Paused never advances
        for _ in 0..30 {
            assert!(!step_status_timer(
                &mut idx,
                2,
                &mut elapsed,
                0.25,
                true,
                false
            ));
        }
        assert_eq!(idx, Some(0));

        // Active advances after 5.0 seconds
        let mut advanced = false;
        for _ in 0..25 {
            if step_status_timer(&mut idx, 2, &mut elapsed, 0.25, false, false) {
                advanced = true;
                break;
            }
        }
        assert!(advanced);
        assert_eq!(idx, Some(1));
    }
    #[test]
    fn status_sender_rows_group_per_sender() {
        // Issue 3: satu baris per pengirim; buka dari belum-dilihat
        // pertama; grup semua-dilihat terpisah.
        let mk = |id: &str, sender: &str, viewed: bool| StatusItem {
            id: id.into(),
            sender_jid: sender.into(),
            name: sender.into(),
            timestamp_label: String::new(),
            caption: String::new(),
            msg_type: "text".into(),
            media_path: None,
            accent: egui::Color32::BLACK,
            viewed,
        };
        // Urutan sesudah group_status_items: grup A lama->baru, lalu B.
        let items = vec![
            mk("a1", "a@s.whatsapp.net", true),
            mk("a2", "a@s.whatsapp.net", false),
            mk("a3", "a@s.whatsapp.net", false),
            mk("b1", "b@s.whatsapp.net", true),
        ];
        let rows = status_sender_rows(&items);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].count, 3);
        assert_eq!(rows[0].display_idx, 2);
        assert_eq!(rows[0].open_idx, 1);
        assert!(!rows[0].all_viewed);
        assert_eq!(rows[1].count, 1);
        assert!(rows[1].all_viewed);
        assert_eq!(rows[1].open_idx, 3);
    }
}
