use crate::theme::*;
use crate::ui::icons::{inline_icon, paint_icon, Icon};
use eframe::egui;

pub enum LoginAction {
    None,
    RefreshQr,
    OpenRemoteSettings,
    CancelToChats,
}

/// Screen 1: WhatsApp Web — Login (Light Mode 1440x900)
/// Exact FigCraft layout:
/// - Canvas: #FCF5EB
/// - Top Header: 64px, pad [16, 40], Brand Lockup (32x32 green emblem + "WahaDesk")
/// - Center Wrapper: vertical gap 24px
///   - Download Promo Card: 880x90, #FFFFFF, 1px #111B21 border, radius 25
///   - Main Login Card: 880x364, #FFFFFF, 1px #111B21 border, radius 25, pad [44, 52], gap 48
///     - Left: "Scan to log in" + Steps 1-2-3 circular outlined badges + "Stay logged in on this device" + "Gunakan WAHA Remote >"
///     - Right: 228x228 QR box + Refresh / Kembali buttons
///   - Login Footer: E2EE lock caption
pub fn render_login_screen(
    ui: &mut egui::Ui,
    session_name: &str,
    qr_texture: Option<&egui::TextureHandle>,
    stay_logged_in: &mut bool,
    has_other_connected: bool,
) -> LoginAction {
    let mut action = LoginAction::None;

    egui::Frame::new()
        .fill(LOGIN_BG)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());

            // 1. Login Top Header (64px)
            egui::Frame::new()
                .fill(LOGIN_BG)
                .inner_margin(egui::Margin::symmetric(40, 16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(32.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(32.0, 32.0),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .circle_filled(rect.center(), 16.0, ACCENT_GREEN);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "W",
                            egui::FontId::proportional(17.0),
                            egui::Color32::WHITE,
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("WahaDesk")
                                .strong()
                                .size(20.0)
                                .color(ACCENT_GREEN),
                        );

                        if has_other_connected {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Kembali ke Chat")
                                                    .size(13.0)
                                                    .color(LOGIN_TEXT),
                                            )
                                            .fill(LOGIN_CARD)
                                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                            .corner_radius(egui::CornerRadius::same(18))
                                            .min_size(egui::vec2(144.0, 36.0)),
                                        )
                                        .clicked()
                                    {
                                        action = LoginAction::CancelToChats;
                                    }
                                },
                            );
                        }
                    });
                });

            // 2. Center Wrapper
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        let card_w = (ui.available_width() - 80.0).clamp(620.0, 880.0);

                        // Download / Embedded Info Promo Card (880x90)
                        egui::Frame::new()
                            .fill(LOGIN_CARD)
                            .corner_radius(egui::CornerRadius::same(25))
                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                            .inner_margin(egui::Margin::symmetric(32, 20))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 64.0);
                                ui.horizontal(|ui| {
                                    let (ic, _) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        ic.center(),
                                        22.0,
                                        egui::Color32::from_rgb(0xE7, 0xFC, 0xE3),
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Desktop,
                                        egui::Rect::from_center_size(
                                            ic.center(),
                                            egui::vec2(22.0, 22.0),
                                        ),
                                        LOGIN_TEXT,
                                    );
                                    ui.add_space(14.0);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new("WahaDesk Desktop Native")
                                                .strong()
                                                .size(16.0)
                                                .color(LOGIN_TEXT),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                "Terhubung langsung secara lokal tanpa Docker, atau gunakan server WAHA Remote.",
                                            )
                                            .size(13.0)
                                            .color(LOGIN_SUBTEXT),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("WAHA Remote")
                                                            .strong()
                                                            .size(13.0)
                                                            .color(LOGIN_TEXT),
                                                    )
                                                    .fill(ACCENT_GREEN)
                                                    .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                                    .corner_radius(egui::CornerRadius::same(22))
                                                    .min_size(egui::vec2(148.0, 44.0)),
                                                )
                                                .clicked()
                                            {
                                                action = LoginAction::OpenRemoteSettings;
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(24.0);

                        // Main Login Card (880x364)
                        egui::Frame::new()
                            .fill(LOGIN_CARD)
                            .corner_radius(egui::CornerRadius::same(25))
                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                            .inner_margin(egui::Margin::symmetric(52, 44))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 104.0);
                                ui.set_min_height(276.0);

                                ui.horizontal_top(|ui| {
                                    // Left column: heading + steps 1-2-3
                                    ui.vertical(|ui| {
                                        let left_w = (card_w - 104.0 - 276.0).max(260.0);
                                        ui.set_width(left_w);

                                        ui.label(
                                            egui::RichText::new("Scan to log in")
                                                .size(30.0)
                                                .color(LOGIN_TEXT),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Sesi: {session_name} • Hubungkan WhatsApp Anda"
                                            ))
                                            .size(13.5)
                                            .color(LOGIN_SUBTEXT),
                                        );
                                        ui.add_space(22.0);

                                        let steps = [
                                            ("1", "Buka WhatsApp di telepon Anda"),
                                            (
                                                "2",
                                                "Ketuk Menu (⋮) di Android, atau Pengaturan di iPhone",
                                            ),
                                            (
                                                "3",
                                                "Ketuk Perangkat tertaut, lalu Tautkan perangkat dan arahkan ke QR ini",
                                            ),
                                        ];
                                        for (num, text) in steps {
                                            ui.horizontal(|ui| {
                                                let (r, _) = ui.allocate_exact_size(
                                                    egui::vec2(24.0, 24.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().circle_stroke(
                                                    r.center(),
                                                    11.0_f32,
                                                    egui::Stroke::new(
                                                        1.2_f32,
                                                        egui::Color32::from_rgb(0x86, 0x96, 0xA0),
                                                    ),
                                                );
                                                ui.painter().text(
                                                    r.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    num,
                                                    egui::FontId::proportional(12.0),
                                                    LOGIN_TEXT,
                                                );
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(text)
                                                            .size(15.0)
                                                            .color(LOGIN_TEXT),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                            ui.add_space(12.0);
                                        }

                                        ui.add_space(12.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(
                                                        "Gunakan WAHA Remote (HTTPS)  >",
                                                    )
                                                    .size(13.5)
                                                    .color(ACCENT_TEAL),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            action = LoginAction::OpenRemoteSettings;
                                        }
                                    });

                                    ui.add_space(40.0);

                                    // Right column: 228x228 QR box
                                    ui.vertical_centered(|ui| {
                                        if let Some(tex) = qr_texture {
                                            egui::Frame::new()
                                                .fill(egui::Color32::WHITE)
                                                .corner_radius(egui::CornerRadius::same(12))
                                                .stroke(egui::Stroke::new(
                                                    1.0_f32,
                                                    egui::Color32::from_rgb(0xE2, 0xE6, 0xEA),
                                                ))
                                                .inner_margin(egui::Margin::same(8))
                                                .show(ui, |ui| {
                                                    ui.image((
                                                        tex.id(),
                                                        egui::vec2(240.0, 240.0),
                                                    ));
                                                });
                                        } else {
                                            egui::Frame::new()
                                                .fill(egui::Color32::from_rgb(0xF5, 0xF7, 0xF8))
                                                .corner_radius(egui::CornerRadius::same(12))
                                                .inner_margin(egui::Margin::same(12))
                                                .show(ui, |ui| {
                                                    ui.set_min_size(egui::vec2(228.0, 228.0));
                                                    ui.centered_and_justified(|ui| {
                                                        ui.vertical_centered(|ui| {
                                                            ui.spinner();
                                                            ui.add_space(8.0);
                                                            ui.label(
                                                                egui::RichText::new("Memuat QR...")
                                                                    .size(13.0)
                                                                    .color(LOGIN_SUBTEXT),
                                                            );
                                                        });
                                                    });
                                                });
                                        }

                                        ui.add_space(12.0);
                                        ui.checkbox(
                                            stay_logged_in,
                                            egui::RichText::new("Stay logged in on this device")
                                                .size(13.0)
                                                .color(LOGIN_TEXT),
                                        );
                                        ui.add_space(10.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("↻ Segarkan QR")
                                                        .size(12.5)
                                                        .color(LOGIN_TEXT),
                                                )
                                                .fill(egui::Color32::from_rgb(0xF0, 0xF2, 0xF5))
                                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0xD1, 0xD7, 0xDB)))
                                                .corner_radius(egui::CornerRadius::same(17))
                                                .min_size(egui::vec2(138.0, 34.0)),
                                            )
                                            .clicked()
                                        {
                                            action = LoginAction::RefreshQr;
                                        }
                                    });
                                });
                            });

                        ui.add_space(24.0);

                        // Login Footer
                        ui.horizontal(|ui| {
                            inline_icon(ui, Icon::Lock, 13.0, LOGIN_SUBTEXT);
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(
                                    "Pesan pribadi Anda terenkripsi secara end-to-end",
                                )
                                .size(12.5)
                                .color(LOGIN_SUBTEXT),
                            );
                        });
                        ui.add_space(28.0);
                    });
                });
        });

    action
}

