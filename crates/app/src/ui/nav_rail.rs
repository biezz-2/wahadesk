use crate::theme::*;
use crate::ui::avatar::paint_circle_avatar;
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::NavTab;
use eframe::egui;
use wahadesk_core::EngineHealth;

pub enum NavRailAction {
    None,
    SelectTab(NavTab),
    OpenMediaHub,
    ClickAssistant,
    ToggleProfilePopover(egui::Pos2),
}

pub struct NavRailParams<'a> {
    pub active_tab: NavTab,
    pub total_unread: u32,
    pub unviewed_status_count: usize,
    pub channels_count: usize,
    pub archived_count: usize,
    pub account_name: &'a str,
    pub account_photo: Option<&'a egui::TextureHandle>,
    pub engine_health: &'a EngineHealth,
    pub show_assistant_icon: bool,
    pub assistant_enabled: bool,
    pub show_calls_tab: bool,
    pub profile_popover_open: bool,
}

/// Col 1 — Left Navigation Rail (`64 x 900`, bg `#1D1F1F`, right border `1px #FFFFFF@0.10`) — F3-07, F3-08, D1, D6
pub fn render_nav_rail(ctx: &egui::Context, params: &NavRailParams<'_>) -> NavRailAction {
    let mut action = NavRailAction::None;

    egui::SidePanel::left("figcraft_nav_rail")
        .resizable(false)
        .exact_width(NAV_RAIL_W)
        .frame(
            egui::Frame::new()
                .fill(BG_NAV_RAIL)
                .inner_margin(egui::Margin::same(12)),
        )
        .show(ctx, |ui| {
            // Right subtle 1px border (#FFFFFF@0.10)
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(panel_rect.right() + 11.5, panel_rect.top() - 12.0),
                    egui::pos2(panel_rect.right() + 11.5, panel_rect.bottom() + 12.0),
                ],
                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
            );

            ui.vertical_centered(|ui| {
                // Top Group (40x40 buttons, gap 6)
                if rail_icon_btn(
                    ui,
                    Icon::Chat,
                    "Chat",
                    params.active_tab == NavTab::Chats,
                    if params.total_unread > 0 {
                        Some(if params.total_unread > 99 {
                            "99+".to_string()
                        } else {
                            params.total_unread.to_string()
                        })
                    } else {
                        None
                    },
                    false,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Chats);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Status,
                    "Status",
                    params.active_tab == NavTab::Status,
                    None,
                    params.unviewed_status_count > 0,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Status);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Channels,
                    "Saluran",
                    params.active_tab == NavTab::Channels,
                    None,
                    params.channels_count > 0,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Channels);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Communities,
                    "Komunitas",
                    params.active_tab == NavTab::Communities,
                    None,
                    false,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Communities);
                }

                // D6: Calls tab ONLY visible when calls feature & capability are active
                if params.show_calls_tab {
                    ui.add_space(6.0);
                    if rail_icon_btn(
                        ui,
                        Icon::Phone,
                        "Panggilan",
                        params.active_tab == NavTab::Calls,
                        None,
                        false,
                        None,
                    ) {
                        action = NavRailAction::SelectTab(NavTab::Calls);
                    }
                }

                // F3-08 & D2: Assistant Ring at Meta AI slot (hideable in Settings)
                if params.show_assistant_icon {
                    ui.add_space(6.0);
                    let tip = if params.assistant_enabled {
                        "Asisten WahaDesk"
                    } else {
                        "Asisten WahaDesk (Nonaktif — klik untuk aktivasi)"
                    };
                    let ring_tint = if params.assistant_enabled {
                        ACCENT_BLUE
                    } else {
                        egui::Color32::from_rgb(0x4C, 0x9B, 0xC8)
                    };
                    if rail_icon_btn(
                        ui,
                        Icon::Assistant,
                        tip,
                        params.active_tab == NavTab::Assistant,
                        None,
                        false,
                        Some(ring_tint),
                    ) {
                        action = NavRailAction::ClickAssistant;
                    }
                }

                ui.add_space(8.0);
                // 28x1 subtle divider
                let (div_r, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 1.0), egui::Sense::hover());
                ui.painter().rect_filled(div_r, 0.0, BORDER_SUBTLE);
                ui.add_space(8.0);

                if rail_icon_btn(
                    ui,
                    Icon::Archive,
                    "Diarsipkan",
                    params.active_tab == NavTab::Archived,
                    if params.archived_count > 0 {
                        Some(params.archived_count.to_string())
                    } else {
                        None
                    },
                    false,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Archived);
                }
            });

            // Bottom Group: Media Hub, Setelan, Avatar 26x26 + permanent engine status dot (D1, F3-07)
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                let (av_rect, av_resp) =
                    ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
                if av_resp.hovered() || params.profile_popover_open {
                    ui.painter()
                        .circle_filled(av_rect.center(), 20.0, NAV_ACTIVE_BG);
                }
                paint_circle_avatar(
                    ui,
                    av_rect.center(),
                    26.0,
                    params.account_name,
                    params.account_photo,
                    None,
                );

                // D1 / F4-19: Permanent health indicator dot on avatar rail
                let dot_color = match params.engine_health {
                    EngineHealth::Healthy => ACCENT_GREEN,
                    EngineHealth::Connecting
                    | EngineHealth::Reconnecting { .. }
                    | EngineHealth::Syncing { .. } => egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                    EngineHealth::Offline
                    | EngineHealth::LoggedOut
                    | EngineHealth::TemporaryBan { .. }
                    | EngineHealth::EngineCrashed => ACCENT_DANGER,
                };
                let dot_pos = egui::pos2(av_rect.center().x + 10.0, av_rect.center().y + 10.0);
                ui.painter().circle_filled(dot_pos, 5.5, BG_NAV_RAIL);
                ui.painter().circle_filled(dot_pos, 4.0, dot_color);

                if av_resp
                    .on_hover_text("Profil, Multi-Akun & Status Koneksi")
                    .clicked()
                {
                    action = NavRailAction::ToggleProfilePopover(av_rect.right_bottom());
                }

                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Settings,
                    "Setelan",
                    params.active_tab == NavTab::Settings,
                    None,
                    false,
                    None,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Settings);
                }

                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Media,
                    "Media, Dokumen & Tautan",
                    false,
                    None,
                    false,
                    None,
                ) {
                    action = NavRailAction::OpenMediaHub;
                }
            });
        });

    action
}

