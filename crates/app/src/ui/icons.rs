#![allow(dead_code)]
use crate::ui::anim::{anim_bool, fade, DUR_HOVER};
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Complete vector icon catalog (`F1-03`):
/// - All 16 FigCraft vectors from `Design/whatsapp-web-ui.figcraft` (`docs/design-tokens.json`)
/// - Full extended icon set for menus, status, search, media hub, assistant, and calling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // --- 16 FigCraft source vectors (exact SVG paths) ---
    Chat,
    Channels,
    Communities,
    Media,
    NewChat,
    More,
    Search,
    Archive,
    Pin,
    VideoCall,
    Attach,
    Emoji,
    Mic,
    Close,
    // --- Extended icons explicitly required by F1-03 ---
    Lock,
    CheckSingle,
    CheckDouble,
    Clock,
    Calendar,
    FilterSort,
    SelectCheck,
    Download,
    ChevronDown,
    Back,
    Megaphone,
    Plus,
    Heart,
    Pause,
    Play,
    Mute,
    Star,
    Trash,
    Logout,
    Phone,
    PhoneHangup,
    Video,
    MicOff,
    Link,
    Pencil,
    Camera,
    // --- Additional interface icons (replacing all remaining emoji glyphs per F1-04) ---
    Status,
    Settings,
    Assistant,
    Info,
    Theme,
    Tag,
    Broom,
    Refresh,
    Document,
    Volume,
    VolumeOff,
    Send,
    ExternalLink,
    Desktop,
    Sparkle,
    ChevronLeft,
    ChevronRight,
    Check,
}

impl Icon {
    pub const ALL: &'static [Icon] = &[
        Icon::Chat,
        Icon::Channels,
        Icon::Communities,
        Icon::Media,
        Icon::NewChat,
        Icon::More,
        Icon::Search,
        Icon::Archive,
        Icon::Pin,
        Icon::VideoCall,
        Icon::Attach,
        Icon::Emoji,
        Icon::Mic,
        Icon::Close,
        Icon::Lock,
        Icon::CheckSingle,
        Icon::CheckDouble,
        Icon::Clock,
        Icon::Calendar,
        Icon::FilterSort,
        Icon::SelectCheck,
        Icon::Download,
        Icon::ChevronDown,
        Icon::Back,
        Icon::Megaphone,
        Icon::Plus,
        Icon::Heart,
        Icon::Pause,
        Icon::Play,
        Icon::Mute,
        Icon::Star,
        Icon::Trash,
        Icon::Logout,
        Icon::Phone,
        Icon::PhoneHangup,
        Icon::Video,
        Icon::MicOff,
        Icon::Link,
        Icon::Pencil,
        Icon::Camera,
        Icon::Status,
        Icon::Settings,
        Icon::Assistant,
        Icon::Info,
        Icon::Theme,
        Icon::Tag,
        Icon::Broom,
        Icon::Refresh,
        Icon::Document,
        Icon::Volume,
        Icon::VolumeOff,
        Icon::Send,
        Icon::ExternalLink,
        Icon::Desktop,
        Icon::Sparkle,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Check,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Icon::Chat => "Chat",
            Icon::Channels => "Channels",
            Icon::Communities => "Communities",
            Icon::Media => "Media",
            Icon::NewChat => "NewChat",
            Icon::More => "More",
            Icon::Search => "Search",
            Icon::Archive => "Archive",
            Icon::Pin => "Pin",
            Icon::VideoCall => "VideoCall",
            Icon::Attach => "Attach",
            Icon::Emoji => "Emoji",
            Icon::Mic => "Mic",
            Icon::Close => "Close",
            Icon::Lock => "Lock",
            Icon::CheckSingle => "CheckSingle",
            Icon::CheckDouble => "CheckDouble",
            Icon::Clock => "Clock",
            Icon::Calendar => "Calendar",
            Icon::FilterSort => "FilterSort",
            Icon::SelectCheck => "SelectCheck",
            Icon::Download => "Download",
            Icon::ChevronDown => "ChevronDown",
            Icon::Back => "Back",
            Icon::Megaphone => "Megaphone",
            Icon::Plus => "Plus",
            Icon::Heart => "Heart",
            Icon::Pause => "Pause",
            Icon::Play => "Play",
            Icon::Mute => "Mute",
            Icon::Star => "Star",
            Icon::Trash => "Trash",
            Icon::Logout => "Logout",
            Icon::Phone => "Phone",
            Icon::PhoneHangup => "PhoneHangup",
            Icon::Video => "Video",
            Icon::MicOff => "MicOff",
            Icon::Link => "Link",
            Icon::Pencil => "Pencil",
            Icon::Camera => "Camera",
            Icon::Status => "Status",
            Icon::Settings => "Settings",
            Icon::Assistant => "Assistant",
            Icon::Info => "Info",
            Icon::Theme => "Theme",
            Icon::Tag => "Tag",
            Icon::Broom => "Broom",
            Icon::Refresh => "Refresh",
            Icon::Document => "Document",
            Icon::Volume => "Volume",
            Icon::VolumeOff => "VolumeOff",
            Icon::Send => "Send",
            Icon::ExternalLink => "ExternalLink",
            Icon::Desktop => "Desktop",
            Icon::Sparkle => "Sparkle",
            Icon::ChevronLeft => "ChevronLeft",
            Icon::ChevronRight => "ChevronRight",
            Icon::Check => "Check",
        }
    }
}

