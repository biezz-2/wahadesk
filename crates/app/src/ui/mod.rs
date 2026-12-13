pub mod anim;
pub mod archived_view;
pub mod assistant;
pub mod avatar;
pub mod calls;
pub mod chat_list;
pub mod communities_view;
pub mod composer;
pub mod conversation;
pub mod emoji;
pub mod groups_admin;
#[rustfmt::skip]
pub mod emoji_data;
pub mod helpers;
pub mod icons;
pub mod login_loading;
pub mod media_hub;
pub mod media_viewer;
pub mod message_bubble;
pub mod message_ops;
pub mod nav_rail;
pub mod overlays;
pub mod responsive;
pub mod right_drawer;
pub mod settings_view;
pub mod status_banner;
pub mod status_view;

use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Chats,
    Status,
    Channels,
    Communities,
    Archived,
    Assistant,
    Calls,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    AccountsAndDevices,
    Profile,
    Privacy,
    Assistant,
    Chats,
    VoiceAndAudio,
    Notifications,
    Shortcuts,
    Logout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatFilter {
    All,
    Unread,
    Favorites,
    Groups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawerMode {
    None,
    GroupInfo,
    SearchMessages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaHubTab {
    Media,
    Documents,
    Links,
}

#[derive(Debug, Clone)]
pub struct StatusItem {
    pub id: String,
    pub sender_jid: String,
    pub name: String,
    pub timestamp_label: String,
    pub caption: String,
    #[allow(dead_code)]
    pub msg_type: String,
    #[allow(dead_code)]
    pub media_path: Option<String>,
    pub accent: egui::Color32,
    pub viewed: bool,
}

#[derive(Debug, Clone)]
pub struct CalendarPickerState {
    pub open: bool,
    /// Waktu (detik egui) popover dibuka; klik pembuka pada frame yang sama
    /// tidak boleh langsung menutupnya (lihat `popover_outside_click_closes`).
    pub opened_at: f64,
    pub year: i32,
    pub month: u32, // 1..=12
    /// Tanggal terpilih penuh (tahun, bulan, hari) agar tidak bergeser
    /// saat pengguna mengganti bulan tampilan kalender.
    pub selected_date: Option<(i32, u32, u32)>,
}

impl Default for CalendarPickerState {
    fn default() -> Self {
        use chrono::Datelike;
        let today = chrono::Local::now().date_naive();
        Self {
            open: false,
            opened_at: f64::NEG_INFINITY,
            year: today.year(),
            month: today.month(),
            selected_date: None,
        }
    }
}

pub const DEFAULT_LABELS: &[(&str, egui::Color32)] = &[
    ("Pesanan baru", egui::Color32::from_rgb(0x53, 0xA6, 0xFD)),
    (
        "Menunggu pembayaran",
        egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
    ),
    ("Lunas", egui::Color32::from_rgb(0x21, 0xC0, 0x63)),
    ("Pesanan selesai", egui::Color32::from_rgb(0x00, 0xA8, 0x84)),
    ("Penting", egui::Color32::from_rgb(0xFC, 0x97, 0x75)),
    ("Tindak lanjut", egui::Color32::from_rgb(0xA7, 0x91, 0xFF)),
    ("Prospek", egui::Color32::from_rgb(0x53, 0xBD, 0xEB)),
];

/// Extract URLs (`http://` or `https://`) from a message body.
pub fn extract_urls(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter_map(|tok| {
            let trimmed = tok.trim_matches(|c: char| "()[]<>\"'.,;!?".contains(c));
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn month_name_id(month: u32) -> &'static str {
    match month {
        1 => "Januari",
        2 => "Februari",
        3 => "Maret",
        4 => "April",
        5 => "Mei",
        6 => "Juni",
        7 => "Juli",
        8 => "Agustus",
        9 => "September",
        10 => "Oktober",
        11 => "November",
        12 => "Desember",
        _ => "Desember",
    }
}

/// Guard klik-luar popover: klik yang MEMBUKA popover terdaftar juga sebagai
/// `any_click()` pada frame yang sama, jadi penutup klik-luar hanya boleh
/// bekerja pada frame berikutnya (`now > opened_at`). Tanpa guard ini
/// popover terbuka lalu tertutup seketika pada klik yang sama.
pub fn popover_outside_click_closes(
    opened_at: f64,
    now: f64,
    any_click: bool,
    inside_popover: bool,
) -> bool {
    any_click && !inside_popover && now > opened_at
}

/// Apakah senyap masih berlaku pada `now_ts` (epoch detik).
/// `Some(-1)` = senyap selamanya; waktu lampau = sudah kedaluwarsa.
pub fn is_muted_at(muted_until: Option<i64>, now_ts: i64) -> bool {
    match muted_until {
        Some(-1) => true,
        Some(until) => until > now_ts,
        None => false,
    }
}

/// Posisi Y popover: di bawah anchor bila muat, dibalik ke atas anchor bila
/// tidak, lalu di-clamp agar tidak meluber layar bawah/atas.
pub fn popover_y(anchor_y: f32, popover_h: f32, screen_h: f32) -> f32 {
    let below = anchor_y + 6.0;
    let y = if below + popover_h <= screen_h - 8.0 {
        below
    } else {
        // Flip: tepi bawah popover menempel di atas anchor.
        anchor_y - popover_h - 6.0
    };
    y.clamp(8.0, (screen_h - popover_h - 8.0).max(8.0))
}

#[cfg(test)]
mod tests {
    use super::{is_muted_at, popover_outside_click_closes, popover_y, CalendarPickerState};
    use chrono::Datelike;

    #[test]
    fn calendar_defaults_to_current_month() {
        let cal = CalendarPickerState::default();
        let today = chrono::Local::now().date_naive();
        assert_eq!((cal.year, cal.month), (today.year(), today.month()));
        assert_eq!(cal.selected_date, None);
    }

    #[test]
    fn opening_click_does_not_close_popover_same_frame() {
        // Klik pembuka: any_click di luar popover pada waktu yang sama.
        assert!(!popover_outside_click_closes(10.0, 10.0, true, false));
        // Frame berikutnya klik luar menutup.
        assert!(popover_outside_click_closes(10.0, 10.016, true, false));
        // Klik di dalam tidak pernah menutup; tanpa klik tidak menutup.
        assert!(!popover_outside_click_closes(10.0, 11.0, true, true));
        assert!(!popover_outside_click_closes(10.0, 11.0, false, false));
        // Popover preset/demo (opened_at -inf) tetap bisa ditutup klik luar.
        assert!(popover_outside_click_closes(
            f64::NEG_INFINITY,
            0.0,
            true,
            false
        ));
    }

    #[test]
    fn mute_expiry_is_evaluated() {
        assert!(is_muted_at(Some(-1), 1_000));
        assert!(is_muted_at(Some(2_000), 1_000));
        assert!(!is_muted_at(Some(1_000), 1_000));
        assert!(!is_muted_at(Some(500), 1_000));
        assert!(!is_muted_at(None, 1_000));
    }

    #[test]
    fn popover_y_flips_and_clamps() {
        assert_eq!(popover_y(100.0, 400.0, 900.0), 106.0);
        // Anchor dekat bawah: flip ke atas anchor.
        assert_eq!(popover_y(850.0, 400.0, 900.0), 444.0);
        // Popover lebih tinggi dari layar: clamp ke margin atas.
        assert_eq!(popover_y(850.0, 950.0, 900.0), 8.0);
    }
}
