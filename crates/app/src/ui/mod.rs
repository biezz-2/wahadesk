pub mod anim;
pub mod archived_view;
pub mod assistant;
pub mod avatar;
pub mod calls;
pub mod chat_list;
pub mod communities_view;
pub mod composer;
pub mod conversation;
pub mod helpers;
pub mod icons;
pub mod login_loading;
pub mod media_hub;
pub mod media_viewer;
pub mod message_bubble;
pub mod nav_rail;
pub mod overlays;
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
    pub year: i32,
    pub month: u32, // 1..=12
    pub selected_day: Option<u32>,
}

impl Default for CalendarPickerState {
    fn default() -> Self {
        Self {
            open: false,
            year: 2026,
            month: 12,
            selected_day: None,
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