enum IconSpec {
    /// Filled even-odd SVG path within viewBox (0, 0, w, h).
    Fill { w: f32, h: f32, path: &'static str },
    /// Stroked SVG path (with rounded caps/joins) within viewBox (0, 0, w, h).
    Stroke {
        w: f32,
        h: f32,
        stroke_w: f32,
        path: &'static str,
    },
}

fn icon_spec(icon: Icon) -> IconSpec {
    match icon {
        // =====================================================================
        // Exact FigCraft SVG paths from docs/design-tokens.json (refs 0..15)
        // =====================================================================
        Icon::Chat => IconSpec::Fill {
            w: 20.0,
            h: 20.0,
            path: "M 18.00 0.00 L 2.00 0.00 C 0.90 0.00, 0.00 0.90, 0.00 2.00 L 0.00 20.00 L 4.00 16.00 L 18.00 16.00 C 19.10 16.00, 20.00 15.10, 20.00 14.00 L 20.00 2.00 C 20.00 0.90, 19.10 0.00, 18.00 0.00 Z",
        },
        Icon::Channels => IconSpec::Fill {
            w: 20.0,
            h: 20.0,
            path: "M 10.00 0.00 C 4.48 0.00, 0.00 4.48, 0.00 10.00 C 0.00 15.52, 4.48 20.00, 10.00 20.00 C 15.52 20.00, 20.00 15.52, 20.00 10.00 C 20.00 4.48, 15.52 0.00, 10.00 0.00 Z M 10.00 4.00 C 13.31 4.00, 16.00 6.69, 16.00 10.00 C 16.00 13.31, 13.31 16.00, 10.00 16.00 C 6.69 16.00, 4.00 13.31, 4.00 10.00 C 4.00 6.69, 6.69 4.00, 10.00 4.00 Z",
        },
        Icon::Communities => IconSpec::Fill {
            w: 22.0,
            h: 18.0,
            path: "M 15.00 7.71 C 16.66 7.71, 17.99 5.99, 17.99 3.86 C 17.99 1.72, 16.66 0.00, 15.00 0.00 C 13.34 0.00, 12.00 1.72, 12.00 3.86 C 12.00 5.99, 13.34 7.71, 15.00 7.71 Z M 7.00 7.71 C 8.66 7.71, 9.99 5.99, 9.99 3.86 C 9.99 1.72, 8.66 0.00, 7.00 0.00 C 5.34 0.00, 4.00 1.72, 4.00 3.86 C 4.00 5.99, 5.34 7.71, 7.00 7.71 Z M 7.00 10.29 C 4.67 10.29, 0.00 11.79, 0.00 14.79 L 0.00 18.00 L 14.00 18.00 L 14.00 14.79 C 14.00 11.79, 9.33 10.29, 7.00 10.29 Z M 15.00 10.29 C 14.71 10.29, 14.38 10.31, 14.03 10.35 C 15.19 11.43, 16.00 12.88, 16.00 14.79 L 16.00 18.00 L 22.00 18.00 L 22.00 14.79 C 22.00 11.79, 17.33 10.29, 15.00 10.29 Z",
        },
        Icon::Media => IconSpec::Fill {
            w: 18.0,
            h: 18.0,
            path: "M 18.00 16.00 L 18.00 2.00 C 18.00 0.90, 17.10 0.00, 16.00 0.00 L 2.00 0.00 C 0.90 0.00, 0.00 0.90, 0.00 2.00 L 0.00 16.00 C 0.00 17.10, 0.90 18.00, 2.00 18.00 L 16.00 18.00 C 17.10 18.00, 18.00 17.10, 18.00 16.00 Z M 5.50 10.50 L 8.00 13.51 L 11.50 9.00 L 16.00 15.00 L 2.00 15.00 L 5.50 10.50 Z",
        },
        Icon::NewChat | Icon::Plus => IconSpec::Fill {
            w: 16.0,
            h: 16.0,
            path: "M 16.00 9.14 L 9.14 9.14 L 9.14 16.00 L 6.86 16.00 L 6.86 9.14 L 0.00 9.14 L 0.00 6.86 L 6.86 6.86 L 6.86 0.00 L 9.14 0.00 L 9.14 6.86 L 16.00 6.86 L 16.00 9.14 Z",
        },
        Icon::More => IconSpec::Fill {
            w: 16.0,
            h: 16.0,
            path: "M 8.00 4.00 C 9.10 4.00, 10.00 3.10, 10.00 2.00 C 10.00 0.90, 9.10 0.00, 8.00 0.00 C 6.90 0.00, 6.00 0.90, 6.00 2.00 C 6.00 3.10, 6.90 4.00, 8.00 4.00 Z M 8.00 6.00 C 6.90 6.00, 6.00 6.90, 6.00 8.00 C 6.00 9.10, 6.90 10.00, 8.00 10.00 C 9.10 10.00, 10.00 9.10, 10.00 8.00 C 10.00 6.90, 9.10 6.00, 8.00 6.00 Z M 8.00 12.00 C 6.90 12.00, 6.00 12.90, 6.00 14.00 C 6.00 15.10, 6.90 16.00, 8.00 16.00 C 9.10 16.00, 10.00 15.10, 10.00 14.00 C 10.00 12.90, 9.10 12.00, 8.00 12.00 Z",
        },
        Icon::Search => IconSpec::Fill {
            w: 18.0,
            h: 18.0,
            path: "M 12.86 11.32 L 12.05 11.32 L 11.76 11.04 C 12.77 9.87, 13.38 8.35, 13.38 6.69 C 13.38 2.99, 10.38 0.00, 6.69 0.00 C 2.99 0.00, 0.00 2.99, 0.00 6.69 C 0.00 10.38, 2.99 13.38, 6.69 13.38 C 8.35 13.38, 9.87 12.77, 11.04 11.76 L 11.32 12.05 L 11.32 12.86 L 16.47 18.00 L 18.00 16.47 L 12.86 11.32 Z M 6.69 11.32 C 4.13 11.32, 2.06 9.25, 2.06 6.69 C 2.06 4.13, 4.13 2.06, 6.69 2.06 C 9.25 2.06, 11.32 4.13, 11.32 6.69 C 11.32 9.25, 9.25 11.32, 6.69 11.32 Z",
        },
        Icon::Archive => IconSpec::Fill {
            w: 16.0,
            h: 16.0,
            path: "M 15.59 1.98 L 14.36 0.49 C 14.12 0.19, 13.75 0.00, 13.33 0.00 L 2.67 0.00 C 2.25 0.00, 1.88 0.19, 1.64 0.49 L 0.41 1.98 C 0.15 2.28, 0.00 2.68, 0.00 3.11 L 0.00 14.22 C 0.00 15.20, 0.80 16.00, 1.78 16.00 L 14.22 16.00 C 15.20 16.00, 16.00 15.20, 16.00 14.22 L 16.00 3.11 C 16.00 2.68, 15.85 2.28, 15.59 1.98 Z M 8.00 12.89 L 3.11 8.00 L 6.22 8.00 L 6.22 6.22 L 9.78 6.22 L 9.78 8.00 L 12.89 8.00 L 8.00 12.89 Z M 1.88 1.78 L 2.60 0.89 L 13.27 0.89 L 14.11 1.78 L 1.88 1.78 Z",
        },
        Icon::Pin => IconSpec::Fill {
            w: 12.0,
            h: 12.0,
            path: "M 9.33 6.00 L 9.33 1.20 L 10.17 1.20 L 10.17 0.00 L 1.83 0.00 L 1.83 1.20 L 2.67 1.20 L 2.67 6.00 L 1.00 7.20 L 1.00 8.40 L 5.33 8.40 L 5.33 12.00 L 6.67 12.00 L 6.67 8.40 L 11.00 8.40 L 11.00 7.20 L 9.33 6.00 Z",
        },
        Icon::VideoCall | Icon::Video => IconSpec::Fill {
            w: 20.0,
            h: 16.0,
            path: "M 15.56 6.00 L 15.56 1.33 C 15.56 0.60, 15.06 0.00, 14.44 0.00 L 1.11 0.00 C 0.50 0.00, 0.00 0.60, 0.00 1.33 L 0.00 14.67 C 0.00 15.40, 0.50 16.00, 1.11 16.00 L 14.44 16.00 C 15.06 16.00, 15.56 15.40, 15.56 14.67 L 15.56 10.00 L 20.00 15.33 L 20.00 0.67 L 15.56 6.00 Z",
        },
        Icon::Attach => IconSpec::Fill {
            w: 18.0,
            h: 18.0,
            path: "M 18.00 10.29 L 10.29 10.29 L 10.29 18.00 L 7.71 18.00 L 7.71 10.29 L 0.00 10.29 L 0.00 7.71 L 7.71 7.71 L 7.71 0.00 L 10.29 0.00 L 10.29 7.71 L 18.00 7.71 L 18.00 10.29 Z",
        },
        Icon::Emoji => IconSpec::Fill {
            w: 18.0,
            h: 18.0,
            path: "M 9.00 0.00 C 4.03 0.00, 0.00 4.03, 0.00 9.00 C 0.00 13.97, 4.03 18.00, 9.00 18.00 C 13.97 18.00, 18.00 13.97, 18.00 9.00 C 18.00 4.03, 13.97 0.00, 9.00 0.00 Z M 9.00 16.20 C 5.03 16.20, 1.80 12.97, 1.80 9.00 C 1.80 5.03, 5.03 1.80, 9.00 1.80 C 12.97 1.80, 16.20 5.03, 16.20 9.00 C 16.20 12.97, 12.97 16.20, 9.00 16.20 Z M 12.15 8.10 C 12.90 8.10, 13.50 7.50, 13.50 6.75 C 13.50 6.00, 12.90 5.40, 12.15 5.40 C 11.40 5.40, 10.80 6.00, 10.80 6.75 C 10.80 7.50, 11.40 8.10, 12.15 8.10 Z M 5.85 8.10 C 6.60 8.10, 7.20 7.50, 7.20 6.75 C 7.20 6.00, 6.60 5.40, 5.85 5.40 C 5.10 5.40, 4.50 6.00, 4.50 6.75 C 4.50 7.50, 5.10 8.10, 5.85 8.10 Z M 9.00 13.95 C 11.10 13.95, 12.88 12.64, 13.60 10.80 L 4.40 10.80 C 5.12 12.64, 6.90 13.95, 9.00 13.95 Z",
        },
        Icon::Mic => IconSpec::Fill {
            w: 18.0,
            h: 18.0,
            path: "M 9.00 11.37 C 10.66 11.37, 12.00 10.10, 12.00 8.53 L 12.00 2.84 C 12.00 1.27, 10.66 0.00, 9.00 0.00 C 7.34 0.00, 6.00 1.27, 6.00 2.84 L 6.00 8.53 C 6.00 10.10, 7.34 11.37, 9.00 11.37 Z M 14.30 8.53 C 14.30 11.37, 11.76 13.36, 9.00 13.36 C 6.24 13.36, 3.70 11.37, 3.70 8.53 L 2.00 8.53 C 2.00 11.76, 4.72 14.43, 8.00 14.89 L 8.00 18.00 L 10.00 18.00 L 10.00 14.89 C 13.28 14.43, 16.00 11.76, 16.00 8.53 L 14.30 8.53 Z",
        },
        Icon::Close => IconSpec::Fill {
            w: 14.0,
            h: 14.0,
            path: "M 14.00 1.41 L 12.59 0.00 L 7.00 5.59 L 1.41 0.00 L 0.00 1.41 L 5.59 7.00 L 0.00 12.59 L 1.41 14.00 L 7.00 8.41 L 12.59 14.00 L 14.00 12.59 L 8.41 7.00 L 14.00 1.41 Z",
        },

        // =====================================================================
        // Extended vector icons (F1-03) — clean 24x24 viewBox stroke/fill
        // =====================================================================
        Icon::Lock => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 6 11 L 18 11 L 19 12 L 19 20 L 18 21 L 6 21 L 5 20 L 5 12 Z M 8 11 L 8 7 C 8 4.8 9.8 3 12 3 C 14.2 3 16 4.8 16 7 L 16 11 M 12 15 L 12 17",
        },
        Icon::CheckSingle | Icon::Check => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.3,
            path: "M 4.5 12.5 L 9.5 17.5 L 19.5 6.5",
        },
        Icon::CheckDouble => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.1,
            path: "M 2.5 12.5 L 7.2 17.2 L 16.5 7.0 M 9.0 13.5 L 12.2 17.2 L 21.5 7.0",
        },
        Icon::Clock => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 3 C 16.97 3 21 7.03 21 12 C 21 16.97 16.97 21 12 21 C 7.03 21 3 16.97 3 12 C 3 7.03 7.03 3 12 3 Z M 12 7 L 12 12 L 16 14",
        },
        Icon::Calendar => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 6 L 20 6 L 20 20 L 4 20 Z M 4 10 L 20 10 M 8 3 L 8 7 M 16 3 L 16 7 M 8 14 L 10 14 M 14 14 L 16 14 M 8 17 L 10 17",
        },
        Icon::FilterSort => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.1,
            path: "M 7 4 L 7 19 M 4 7 L 7 4 L 10 7 M 17 20 L 17 5 M 14 17 L 17 20 L 20 17",
        },
        Icon::SelectCheck => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 4 L 20 4 L 20 20 L 4 20 Z M 8 12.5 L 11 15.5 L 16.5 9.0",
        },
        Icon::Download => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.1,
            path: "M 12 3 L 12 15 M 7 11 L 12 16 L 17 11 M 4 19 L 20 19",
        },
        Icon::ChevronDown => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.3,
            path: "M 6 9 L 12 15 L 18 9",
        },
        Icon::ChevronLeft => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.3,
            path: "M 15 6 L 9 12 L 15 18",
        },
        Icon::ChevronRight => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.3,
            path: "M 9 6 L 15 12 L 9 18",
        },
        Icon::Back => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.2,
            path: "M 19 12 L 5 12 M 11 6 L 5 12 L 11 18",
        },
        Icon::Megaphone => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 10 L 9 10 L 18 5 L 18 17 L 9 12 L 4 12 Z M 7 12 L 9 19 M 20 9 L 21 9 M 20 13 L 21 13",
        },
        Icon::Heart => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 20 C 12 20 4 14.5 4 9 C 4 6.2 6.2 4 8.8 4 C 10.4 4 11.5 4.9 12 6 C 12.5 4.9 13.6 4 15.2 4 C 17.8 4 20 6.2 20 9 C 20 14.5 12 20 12 20 Z",
        },
        Icon::Pause => IconSpec::Fill {
            w: 24.0,
            h: 24.0,
            path: "M 6 5 L 10 5 L 10 19 L 6 19 Z M 14 5 L 18 5 L 18 19 L 14 19 Z",
        },
        Icon::Play => IconSpec::Fill {
            w: 24.0,
            h: 24.0,
            path: "M 7 5 L 19 12 L 7 19 Z",
        },
        Icon::Mute => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 18 14 C 18 10 16 6 12 6 C 8 6 6 10 6 14 L 4 17 L 20 17 Z M 10 20 L 14 20 M 4 4 L 20 20",
        },
        Icon::Star => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 3 L 14.8 8.8 L 21 9.6 L 16.5 14.0 L 17.6 20.2 L 12 17.2 L 6.4 20.2 L 7.5 14.0 L 3 9.6 L 9.2 8.8 Z",
        },
        Icon::Trash => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 7 L 20 7 M 9 7 L 9 4 L 15 4 L 15 7 M 6 7 L 7 20 L 17 20 L 18 7 M 10 11 L 10 17 M 14 11 L 14 17",
        },
        Icon::Logout => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 10 4 L 5 4 L 5 20 L 10 20 M 15 8 L 20 12 L 15 16 M 20 12 L 9 12",
        },
        Icon::Phone => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 6 4 L 9 4 L 11 9 L 8.5 11 C 9.8 13.5 11.5 15.2 14 16.5 L 16 14 L 21 16 L 21 19 C 21 20.1 20.1 21 19 21 C 10.5 20.5 3.5 13.5 3 5 C 3 4.4 4.5 4 6 4 Z",
        },
        Icon::PhoneHangup => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.2,
            path: "M 3 15 C 8 10 16 10 21 15 L 19 18 L 15.5 16 L 15.5 13.5 M 3 15 L 5 18 L 8.5 16 L 8.5 13.5",
        },
        Icon::MicOff => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 9 5 C 9 3.3 10.3 2 12 2 C 13.7 2 15 3.3 15 5 L 15 11 C 15 12.7 13.7 14 12 14 C 10.3 14 9 12.7 9 11 Z M 6 11 C 6 14.3 8.7 17 12 17 C 15.3 17 18 14.3 18 11 M 12 17 L 12 21 M 4 4 L 20 20",
        },
        Icon::Link => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 10 14 L 14 10 M 7 12 L 5 14 C 3.3 15.7 3.3 18.3 5 20 C 6.7 21.7 9.3 21.7 11 20 L 13 18 M 17 12 L 19 10 C 20.7 8.3 20.7 5.7 19 4 C 17.3 2.3 14.7 2.3 13 4 L 11 6",
        },
        Icon::Pencil => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 20 L 8 19 L 19 8 L 16 5 L 5 16 Z M 14 7 L 17 10",
        },
        Icon::Camera => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 3 8 L 7 8 L 9 5 L 15 5 L 17 8 L 21 8 L 21 19 L 3 19 Z M 12 10 C 14.2 10 16 11.8 16 14 C 16 16.2 14.2 18 12 18 C 9.8 18 8 16.2 8 14 C 8 11.8 9.8 10 12 10 Z",
        },
        Icon::Status => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.2,
            path: "M 12 3 C 16.4 3 20.1 6.1 20.9 10.3 M 20.5 14.8 C 19.3 18.4 16.0 21 12 21 C 10.7 21 9.4 20.7 8.3 20.2 M 5.1 17.7 C 3.8 16.1 3 14.2 3 12 C 3 7.6 6.2 3.9 10.3 3.2",
        },
        Icon::Settings => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 8.5 C 13.9 8.5 15.5 10.1 15.5 12 C 15.5 13.9 13.9 15.5 12 15.5 C 10.1 15.5 8.5 13.9 8.5 12 C 8.5 10.1 10.1 8.5 12 8.5 Z M 12 3 L 12 5.5 M 12 18.5 L 12 21 M 3 12 L 5.5 12 M 18.5 12 L 21 12 M 5.6 5.6 L 7.4 7.4 M 16.6 16.6 L 18.4 18.4 M 18.4 5.6 L 16.6 7.4 M 7.4 16.6 L 5.6 18.4",
        },
        Icon::Assistant => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.4,
            path: "M 12 3.5 C 16.7 3.5 20.5 7.3 20.5 12 C 20.5 16.7 16.7 20.5 12 20.5 C 7.3 20.5 3.5 16.7 3.5 12 C 3.5 7.3 7.3 3.5 12 3.5 Z",
        },
        Icon::Info => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 3 C 16.97 3 21 7.03 21 12 C 21 16.97 16.97 21 12 21 C 7.03 21 3 16.97 3 12 C 3 7.03 7.03 3 12 3 Z M 12 11 L 12 16 M 12 8 L 12 8.2",
        },
        Icon::Theme => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 12 3 C 17 3 21 6.8 21 11.5 C 21 14 19.2 15.5 16.8 15.5 L 15 15.5 C 13.9 15.5 13 16.4 13 17.5 C 13 18.1 13.3 18.6 13.7 19 C 14.1 19.4 13.8 21 12 21 C 7 21 3 17 3 12 C 3 7 7 3 12 3 Z M 8 11 L 8.2 11 M 10.5 7.5 L 10.7 7.5 M 15 8 L 15.2 8",
        },
        Icon::Tag => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 4 L 12 4 L 20 12 L 12 20 L 4 12 Z M 8.5 8.5 L 8.7 8.5",
        },
        Icon::Broom => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 18 3 L 10 11 M 7 10 L 14 17 L 9 21 L 3 15 Z",
        },
        Icon::Refresh => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.1,
            path: "M 19 8 C 17.5 5.2 14.5 3.5 11.2 3.8 C 6.9 4.2 3.7 7.9 4 12.3 C 4.3 16.7 8.1 20.1 12.5 19.8 C 15.6 19.6 18.3 17.6 19.4 14.8 M 19 4 L 19 8.5 L 14.5 8.5",
        },
        Icon::Document => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 6 3 L 14 3 L 19 8 L 19 21 L 6 21 Z M 14 3 L 14 8 L 19 8 M 9 13 L 16 13 M 9 17 L 14 17",
        },
        Icon::Volume => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 10 L 8 10 L 13 6 L 13 18 L 8 14 L 4 14 Z M 16.5 9 C 17.8 10.5 17.8 13.5 16.5 15 M 19 6.5 C 21.3 9.5 21.3 14.5 19 17.5",
        },
        Icon::VolumeOff => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 4 10 L 8 10 L 13 6 L 13 18 L 8 14 L 4 14 Z M 16 9 L 21 15 M 21 9 L 16 15",
        },
        Icon::Send => IconSpec::Fill {
            w: 24.0,
            h: 24.0,
            path: "M 3 4 L 21 12 L 3 20 L 6 13 L 14 12 L 6 11 Z",
        },
        Icon::ExternalLink => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 14 4 L 20 4 L 20 10 M 10 14 L 20 4 M 19 14 L 19 19 L 5 19 L 5 5 L 10 5",
        },
        Icon::Desktop => IconSpec::Stroke {
            w: 24.0,
            h: 24.0,
            stroke_w: 2.0,
            path: "M 3 5 L 21 5 L 21 16 L 3 16 Z M 9 20 L 15 20 M 12 16 L 12 20",
        },
        Icon::Sparkle => IconSpec::Fill {
            w: 24.0,
            h: 24.0,
            path: "M 12 2 L 14.4 9.6 L 22 12 L 14.4 14.4 L 12 22 L 9.6 14.4 L 2 12 L 9.6 9.6 Z",
        },
    }
}

