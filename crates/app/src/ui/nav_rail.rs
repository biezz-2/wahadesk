use crate::theme::*;
use crate::ui::anim::{anim_bool, anim_hover, fade, lerp_color, DUR_TAB};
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
    DisabledFeature(&'static str),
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
    pub calls_enabled: bool,
    pub profile_popover_open: bool,
    pub is_demo: bool,
}

/// Col 1 — Left Navigation Rail (`64 x 900`, bg `#1D1F1F`, right border `1px #FFFFFF@0.10`) — F3-07, F3-08, D1, D6
///
/// Urutan rail WhatsApp 2026: Chat, Panggilan, Status, Saluran,
/// Komunitas, divider, Asisten, lalu di bawah Media, Setelan, profil.
/// Panggilan/Asisten selalu tampil agar dapat ditemukan; bila fitur
/// nonaktif/disembunyikan, ikon redup + tooltip jujur dan klik memberi
/// banner penjelasan (bukan hilang diam-diam, bukan pura-pura aktif).
/// Arsip TIDAK lagi di rail: aksesnya lewat baris "Diarsipkan" di daftar
/// chat. `NavTab::Archived` dan `NavRailParams::archived_count` sengaja
/// dipertahankan (enum/field milik koordinator & pemanggil di app_state)
/// agar tidak ada perubahan signature; field itu kini tidak dirender.
pub fn render_nav_rail(ctx: &egui::Context, params: &NavRailParams<'_>) -> NavRailAction {
    let mut action = NavRailAction::None;
    // Lihat catatan D5 di atas: hitungan arsip tidak lagi ditampilkan di rail.
    let _ = params.archived_count;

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
                if params.is_demo {
                    // Badge Demo permanen: data sintetis tidak boleh
                    // dikira akun WhatsApp nyata.
                    let (badge_rect, _) =
                        ui.allocate_exact_size(egui::vec2(40.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        badge_rect,
                        egui::CornerRadius::same(9),
                        ACCENT_DANGER,
                    );
                    ui.painter().text(
                        badge_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Demo",
                        crate::theme::font_semibold(10.0),
                        TEXT_BRIGHT,
                    );
                    ui.add_space(8.0);
                }
                // Top Group (40x40 buttons, gap 6) -- urutan WhatsApp 2026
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

                // Panggilan tepat setelah Chat. Selalu tampil; nonaktif
                // (flag/engine belum mendukung) = redup + banner jujur.
                if rail_icon_btn_ex(
                    ui,
                    Icon::Phone,
                    if params.show_calls_tab {
                        "Panggilan"
                    } else {
                        "Panggilan (belum tersedia)"
                    },
                    params.active_tab == NavTab::Calls,
                    None,
                    false,
                    None,
                    params.show_calls_tab,
                ) {
                    action = if params.show_calls_tab {
                        NavRailAction::SelectTab(NavTab::Calls)
                    } else {
                        NavRailAction::DisabledFeature(
                            "Panggilan belum tersedia: fitur panggilan nonaktif atau engine tidak mendukung panggilan.",
                        )
                    };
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

                // Divider 28px sebelum Asisten (slot Meta AI di WhatsApp).
                ui.add_space(8.0);
                let (div_r, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 1.0), egui::Sense::hover());
                ui.painter().rect_filled(div_r, 0.0, BORDER_SUBTLE);
                ui.add_space(8.0);

                // Tab panggilan selalu terlihat; nonaktif jujur
                // (redup + tooltip alasan) bila engine belum
                // mendukungnya di luar mode demo.
                if params.show_calls_tab {
                    ui.add_space(6.0);
                    if params.calls_enabled {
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
                    } else {
                        rail_icon_btn_disabled(
                            ui,
                            Icon::Phone,
                            "Panggilan belum didukung engine",
                        );
                    }
                }

                ui.add_space(6.0);
                // Asisten selalu tampil agar dapat ditemukan, termasuk
                // saat ikonnya disembunyikan di Setelan (redup + jujur).
                {
                    let tip = if !params.show_assistant_icon {
                        "Asisten WahaDesk (disembunyikan di Setelan)"
                    } else if params.assistant_enabled {
                        "Asisten WahaDesk"
                    } else {
                        "Asisten WahaDesk (Nonaktif - klik untuk aktivasi)"
                    };
                    let ring_tint = if params.assistant_enabled && params.show_assistant_icon {
                        ACCENT_BLUE
                    } else {
                        egui::Color32::from_rgb(0x4C, 0x9B, 0xC8)
                    };
                    if rail_icon_btn_ex(
                        ui,
                        Icon::Assistant,
                        tip,
                        params.active_tab == NavTab::Assistant,
                        None,
                        false,
                        Some(ring_tint),
                        params.show_assistant_icon,
                    ) {
                        action = if params.show_assistant_icon {
                            NavRailAction::ClickAssistant
                        } else {
                            NavRailAction::DisabledFeature(
                                "Ikon Asisten sedang disembunyikan. Aktifkan kembali lewat Setelan.",
                            )
                        };
                    }
                }

                // D5: tidak ada item Arsip di rail — baris "Diarsipkan" di
                // daftar chat adalah satu-satunya pintu masuk arsip.
            });

            // Bottom Group: Media Hub, Setelan, Avatar 26x26 + permanent engine status dot (D1, F3-07)
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                let (av_rect, av_resp) =
                    ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
                let av_t = anim_hover(
                    ui.ctx(),
                    av_resp.id.with("wahadesk_rail_profile_hover"),
                    av_resp.hovered() || params.profile_popover_open,
                );
                if av_t > 0.01 {
                    ui.painter()
                        .circle_filled(av_rect.center(), 20.0, fade(NAV_ACTIVE_BG, av_t));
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

fn rail_icon_btn_disabled(ui: &mut egui::Ui, icon: Icon, tooltip: &str) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
    paint_icon(ui, icon, icon_rect, fade(ICON_MUTED, 0.45));
    resp.on_hover_text(tooltip);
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
    rail_icon_btn_ex(ui, icon, tooltip, active, badge, dot, custom_tint, true)
}

