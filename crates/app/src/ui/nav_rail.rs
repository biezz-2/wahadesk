use crate::theme::*;
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::NavTab;
use eframe::egui;

pub enum NavRailAction {
    None,
    SelectTab(NavTab),
    OpenMediaHub,
}

/// Col 1 - Left Navigation Rail (64 x 900, bg #1D1F1F, right border rgba(255,255,255,0.10))
#[allow(clippy::too_many_arguments)]
pub fn render_nav_rail(
    ctx: &egui::Context,
    active_tab: NavTab,
    total_unread: u32,
    unviewed_status_count: usize,
    channels_count: usize,
    archived_count: usize,
    account_initial: &str,
) -> NavRailAction {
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
            // Right subtle 1px border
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
                    active_tab == NavTab::Chats,
                    if total_unread > 0 {
                        Some(if total_unread > 99 {
                            "99+".to_string()
                        } else {
                            total_unread.to_string()
                        })
                    } else {
                        None
                    },
                    false,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Chats);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Status,
                    "Status",
                    active_tab == NavTab::Status,
                    None,
                    unviewed_status_count > 0,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Status);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Channels,
                    "Saluran",
                    active_tab == NavTab::Channels,
                    None,
                    channels_count > 0,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Channels);
                }
                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Communities,
                    "Komunitas",
                    active_tab == NavTab::Communities,
                    None,
                    false,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Communities);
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
                    active_tab == NavTab::Archived,
                    if archived_count > 0 {
                        Some(archived_count.to_string())
                    } else {
                        None
                    },
                    false,
                ) {
                    action = NavRailAction::SelectTab(NavTab::Archived);
                }
            });

            // Bottom Group: Media Hub, Setelan, Avatar Anda
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                // Avatar Anda (40x40 container, 26x26 avatar)
                let (av_rect, av_resp) =
                    ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
                if av_resp.hovered() || active_tab == NavTab::Settings {
                    ui.painter()
                        .circle_filled(av_rect.center(), 20.0, NAV_ACTIVE_BG);
                }
                ui.painter().circle_filled(
                    av_rect.center(),
                    13.0,
                    egui::Color32::from_rgb(0x35, 0x27, 0x1E),
                );
                ui.painter().text(
                    av_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    account_initial,
                    egui::FontId::proportional(11.5),
                    egui::Color32::from_rgb(0xDB, 0xA6, 0x85),
                );
                if av_resp.on_hover_text("Profil & Akun").clicked() {
                    action = NavRailAction::SelectTab(NavTab::Settings);
                }

                ui.add_space(6.0);

                if rail_icon_btn(
                    ui,
                    Icon::Settings,
                    "Setelan",
                    active_tab == NavTab::Settings,
                    None,
                    false,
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
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
    if active {
        ui.painter()
            .circle_filled(rect.center(), 20.0, NAV_ACTIVE_BG);
    } else if resp.hovered() {
        ui.painter()
            .circle_filled(rect.center(), 20.0, BG_HOVER_SUBTLE);
    }

    let color = if active { TEXT_BRIGHT } else { ICON_MUTED };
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
            egui::FontId::proportional(10.0),
            egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
        );
    } else if dot {
        let dot_pos = egui::pos2(rect.right() - 9.0, rect.top() + 9.0);
        ui.painter().circle_filled(dot_pos, 4.5, ACCENT_GREEN);
    }

    resp.on_hover_text(tooltip).clicked()
}