// =============================================================================
// Cached 4x4 Supersampled Vector Rasterizer (zero per-frame work!)
// =============================================================================

#[derive(Clone, Default)]
struct IconTextureCache {
    textures: Arc<Mutex<HashMap<Icon, TextureHandle>>>,
}

const RASTER_SIZE: usize = 48;

/// Paints an anti-aliased vector icon tinted with `color`, preserving its aspect ratio inside `rect`.
pub fn paint_icon(ui: &egui::Ui, icon: Icon, rect: Rect, color: Color32) {
    let tex = get_or_build_icon_texture(ui.ctx(), icon);
    let sz = tex.size_vec2();
    let scale = (rect.width() / sz.x.max(1.0)).min(rect.height() / sz.y.max(1.0));
    let draw_size = sz * scale;
    let draw_rect = Rect::from_center_size(rect.center(), draw_size);
    ui.painter().image(
        tex.id(),
        draw_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
}

/// Convenience helper: allocates a square `size x size` region and paints the vector icon.
pub fn inline_icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint_icon(ui, icon, rect, color);
    resp
}

/// Interactive circular/pill icon button with hover background and tooltip.
///
/// Fase 5: latar hover memudar masuk/keluar selama `DUR_HOVER` (120 ms,
/// ease-out cubic) alih-alih muncul seketika, mengikuti rasa WhatsApp Web.
/// Tooltip wajib diisi pemanggil untuk ikon tanpa label teks.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_size: f32,
    btn_size: Vec2,
    color: Color32,
    hover_fill: Color32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
    // `resp.id` stabil selama urutan widget per frame tidak berubah; bila
    // tombol kondisional muncul/hilang, fade sesaat bisa bergeser ke tombol
    // tetangga — hanya glitch visual 120 ms, bukan kesalahan fungsi.
    let hover_t = anim_bool(
        ui.ctx(),
        resp.id.with("wahadesk_icon_btn_hover"),
        resp.hovered(),
        DUR_HOVER,
    );
    if hover_t > 0.01 {
        ui.painter().rect_filled(
            rect,
            (btn_size.x.min(btn_size.y)) * 0.5,
            fade(hover_fill, hover_t),
        );
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
    paint_icon(ui, icon, icon_rect, color);
    // Aksesibilitas: tooltip pemanggil adalah nama tombol untuk
    // pembaca layar; ring fokus eksplisit untuk navigasi keyboard.
    crate::ui::responsive::a11y(
        &resp,
        egui::WidgetType::Button,
        if tooltip.is_empty() {
            "Tombol"
        } else {
            tooltip
        },
        None,
    );
    crate::ui::responsive::focus_ring(ui, &resp, btn_size.x.min(btn_size.y) * 0.5, 0.0);
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

fn get_or_build_icon_texture(ctx: &egui::Context, icon: Icon) -> TextureHandle {
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(egui::Id::new("wahadesk_vector_icon_cache"))
            .clone()
    });
    if let Ok(guard) = cache.textures.lock() {
        if let Some(tex) = guard.get(&icon) {
            return tex.clone();
        }
    }
    let image = rasterize_icon(icon, RASTER_SIZE);
    let tex = ctx.load_texture(
        format!("vec_icon_{}", icon.label()),
        image,
        TextureOptions::LINEAR,
    );
    if let Ok(mut guard) = cache.textures.lock() {
        guard.insert(icon, tex.clone());
    }
    tex
}

