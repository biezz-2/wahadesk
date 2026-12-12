use crate::theme::*;
use crate::ui::icons::{paint_icon, Icon};
use eframe::egui;
use wahadesk_core::EngineHealth;

pub enum StatusBannerAction {
    None,
    RetryNow,
    Relink,
    LearnMoreBan,
    RestartEngine,
}

/// F4-18 (L26): Determines whether the connection banner should be rendered,
/// enforcing a 2-second flicker guard on transient `Connecting`/`Reconnecting` states.
pub fn should_show_status_banner(
    health: &EngineHealth,
    unhealthy_since: Option<f64>,
    now_secs: f64,
) -> bool {
    match health {
        EngineHealth::Healthy => false,
        EngineHealth::Connecting | EngineHealth::Reconnecting { .. } => unhealthy_since
            .map(|t0| (now_secs - t0) >= 2.0)
            .unwrap_or(false),
        EngineHealth::Syncing { .. }
        | EngineHealth::Offline
        | EngineHealth::LoggedOut
        | EngineHealth::TemporaryBan { .. }
        | EngineHealth::EngineCrashed => true,
    }
}

/// Returns `(message_text, optional_action_button_label, is_danger)` for each non-healthy state (F4-18).
pub fn status_banner_copy(health: &EngineHealth) -> Option<(String, Option<&'static str>, bool)> {
    match health {
        EngineHealth::Healthy => None,
        EngineHealth::Connecting => Some(("Menyambungkan…".to_string(), None, false)),
        EngineHealth::Reconnecting { next_in_s, .. } => Some((
            format!("Koneksi terputus. Mencoba lagi dalam {next_in_s} dtk"),
            Some("Coba sekarang"),
            false,
        )),
        EngineHealth::Syncing { progress_pct } => {
            let txt = match progress_pct {
                Some(pct) => format!("Menyinkronkan pesan ({pct}%)"),
                None => "Menyinkronkan pesan…".to_string(),
            };
            Some((txt, None, false))
        }
        EngineHealth::Offline => Some((
            "Tidak ada internet. Pesan belum bisa dikirim".to_string(),
            Some("Coba lagi"),
            true,
        )),
        EngineHealth::LoggedOut => Some((
            "Perangkat tidak lagi tertaut".to_string(),
            Some("Tautkan ulang"),
            true,
        )),
        EngineHealth::TemporaryBan { until } => {
            let txt = match until {
                Some(ts) => {
                    let until_str = chrono::Local::now()
                        .timezone()
                        .from_utc_datetime(
                            &chrono::DateTime::from_timestamp(*ts, 0)
                                .map(|dt| dt.naive_utc())
                                .unwrap_or_default(),
                        )
                        .format("%d/%m %H:%M")
                        .to_string();
                    format!("Akun dibatasi sementara oleh WhatsApp (sampai {until_str})")
                }
                None => "Akun dibatasi sementara oleh WhatsApp".to_string(),
            };
            Some((txt, Some("Pelajari"), true))
        }
        EngineHealth::EngineCrashed => Some((
            "Mesin WahaDesk berhenti".to_string(),
            Some("Nyalakan ulang"),
            true,
        )),
    }
}

use chrono::TimeZone;

/// Renders the 60px bottom status banner inside Column 2 (replaces the old Windows promo banner, D1 / F4-18 / L26).
pub fn render_status_banner(
    ui: &mut egui::Ui,
    health: &EngineHealth,
    unhealthy_since: Option<f64>,
    now_secs: f64,
) -> StatusBannerAction {
    if !should_show_status_banner(health, unhealthy_since, now_secs) {
        return StatusBannerAction::None;
    }
    let Some((msg, btn_label, is_danger)) = status_banner_copy(health) else {
        return StatusBannerAction::None;
    };

    let mut action = StatusBannerAction::None;
    let fill = if is_danger {
        egui::Color32::from_rgb(0x2A, 0x1C, 0x1E)
    } else {
        BG_ELEVATED
    };
    let stroke_color = if is_danger {
        ACCENT_DANGER
    } else {
        BORDER_MENU
    };
    let accent_color = if is_danger {
        ACCENT_DANGER
    } else if matches!(health, EngineHealth::Syncing { .. }) {
        ACCENT_BLUE
    } else {
        egui::Color32::from_rgb(0xFF, 0xD2, 0x79)
    };

    egui::Frame::new()
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(12))
        .stroke(egui::Stroke::new(1.0_f32, stroke_color))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(BOTTOM_BANNER_H - 22.0);
            ui.horizontal(|ui| {
                let (dot_r, _) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                if matches!(
                    health,
                    EngineHealth::Syncing { .. } | EngineHealth::Connecting
                ) {
                    paint_icon(ui, Icon::Refresh, dot_r, accent_color);
                } else {
                    ui.painter()
                        .circle_filled(dot_r.center(), 5.0, accent_color);
                }
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(rich_medium(msg, 12.0, TEXT_PRIMARY))
                        .wrap()
                        .selectable(false),
                );
                if let Some(lbl) = btn_label {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_color = if matches!(health, EngineHealth::TemporaryBan { .. }) {
                            ACCENT_BLUE
                        } else {
                            ACCENT_GREEN
                        };
                        if ui
                            .add(
                                egui::Button::new(rich_semibold(lbl, 12.0, btn_color)).frame(false),
                            )
                            .clicked()
                        {
                            action = match health {
                                EngineHealth::Reconnecting { .. } | EngineHealth::Offline => {
                                    StatusBannerAction::RetryNow
                                }
                                EngineHealth::LoggedOut => StatusBannerAction::Relink,
                                EngineHealth::TemporaryBan { .. } => {
                                    StatusBannerAction::LearnMoreBan
                                }
                                EngineHealth::EngineCrashed => StatusBannerAction::RestartEngine,
                                _ => StatusBannerAction::None,
                            };
                        }
                    });
                }
            });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_states_respect_two_second_flicker_delay() {
        assert!(!should_show_status_banner(
            &EngineHealth::Healthy,
            Some(0.0),
            10.0
        ));
        assert!(!should_show_status_banner(
            &EngineHealth::Connecting,
            Some(10.0),
            11.5
        ));
        assert!(should_show_status_banner(
            &EngineHealth::Connecting,
            Some(10.0),
            12.1
        ));
        assert!(!should_show_status_banner(
            &EngineHealth::Reconnecting {
                attempt: 1,
                next_in_s: 3
            },
            Some(5.0),
            6.8
        ));
        assert!(should_show_status_banner(
            &EngineHealth::Reconnecting {
                attempt: 1,
                next_in_s: 3
            },
            Some(5.0),
            7.2
        ));
        // Severe states show immediately without waiting 2 seconds
        assert!(should_show_status_banner(
            &EngineHealth::Offline,
            Some(10.0),
            10.0
        ));
        assert!(should_show_status_banner(
            &EngineHealth::EngineCrashed,
            None,
            0.0
        ));
    }

    #[test]
    fn all_non_healthy_variants_produce_expected_copy() {
        let states = [
            EngineHealth::Connecting,
            EngineHealth::Reconnecting {
                attempt: 2,
                next_in_s: 5,
            },
            EngineHealth::Syncing {
                progress_pct: Some(64),
            },
            EngineHealth::Offline,
            EngineHealth::LoggedOut,
            EngineHealth::TemporaryBan { until: None },
            EngineHealth::EngineCrashed,
        ];
        for st in states {
            let (msg, _, _) = status_banner_copy(&st).expect("non-healthy state must have banner");
            assert!(!msg.is_empty());
        }
        assert!(status_banner_copy(&EngineHealth::Healthy).is_none());
    }
}