fn rail_icon_btn(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    active: bool,
    badge: Option<String>,
    dot: bool,
    custom_tint: Option<egui::Color32>,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
    if active {
        ui.painter()
            .circle_filled(rect.center(), 20.0, NAV_ACTIVE_BG);
    } else if resp.hovered() {
        ui.painter()
            .circle_filled(rect.center(), 20.0, BG_HOVER_SUBTLE);
    }

    let color = custom_tint.unwrap_or(if active { TEXT_BRIGHT } else { ICON_MUTED });
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
    paint_icon(ui, icon, icon_rect, color);

    if let Some(b) = badge {
        let badge_pos = egui::pos2(rect.right() - 8.0, rect.top() + 8.0);
        let badge_w = if b.len() > 2 { 22.0 } else { 18.0 };
        let badge_rect = egui::Rect::from_center_size(badge_pos, egui::vec2(badge_w, 18.0));
        ui.painter().rect_filled(badge_rect, 9.0, ACCENT_GREEN);
        ui.painter().text(
            badge_pos,
            egui::Align2::CENTER_CENTER,
            b,
            font_bold(10.0),
            egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
        );
    } else if dot {
        let dot_pos = egui::pos2(rect.right() - 9.0, rect.top() + 9.0);
        ui.painter().circle_filled(dot_pos, 4.5, ACCENT_GREEN);
    }

    resp.on_hover_text(tooltip).clicked()
}