pub(crate) fn rasterize_icon(icon: Icon, target_px: usize) -> ColorImage {
    match icon_spec(icon) {
        IconSpec::Fill { w, h, path } => rasterize_filled_svg(w, h, path, target_px),
        IconSpec::Stroke {
            w,
            h,
            stroke_w,
            path,
        } => rasterize_stroked_svg(w, h, stroke_w, path, target_px),
    }
}

#[derive(Clone, Copy)]
struct Segment {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

fn parse_svg_subpaths(path: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut tokens: Vec<&str> = Vec::new();
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            tokens.push(&path[i..i + 1]);
            i += 1;
            continue;
        }
        let start = i;
        if b == b'-' || b == b'+' {
            i += 1;
        }
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            i += 1;
        }
        tokens.push(&path[start..i]);
    }

    let mut subpaths: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    let mut sx = 0.0_f32;
    let mut sy = 0.0_f32;
    let mut idx = 0usize;
    let mut cmd = b'M';

    let next_f = |tokens: &[&str], idx: &mut usize| -> f32 {
        let v = tokens
            .get(*idx)
            .and_then(|t| t.parse::<f32>().ok())
            .unwrap_or(0.0);
        *idx += 1;
        v
    };

    while idx < tokens.len() {
        let t = tokens[idx];
        if t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic() {
            cmd = t.as_bytes()[0];
            idx += 1;
            if cmd == b'Z' || cmd == b'z' {
                if !current.is_empty() {
                    if (cx - sx).abs() > 1e-4 || (cy - sy).abs() > 1e-4 {
                        current.push((sx, sy));
                    }
                    subpaths.push((std::mem::take(&mut current), true));
                }
                cx = sx;
                cy = sy;
                continue;
            }
        }
        match cmd {
            b'M' => {
                if !current.is_empty() {
                    subpaths.push((std::mem::take(&mut current), false));
                }
                cx = next_f(&tokens, &mut idx);
                cy = next_f(&tokens, &mut idx);
                sx = cx;
                sy = cy;
                current.push((cx, cy));
                cmd = b'L';
            }
            b'L' => {
                cx = next_f(&tokens, &mut idx);
                cy = next_f(&tokens, &mut idx);
                current.push((cx, cy));
            }
            b'C' => {
                let x1 = next_f(&tokens, &mut idx);
                let y1 = next_f(&tokens, &mut idx);
                let x2 = next_f(&tokens, &mut idx);
                let y2 = next_f(&tokens, &mut idx);
                let x3 = next_f(&tokens, &mut idx);
                let y3 = next_f(&tokens, &mut idx);
                let steps = 12usize;
                let (x0, y0) = (cx, cy);
                for s in 1..=steps {
                    let u = s as f32 / steps as f32;
                    let inv = 1.0 - u;
                    let px = inv * inv * inv * x0
                        + 3.0 * inv * inv * u * x1
                        + 3.0 * inv * u * u * x2
                        + u * u * u * x3;
                    let py = inv * inv * inv * y0
                        + 3.0 * inv * inv * u * y1
                        + 3.0 * inv * u * u * y2
                        + u * u * u * y3;
                    current.push((px, py));
                }
                cx = x3;
                cy = y3;
            }
            _ => {
                idx += 1;
            }
        }
    }
    if !current.is_empty() {
        subpaths.push((current, false));
    }
    subpaths
}