/// Screen 2: WhatsApp Web — Loading (Sinkronisasi)
/// Exact FigCraft layout:
/// - Canvas: #161717
/// - Center stack (420x260, gap 18):
///   - WA Logo Mark (56x56, #2A2F32, circle/rounded)
///   - Progress Track (340x4, #2A2F32 track, #21C063 animated bar)
///   - Title "WahaDesk" (#E9EDEF, 18px)
///   - E2EE row (Lock icon + "Terenkripsi secara end-to-end")
///   - Sync Subtitle (#8696A0, 13px)
pub fn render_loading_screen(ui: &mut egui::Ui, subtitle: &str) {
    let time = ui.input(|i| i.time) as f32;
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));

    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    // WA Logo Mark (56x56, #2A2F32)
                    let (logo_rect, _) =
                        ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(logo_rect.center(), 28.0, BG_SELECTED);
                    ui.painter().text(
                        logo_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "W",
                        egui::FontId::proportional(26.0),
                        ACCENT_GREEN,
                    );

                    ui.add_space(22.0);

                    // Progress Track (340x4, #2A2F32) + Animated #21C063 fill
                    let (track_rect, _) =
                        ui.allocate_exact_size(egui::vec2(340.0, 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(track_rect, 2.0, BG_SELECTED);
                    let frac = (time * 0.45) % 1.0;
                    let bar_w = 110.0;
                    let start_x = track_rect.left() + frac * (track_rect.width() + bar_w) - bar_w;
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2(start_x.max(track_rect.left()), track_rect.top()),
                        egui::pos2(
                            (start_x + bar_w).min(track_rect.right()),
                            track_rect.bottom(),
                        ),
                    );
                    if bar_rect.width() > 0.0 {
                        ui.painter().rect_filled(bar_rect, 2.0, ACCENT_GREEN);
                    }

                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new("WahaDesk")
                            .strong()
                            .size(18.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        inline_icon(ui, Icon::Lock, 13.0, TEXT_SECONDARY);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Terenkripsi secara end-to-end")
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(subtitle)
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                });
            });
        });
}