#[allow(clippy::too_many_arguments)]
fn rail_icon_btn_ex(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    active: bool,
    badge: Option<String>,
    dot: bool,
    custom_tint: Option<egui::Color32>,
    enabled: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
    // Fase 4/5: latar aktif (putih 10%) crossfade antar item selama
    // DUR_TAB, hover masuk 90/keluar 150 ms, warna ikon ikut bertransisi.
    let active_t = anim_bool(
        ui.ctx(),
        resp.id.with("wahadesk_rail_active"),
        active,
        DUR_TAB,
    );
    let hover_t = anim_hover(
        ui.ctx(),
        resp.id.with("wahadesk_rail_hover"),
        resp.hovered(),
    );
    if hover_t > 0.01 && active_t < 0.99 {
        ui.painter().circle_filled(
            rect.center(),
            20.0,
            fade(BG_HOVER_SUBTLE, hover_t * (1.0 - active_t)),
        );
    }
    if active_t > 0.01 {
        ui.painter()
            .circle_filled(rect.center(), 20.0, fade(NAV_ACTIVE_BG, active_t));
    }

    // Nonaktif #959595, terpilih putih #FAFAFA (TEXT_BRIGHT).
    let color = custom_tint.unwrap_or_else(|| lerp_color(ICON_MUTED, TEXT_BRIGHT, active_t));
    let color = if enabled { color } else { fade(color, 0.55) };
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0));
    paint_icon(ui, icon, icon_rect, color);

    let a11y_label = match &badge {
        Some(b) => format!("{tooltip} ({b})"),
        None => tooltip.to_string(),
    };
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

    crate::ui::responsive::a11y(&resp, egui::WidgetType::Button, a11y_label, Some(active));
    crate::ui::responsive::focus_ring(ui, &resp, 20.0, 0.0);
    resp.on_hover_text(tooltip).clicked()
}