fn rasterize_filled_svg(vb_w: f32, vb_h: f32, path: &str, max_px: usize) -> ColorImage {
    let max_dim = vb_w.max(vb_h).max(1.0);
    let pad = 2.0_f32;
    let inner = (max_px as f32) - pad * 2.0;
    let scale = inner / max_dim;
    let out_w = ((vb_w * scale + pad * 2.0).round() as usize).clamp(16, max_px);
    let out_h = ((vb_h * scale + pad * 2.0).round() as usize).clamp(16, max_px);
    let ox = (out_w as f32 - vb_w * scale) * 0.5;
    let oy = (out_h as f32 - vb_h * scale) * 0.5;

    let subpaths = parse_svg_subpaths(path);
    let mut segs: Vec<Segment> = Vec::new();
    for (pts, _) in &subpaths {
        if pts.len() < 2 {
            continue;
        }
        for pair in pts.windows(2) {
            let (x0, y0) = (pair[0].0 * scale + ox, pair[0].1 * scale + oy);
            let (x1, y1) = (pair[1].0 * scale + ox, pair[1].1 * scale + oy);
            if (y0 - y1).abs() > 1e-6 {
                segs.push(Segment { x0, y0, x1, y1 });
            }
        }
        if let (Some(first), Some(last)) = (pts.first(), pts.last()) {
            let (x0, y0) = (last.0 * scale + ox, last.1 * scale + oy);
            let (x1, y1) = (first.0 * scale + ox, first.1 * scale + oy);
            if (y0 - y1).abs() > 1e-6 {
                segs.push(Segment { x0, y0, x1, y1 });
            }
        }
    }

    let mut pixels = vec![Color32::TRANSPARENT; out_w * out_h];
    const SS: usize = 4;
    let inv_ss = 1.0 / (SS as f32);
    let mut xs: Vec<f32> = Vec::with_capacity(32);

    for py in 0..out_h {
        let mut row_cov = vec![0u8; out_w];
        for sy in 0..SS {
            let sample_y = py as f32 + (sy as f32 + 0.5) * inv_ss;
            xs.clear();
            for s in &segs {
                let (ymin, ymax) = if s.y0 < s.y1 {
                    (s.y0, s.y1)
                } else {
                    (s.y1, s.y0)
                };
                if sample_y >= ymin && sample_y < ymax {
                    let t = (sample_y - s.y0) / (s.y1 - s.y0);
                    xs.push(s.x0 + t * (s.x1 - s.x0));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for span in xs.as_chunks::<2>().0 {
                let x_start = span[0];
                let x_end = span[1];
                let min_px = (x_start.floor() as isize).max(0) as usize;
                let max_px_x = (x_end.ceil() as isize).min(out_w as isize) as usize;
                for (px, cov) in row_cov.iter_mut().enumerate().take(max_px_x).skip(min_px) {
                    for sx in 0..SS {
                        let sample_x = px as f32 + (sx as f32 + 0.5) * inv_ss;
                        if sample_x >= x_start && sample_x < x_end {
                            *cov += 1;
                        }
                    }
                }
            }
        }
        for (px, cov) in row_cov.into_iter().enumerate() {
            if cov > 0 {
                let alpha = ((cov as u16 * 255 + 8) / 16).min(255) as u8;
                pixels[py * out_w + px] = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
            }
        }
    }

    ColorImage {
        size: [out_w, out_h],
        pixels,
    }
}

fn rasterize_stroked_svg(
    vb_w: f32,
    vb_h: f32,
    stroke_w: f32,
    path: &str,
    max_px: usize,
) -> ColorImage {
    let max_dim = vb_w.max(vb_h).max(1.0);
    let pad = 2.0_f32;
    let inner = (max_px as f32) - pad * 2.0;
    let scale = inner / max_dim;
    let out_w = ((vb_w * scale + pad * 2.0).round() as usize).clamp(16, max_px);
    let out_h = ((vb_h * scale + pad * 2.0).round() as usize).clamp(16, max_px);
    let ox = (out_w as f32 - vb_w * scale) * 0.5;
    let oy = (out_h as f32 - vb_h * scale) * 0.5;
    let half_stroke = (stroke_w * scale) * 0.5;

    let subpaths = parse_svg_subpaths(path);
    let mut segs: Vec<Segment> = Vec::new();
    for (pts, closed) in &subpaths {
        if pts.len() == 1 {
            let x = pts[0].0 * scale + ox;
            let y = pts[0].1 * scale + oy;
            segs.push(Segment {
                x0: x,
                y0: y,
                x1: x,
                y1: y,
            });
            continue;
        }
        for pair in pts.windows(2) {
            segs.push(Segment {
                x0: pair[0].0 * scale + ox,
                y0: pair[0].1 * scale + oy,
                x1: pair[1].0 * scale + ox,
                y1: pair[1].1 * scale + oy,
            });
        }
        if *closed && pts.len() >= 3 {
            let last = pts[pts.len() - 1];
            let first = pts[0];
            segs.push(Segment {
                x0: last.0 * scale + ox,
                y0: last.1 * scale + oy,
                x1: first.0 * scale + ox,
                y1: first.1 * scale + oy,
            });
        }
    }

    let mut pixels = vec![Color32::TRANSPARENT; out_w * out_h];
    for py in 0..out_h {
        let cy = py as f32 + 0.5;
        for px in 0..out_w {
            let cx = px as f32 + 0.5;
            let mut min_d = f32::MAX;
            for s in &segs {
                let d = dist_point_to_segment(cx, cy, s.x0, s.y0, s.x1, s.y1);
                if d < min_d {
                    min_d = d;
                }
            }
            // Smooth 1px anti-aliasing around capsule boundary
            let edge = half_stroke - min_d;
            let cov = (edge + 0.5).clamp(0.0, 1.0);
            if cov > 0.0 {
                let alpha = (cov * 255.0).round() as u8;
                pixels[py * out_w + px] = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
            }
        }
    }

    ColorImage {
        size: [out_w, out_h],
        pixels,
    }
}

#[inline]
fn dist_point_to_segment(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-6 {
        return ((px - x0).powi(2) + (py - y0).powi(2)).sqrt();
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = x0 + t * dx;
    let proj_y = y0 + t * dy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

/// Visual test sheet for Gerbang F1 (`--demo-screen icon_sheet`) showing every vector icon & avatar variant.
pub fn render_design_system_sheet(ui: &mut egui::Ui) {
    use crate::theme::*;
    use crate::ui::avatar::{
        paint_circle_avatar, paint_squircle_avatar, paint_stacked_community_avatar,
    };

    egui::ScrollArea::vertical()
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(egui::Margin::same(28))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(rich_bold(
                        "WahaDesk Design System Sheet (Gerbang F1)",
                        22.0,
                        TEXT_BRIGHT,
                    ));
                    ui.add_space(6.0);
                    ui.label(rich_regular(
                        "Inter 4 bobot, 57 ikon vektor (16 FigCraft + ekstensi), dan semua varian avatar.",
                        13.0,
                        TEXT_SECONDARY,
                    ));
                    ui.add_space(18.0);

                    // Typography scale
                    ui.label(rich_semibold("Tipografi (Inter 4 Bobot)", 15.0, ACCENT_GREEN));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(rich_regular("Regular 13px", 13.0, TEXT_PRIMARY));
                        ui.add_space(16.0);
                        ui.label(rich_medium("Medium 15px", 15.0, TEXT_PRIMARY));
                        ui.add_space(16.0);
                        ui.label(rich_semibold("SemiBold 16px", 16.0, TEXT_BRIGHT));
                        ui.add_space(16.0);
                        ui.label(rich_bold("Bold 22px", 22.0, TEXT_BRIGHT));
                    });
                    ui.add_space(18.0);

                    // Avatar variants
                    ui.label(rich_semibold(
                        "Varian Avatar (26, 28, 40, 46, 104 + ring, squircle r=8/12, stacked komunitas)",
                        15.0,
                        ACCENT_GREEN,
                    ));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        for (diam, name, ring) in [
                            (26.0, "Contoh", None),
                            (28.0, "Andi Contoh", None),
                            (40.0, "Komunitas Demo", None),
                            (46.0, "Malik Demo", Some((2.0, ACCENT_GREEN))),
                            (104.0, "Grup Demo Komunitas", Some((2.0, BORDER_AVATAR_RING))),
                        ] {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::splat(diam + 6.0), egui::Sense::hover());
                            paint_circle_avatar(ui, r.center(), diam, name, None, ring);
                            ui.add_space(12.0);
                        }
                        let (sq1, _) =
                            ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
                        paint_squircle_avatar(ui, sq1, 8.0, "Komunitas Demo", None);
                        ui.add_space(12.0);
                        let (sq2, _) =
                            ui.allocate_exact_size(Vec2::splat(48.0), egui::Sense::hover());
                        paint_squircle_avatar(ui, sq2, 12.0, "Komunitas", None);
                        ui.add_space(12.0);
                        let (st, _) =
                            ui.allocate_exact_size(Vec2::splat(46.0), egui::Sense::hover());
                        paint_stacked_community_avatar(
                            ui,
                            st,
                            "Komunitas Pengembang Demo",
                            None,
                            "Komunitas Demo",
                            None,
                        );
                    });

                    ui.add_space(22.0);
                    ui.label(rich_semibold(
                        format!("Katalog Ikon Vektor ({} ikon)", Icon::ALL.len()),
                        15.0,
                        ACCENT_GREEN,
                    ));
                    ui.add_space(10.0);

                    egui::Grid::new("f1_icon_grid")
                        .num_columns(8)
                        .spacing([12.0, 12.0])
                        .show(ui, |ui| {
                            for (idx, &ic) in Icon::ALL.iter().enumerate() {
                                egui::Frame::new()
                                    .fill(BG_ELEVATED)
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(110.0);
                                        ui.vertical_centered(|ui| {
                                            let (r, _) = ui.allocate_exact_size(
                                                Vec2::splat(24.0),
                                                egui::Sense::hover(),
                                            );
                                            paint_icon(ui, ic, r, TEXT_BRIGHT);
                                            ui.add_space(6.0);
                                            ui.label(rich_regular(ic.label(), 11.0, TEXT_SECONDARY));
                                        });
                                    });
                                if (idx + 1) % 8 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vector_icon_rasterizes_with_visible_pixels() {
        for &ic in Icon::ALL {
            let img = rasterize_icon(ic, 48);
            assert!(img.size[0] >= 16 && img.size[1] >= 16);
            let opaque_count = img.pixels.iter().filter(|p| p.a() > 64).count();
            assert!(
                opaque_count >= 12,
                "Icon {:?} rasterized too few visible pixels ({opaque_count})",
                ic
            );
        }
    }

    #[test]
    fn no_banned_interface_emoji_in_ui_modules() {
        // F1-04: verify zero interface-icon emojis remain in crates/app/src/ui/*.rs
        let banned = [
            '💬', '📢', '👥', '🗄', '⚙', '🖼', '🔍', '📎', '🎤', '⏹', '💻', '🔒', '📅', 'ℹ', '☑',
            '🔕', '🎨', '🏷', '🧹', '🚪', '🎬', '📄', '⏸', '🔇', '🔊',
        ];
        let ui_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("ui");
        for entry in std::fs::read_dir(&ui_dir).expect("read src/ui") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("icons.rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).expect("read ui source");
            for ch in banned {
                assert!(
                    !src.contains(ch),
                    "Banned UI emoji icon '{ch}' found in {} (violates F1-04)",
                    path.display()
                );
            }
        }
    }
}
