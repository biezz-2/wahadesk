pub mod login_loading;
pub mod media_hub;
pub mod nav_rail;
pub mod overlays;
pub mod right_drawer;
pub mod status_view;

use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Chats,
    Status,
    Channels,
    Communities,
    Archived,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    AccountsAndDevices,
    Profile,
    Privacy,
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
    #[allow(dead_code)]
    pub id: String,
    pub name: String,
    pub timestamp_label: String,
    pub caption: String,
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
    ("Menunggu pembayaran", egui::Color32::from_rgb(0xFF, 0xD2, 0x79)),
    ("Lunas", egui::Color32::from_rgb(0x21, 0xC0, 0x63)),
    ("Pesanan selesai", egui::Color32::from_rgb(0x00, 0xA8, 0x84)),
    ("Penting", egui::Color32::from_rgb(0xFC, 0x97, 0x75)),
    ("Tindak lanjut", egui::Color32::from_rgb(0xA7, 0x91, 0xFF)),
    ("Prospek", egui::Color32::from_rgb(0x53, 0xBD, 0xEB)),
];

pub fn default_status_items() -> Vec<StatusItem> {
    vec![
        StatusItem {
            id: "st_1".into(),
            name: "Nazriel muna".into(),
            timestamp_label: "Hari ini pukul 21.40".into(),
            caption: "Ngoding santai malam ini bareng tim.".into(),
            accent: egui::Color32::from_rgb(0x2A, 0x39, 0x42),
            viewed: false,
        },
        StatusItem {
            id: "st_2".into(),
            name: "malik マリク".into(),
            timestamp_label: "Hari ini pukul 20.15".into(),
            caption: "Deploy production mulus tanpa drama 🚀".into(),
            accent: egui::Color32::from_rgb(0x3B, 0x4A, 0x54),
            viewed: false,
        },
        StatusItem {
            id: "st_3".into(),
            name: "kang ihsan".into(),
            timestamp_label: "Hari ini pukul 19.02".into(),
            caption: "Ngopi dulu di Bandung sebelum standup.".into(),
            accent: egui::Color32::from_rgb(0x24, 0x4A, 0x3E),
            viewed: false,
        },
        StatusItem {
            id: "st_4".into(),
            name: "fdllhcy".into(),
            timestamp_label: "Hari ini pukul 17.48".into(),
            caption: "Review UI baru 1:1 persis kanvas!".into(),
            accent: egui::Color32::from_rgb(0x4B, 0x3B, 0x5C),
            viewed: false,
        },
        StatusItem {
            id: "st_5".into(),
            name: "HANIF_AVIATION".into(),
            timestamp_label: "Hari ini pukul 16.10".into(),
            caption: "Clear skies over West Java ✈️".into(),
            accent: egui::Color32::from_rgb(0x33, 0x41, 0x55),
            viewed: false,
        },
        StatusItem {
            id: "st_6".into(),
            name: "A sakhi".into(),
            timestamp_label: "Kemarin pukul 23.12".into(),
            caption: "Late night commit.".into(),
            accent: egui::Color32::from_rgb(0x4D, 0x3D, 0x2A),
            viewed: true,
        },
        StatusItem {
            id: "st_7".into(),
            name: "Nesa Putri".into(),
            timestamp_label: "Kemarin pukul 21.05".into(),
            caption: "Selamat istirahat semuanya ✨".into(),
            accent: egui::Color32::from_rgb(0x2A, 0x4A, 0x4D),
            viewed: true,
        },
    ]
}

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
