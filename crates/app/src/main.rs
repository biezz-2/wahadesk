mod embedded_engine;
mod theme;
mod ui;
mod voice;
mod worker;

use chrono::{Local, TimeZone};
use directories::ProjectDirs;
use eframe::egui;
use qrcode::{Color as QrColor, QrCode};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use voice::VoiceRecorder;
use wahadesk_core::{
    Account, Chat, ConnectionKind, ConnectionTestResult, Message, MessageDirection, SecurityEvent,
    WahaInstance,
};
use wahadesk_storage::DEFAULT_RETENTION_DAYS;
use wahadesk_waha_client::{SendOutcome, WsAuthMode};
use worker::{spawn_worker, AppCommand, AppEvent, WorkerHandle, WsConnectionState};

use theme::{
    apply_figcraft_dark_theme, ACCENT_GREEN, ACTIVE_PILL_BG, ACTIVE_PILL_TEXT, BG_INPUT,
    BG_NAV_RAIL, BG_SELECTED, BG_SURFACE, BORDER_DIVIDER_SOFT, BORDER_SUBTLE, BUBBLE_IN,
    BUBBLE_OUT, ICON_MUTED, SIDEBAR_W, TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY, WINDOW_DEFAULT_H,
    WINDOW_DEFAULT_W,
};
use ui::{
    CalendarPickerState, ChatFilter, MediaHubTab, NavTab, RightDrawerMode, SettingsSection,
    StatusItem,
};

// Compatibility aliases mapped 1:1 to FigCraft tokens
const BG_SIDEBAR: egui::Color32 = BG_SURFACE;
const BG_CHAT_CANVAS: egui::Color32 = BG_SURFACE;
const BG_HEADER: egui::Color32 = BG_INPUT;
const BG_CHAT_SELECTED: egui::Color32 = BG_SELECTED;
const BG_BUBBLE_OUT: egui::Color32 = BUBBLE_OUT;
const BG_BUBBLE_IN: egui::Color32 = BUBBLE_IN;
const TEXT_MUTED: egui::Color32 = TEXT_SECONDARY;

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let db_path = default_db_path();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WINDOW_DEFAULT_W, WINDOW_DEFAULT_H])
            .with_min_inner_size([900.0, 580.0])
            .with_title("WahaDesk"),
        ..Default::default()
    };

    eframe::run_native(
        "WahaDesk",
        options,
        Box::new(move |cc| {
            configure_system_fonts(&cc.egui_ctx);
            apply_figcraft_dark_theme(&cc.egui_ctx);
            Ok(Box::new(WahaDeskApp::new(cc.egui_ctx.clone(), db_path)))
        }),
    )
}

/// Loads Windows/Linux system fallback fonts so Unicode symbols & emoji do not render as `□`.
fn configure_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates: &[(&str, &str)] = &[
        ("win_segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("win_segoe_sym", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("win_segoe_emoji", "C:\\Windows\\Fonts\\seguiemj.ttf"),
        (
            "linux_dejavu",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ),
        (
            "linux_noto_sym",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        ),
    ];

    for (name, path) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                (*name).to_string(),
                egui::FontData::from_owned(bytes).into(),
            );
            if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                prop.push((*name).to_string());
            }
            if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                mono.push((*name).to_string());
            }
        }
    }
    ctx.set_fonts(fonts);
}

fn default_db_path() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("io", "wahadesk", "WahaDesk") {
        dirs.data_local_dir().join("cache.db")
    } else {
        PathBuf::from("wahadesk-cache.db")
    }
}

fn build_qr_texture(ctx: &egui::Context, qr_raw: &str) -> Option<egui::TextureHandle> {
    let code = QrCode::new(qr_raw.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4usize;
    let scale = 6usize;
    let total = (width + quiet * 2) * scale;

    let mut pixels = vec![egui::Color32::WHITE; total * total];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == QrColor::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        pixels[py * total + px] = egui::Color32::BLACK;
                    }
                }
            }
        }
    }

    let image = egui::ColorImage {
        size: [total, total],
        pixels,
    };
    Some(ctx.load_texture("wahadesk_qr_visual", image, egui::TextureOptions::NEAREST))
}

fn format_short_time_with_today(ts: i64, today: chrono::NaiveDate) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let d = dt.date_naive();
    if d == today {
        dt.format("%H:%M").to_string()
    } else if (today - d).num_days() == 1 {
        "Kemarin".to_string()
    } else {
        dt.format("%d/%m/%y").to_string()
    }
}

fn sender_name_color(seed: &str) -> egui::Color32 {
    const COLORS: [egui::Color32; 6] = [
        egui::Color32::from_rgb(233, 150, 122), // warm coral
        egui::Color32::from_rgb(83, 189, 235),  // sky blue
        egui::Color32::from_rgb(37, 211, 102),  // whatsapp green
        egui::Color32::from_rgb(229, 130, 178), // rose pink
        egui::Color32::from_rgb(245, 195, 75),  // amber gold
        egui::Color32::from_rgb(165, 148, 249), // soft violet
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    COLORS[hash % COLORS.len()]
}

fn avatar_color(seed: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 6] = [
        egui::Color32::from_rgb(0, 128, 105),
        egui::Color32::from_rgb(42, 117, 179),
        egui::Color32::from_rgb(138, 79, 158),
        egui::Color32::from_rgb(186, 104, 60),
        egui::Color32::from_rgb(56, 142, 142),
        egui::Color32::from_rgb(120, 110, 180),
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()]
}

fn initials_from_name(name: &str) -> String {
    let clean = name.split('@').next().unwrap_or(name).trim();
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{a}{b}").to_uppercase()
    } else {
        clean.chars().take(2).collect::<String>().to_uppercase()
    }
}

fn draw_avatar(ui: &mut egui::Ui, name: &str, radius: f32) {
    draw_avatar_or_photo(ui, name, radius, None);
}

fn draw_avatar_or_photo(
    ui: &mut egui::Ui,
    name: &str,
    radius: f32,
    photo: Option<&egui::TextureHandle>,
) {
    let size = egui::vec2(radius * 2.0, radius * 2.0);
    if let Some(tex) = photo {
        ui.add(egui::Image::new(tex).fit_to_exact_size(size));
    } else {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), radius, avatar_color(name));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initials_from_name(name),
            egui::FontId::proportional(radius * 0.78),
            egui::Color32::WHITE,
        );
    }
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let single_line = s.replace('\n', " ");
    let mut chars = single_line.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}...")
    } else {
        out
    }
}

struct WahaDeskApp {
    worker: WorkerHandle,
    data_dir: PathBuf,
    nav_tab: NavTab,
    settings_section: SettingsSection,
    settings_search: String,

    instances: Vec<WahaInstance>,
    accounts: Vec<Account>,
    ws_states: HashMap<String, WsConnectionState>,
    ws_auth_mode: WsAuthMode,
    selected_account_id: Option<String>,
    chats: Vec<Chat>,
    selected_chat_id: Option<String>,
    messages: Vec<Message>,
    scroll_to_bottom_frames: u8,
    reply_target: Option<(String, String, String)>,

    // Media textures & synced stickers in memory
    media_textures: HashMap<String, egui::TextureHandle>,
    media_requested: HashSet<String>,
    avatar_textures: HashMap<String, egui::TextureHandle>,
    avatar_requested: HashSet<String>,
    stickers: Vec<(String, egui::TextureHandle)>,
    show_sticker_drawer: bool,
    auto_download_media: bool,
    stay_logged_in: bool,
    hide_notif_preview: bool,

    // Voice recorder
    voice_recorder: VoiceRecorder,

    // Filters & search
    chat_filter: ChatFilter,
    show_new_chat: bool,
    new_chat_phone: String,
    search_query: String,
    search_results: Vec<Message>,
    composer_text: String,
    sending_in_flight: bool,
    ambiguous_send_warning: bool,

    // Multi-account add form
    new_account_name: String,

    // In-memory visual QR code
    qr_session: Option<String>,
    qr_texture: Option<egui::TextureHandle>,

    // Remote WAHA form inside Settings
    form_name: String,
    form_url: String,
    form_kind: ConnectionKind,
    form_api_key: String,
    form_ca_path: String,
    last_test_result: Option<ConnectionTestResult>,

    // Settings & diagnostics
    retention_days: i64,
    media_dir_input: String,
    security_events: Vec<SecurityEvent>,
    confirm_wipe_all: bool,
    banner_info: Option<String>,
    banner_error: Option<String>,

    // FigCraft 16-screen UI state
    bootstrapping: bool,
    explicit_qr_mode: bool,
    right_drawer: RightDrawerMode,
    drawer_search_query: String,
    calendar: CalendarPickerState,
    chat_options_open: bool,
    chat_options_anchor: egui::Pos2,
    label_filter_open: bool,
    label_filter_anchor: egui::Pos2,
    selected_label: Option<String>,
    favorite_chats: HashSet<String>,
    muted_chats: HashSet<String>,
    chat_labels: HashMap<String, HashSet<String>>,
    statuses: Vec<StatusItem>,
    active_status_idx: Option<usize>,
    status_reply_draft: String,
    media_hub_open: bool,
    media_hub_tab: MediaHubTab,
    media_viewer: ui::media_viewer::InAppMediaViewer,
}

impl WahaDeskApp {
    fn new(ctx: egui::Context, db_path: PathBuf) -> Self {
        let data_dir = db_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let worker = spawn_worker(ctx, db_path);
        let _ = worker.cmd_tx.send(AppCommand::Bootstrap);

        Self {
            worker,
            data_dir,
            nav_tab: NavTab::Chats,
            settings_section: SettingsSection::AccountsAndDevices,
            settings_search: String::new(),
            instances: Vec::new(),
            accounts: Vec::new(),
            ws_states: HashMap::new(),
            ws_auth_mode: WsAuthMode::Header,
            selected_account_id: None,
            chats: Vec::new(),
            selected_chat_id: None,
            messages: Vec::new(),
            scroll_to_bottom_frames: 0,
            reply_target: None,
            media_textures: HashMap::new(),
            media_requested: HashSet::new(),
            avatar_textures: HashMap::new(),
            avatar_requested: HashSet::new(),
            stickers: Vec::new(),
            show_sticker_drawer: false,
            auto_download_media: true,
            stay_logged_in: true,
            hide_notif_preview: false,
            voice_recorder: VoiceRecorder::default(),
            chat_filter: ChatFilter::All,
            show_new_chat: false,
            new_chat_phone: String::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            composer_text: String::new(),
            sending_in_flight: false,
            ambiguous_send_warning: false,
            new_account_name: "akun-2".into(),
            qr_session: None,
            qr_texture: None,
            form_name: "WAHA Remote".into(),
            form_url: "https://waha.example.com".into(),
            form_kind: ConnectionKind::Remote,
            form_api_key: String::new(),
            form_ca_path: String::new(),
            last_test_result: None,
            retention_days: DEFAULT_RETENTION_DAYS,
            media_dir_input: String::new(),
            security_events: Vec::new(),
            confirm_wipe_all: false,
            banner_info: None,
            banner_error: None,
            bootstrapping: true,
            explicit_qr_mode: false,
            right_drawer: RightDrawerMode::None,
            drawer_search_query: String::new(),
            calendar: CalendarPickerState::default(),
            chat_options_open: false,
            chat_options_anchor: egui::pos2(0.0, 0.0),
            label_filter_open: false,
            label_filter_anchor: egui::pos2(0.0, 0.0),
            selected_label: None,
            favorite_chats: HashSet::new(),
            muted_chats: HashSet::new(),
            chat_labels: HashMap::new(),
            statuses: Vec::new(),
            active_status_idx: None,
            status_reply_draft: String::new(),
            media_hub_open: false,
            media_hub_tab: MediaHubTab::Media,
            media_viewer: ui::media_viewer::InAppMediaViewer::default(),
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.worker.evt_rx.try_recv() {
            match ev {
                AppEvent::LoadedState {
                    instances,
                    accounts,
                    retention_days,
                    media_dir,
                    auto_select_account,
                } => {
                    self.bootstrapping = false;
                    self.instances = instances;
                    self.accounts = accounts;
                    self.retention_days = retention_days;
                    if self.media_dir_input.is_empty() {
                        self.media_dir_input = media_dir;
                    }
                    if self.selected_account_id.is_none() || auto_select_account.is_some() {
                        if let Some(acc) = auto_select_account {
                            self.selected_account_id = Some(acc);
                        }
                    }
                }
                AppEvent::ConnectionTested(res) => {
                    self.last_test_result = Some(res);
                }
                AppEvent::InstanceSaved(inst) => {
                    self.form_api_key.clear();
                    self.banner_error = None;
                    self.banner_info = Some(format!(
                        "Instance '{}' tersimpan. API key disimpan aman di OS Keyring.",
                        inst.name
                    ));
                    let _ = self.worker.cmd_tx.send(AppCommand::RefreshSessions {
                        instance_id: inst.id.clone(),
                        include_stopped: true,
                    });
                    let _ = self.worker.cmd_tx.send(AppCommand::ConnectWebSocket {
                        instance_id: inst.id,
                        auth_mode: self.ws_auth_mode,
                    });
                }
                AppEvent::SessionsRefreshed { accounts, .. } => {
                    self.accounts = accounts;
                    self.banner_error = None;
                }
                AppEvent::QrLoaded {
                    session_name,
                    qr_raw,
                } => {
                    let has_working = self.accounts.iter().any(|a| a.status == "WORKING");
                    let target_is_working = self
                        .accounts
                        .iter()
                        .any(|a| a.session_name == session_name && a.status == "WORKING");
                    if !target_is_working && (!has_working || self.explicit_qr_mode) {
                        self.qr_session = Some(session_name);
                        self.qr_texture = build_qr_texture(ctx, &qr_raw);
                        if self.explicit_qr_mode {
                            self.nav_tab = NavTab::Chats;
                        }
                    }
                }
                AppEvent::QrCleared => {
                    self.explicit_qr_mode = false;
                    self.qr_session = None;
                    self.qr_texture = None;
                }
                AppEvent::StatusesLoaded(list) => {
                    let viewed_ids: HashSet<String> = self
                        .statuses
                        .iter()
                        .filter(|st| st.viewed)
                        .map(|st| st.id.clone())
                        .collect();
                    let today = Local::now().date_naive();
                    let palette = [
                        egui::Color32::from_rgb(0x2A, 0x39, 0x42),
                        egui::Color32::from_rgb(0x3B, 0x4A, 0x54),
                        egui::Color32::from_rgb(0x24, 0x4A, 0x3E),
                        egui::Color32::from_rgb(0x4B, 0x3B, 0x5C),
                        egui::Color32::from_rgb(0x33, 0x41, 0x55),
                        egui::Color32::from_rgb(0x4D, 0x3D, 0x2A),
                    ];
                    let acc_id_opt = self.selected_account_id.clone();
                    self.statuses = list
                        .into_iter()
                        .enumerate()
                        .map(|(i, rs)| {
                            if let Some(ref acc_id) = acc_id_opt {
                                if !rs.sender_jid.is_empty()
                                    && !self.avatar_textures.contains_key(&rs.sender_jid)
                                    && self.avatar_requested.insert(rs.sender_jid.clone())
                                {
                                    let _ = self.worker.cmd_tx.send(AppCommand::FetchAvatar {
                                        account_id: acc_id.clone(),
                                        chat_id: rs.sender_jid.clone(),
                                    });
                                }
                                if matches!(rs.msg_type.as_str(), "image" | "video" | "gif")
                                    && !self.media_textures.contains_key(&rs.id)
                                    && self.media_requested.insert(rs.id.clone())
                                {
                                    let _ = self.worker.cmd_tx.send(AppCommand::FetchMedia {
                                        account_id: acc_id.clone(),
                                        message_id: rs.id.clone(),
                                        open_after: false,
                                        thumb_only: true,
                                    });
                                }
                            }
                            let ts_label = Local
                                .timestamp_opt(rs.timestamp, 0)
                                .single()
                                .map(|dt| {
                                    if dt.date_naive() == today {
                                        format!("Hari ini pukul {}", dt.format("%H.%M"))
                                    } else {
                                        format!("{}", dt.format("%d/%m/%Y %H.%M"))
                                    }
                                })
                                .unwrap_or_else(|| "Baru saja".to_string());
                            let name = if rs.sender_name.is_empty() {
                                rs.sender_jid
                                    .split('@')
                                    .next()
                                    .unwrap_or("Kontak")
                                    .to_string()
                            } else {
                                rs.sender_name
                            };
                            StatusItem {
                                viewed: viewed_ids.contains(&rs.id),
                                id: rs.id,
                                sender_jid: rs.sender_jid,
                                name,
                                timestamp_label: ts_label,
                                caption: rs.body,
                                msg_type: rs.msg_type,
                                media_path: if rs.media_path.is_empty() {
                                    None
                                } else {
                                    Some(rs.media_path)
                                },
                                accent: palette[i % palette.len()],
                            }
                        })
                        .collect();
                }
                AppEvent::ChatsLoaded {
                    account_id, chats, ..
                } => {
                    if self.selected_account_id.is_none()
                        || self.selected_account_id.as_deref() == Some(account_id.as_str())
                    {
                        self.selected_account_id = Some(account_id);
                        self.chats = chats;
                    }
                }
                AppEvent::MessagesLoaded {
                    account_id,
                    chat_id,
                    messages,
                    ..
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.selected_chat_id = Some(chat_id);
                        self.messages = messages;
                        self.scroll_to_bottom_frames = 4;
                        if self.auto_download_media {
                            self.request_missing_media(&account_id);
                        }
                    }
                }
                AppEvent::IncomingMessage {
                    account_id,
                    chat_id,
                    message,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                            chat.last_message_ts = Some(message.timestamp);
                            chat.last_message_preview = Some(message.body.clone());
                            if self.selected_chat_id.as_deref() != Some(chat_id.as_str())
                                && message.direction == MessageDirection::Inbound
                            {
                                chat.unread_count += 1;
                            }
                        } else {
                            self.chats.insert(
                                0,
                                Chat {
                                    account_id: account_id.clone(),
                                    chat_id: chat_id.clone(),
                                    name: chat_id.clone(),
                                    unread_count: 1,
                                    last_message_ts: Some(message.timestamp),
                                    last_message_preview: Some(message.body.clone()),
                                    picture_ref: None,
                                    is_archived: false,
                                    is_pinned: false,
                                    is_channel: chat_id.ends_with("@newsletter"),
                                },
                            );
                        }
                        self.chats.sort_by(|a, b| {
                            b.last_message_ts
                                .unwrap_or(0)
                                .cmp(&a.last_message_ts.unwrap_or(0))
                        });

                        if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                            let is_media =
                                message.msg_type == "image" || message.msg_type == "sticker";
                            let mid = message.message_id.clone();
                            if let Some(existing) = self
                                .messages
                                .iter_mut()
                                .find(|m| m.message_id == message.message_id)
                            {
                                *existing = message;
                            } else {
                                self.messages.push(message);
                                self.scroll_to_bottom_frames = 4;
                            }
                            if is_media
                                && self.auto_download_media
                                && self.media_requested.insert(mid.clone())
                            {
                                let _ = self.worker.cmd_tx.send(AppCommand::FetchMedia {
                                    account_id,
                                    message_id: mid,
                                    open_after: false,
                                    thumb_only: false,
                                });
                            }
                        }
                    }
                }
                AppEvent::MediaImageLoaded {
                    message_id, image, ..
                } => {
                    let tex = ctx.load_texture(
                        format!("media_{message_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.media_textures.insert(message_id, tex);
                }
                AppEvent::MediaFileReady {
                    message_id,
                    local_path,
                } => {
                    let mut caption = String::new();
                    let mut title = String::from("Media");
                    let mut is_video_hint = false;
                    if let Some(m) = self
                        .messages
                        .iter_mut()
                        .find(|m| m.message_id == message_id)
                    {
                        m.media_ref = Some(local_path.clone());
                        caption = m.body.clone();
                        title = m
                            .sender_name
                            .clone()
                            .unwrap_or_else(|| "Media Obrolan".into());
                        is_video_hint = matches!(m.msg_type.as_str(), "video" | "gif");
                    } else if let Some(st) = self.statuses.iter().find(|s| s.id == message_id) {
                        caption = st.caption.clone();
                        title = format!("Status • {}", st.name);
                        is_video_hint = matches!(st.msg_type.as_str(), "video" | "gif");
                    }
                    let path_buf = PathBuf::from(&local_path);
                    let ext = path_buf
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if is_video_hint
                        || matches!(
                            ext.as_str(),
                            "jpg"
                                | "jpeg"
                                | "png"
                                | "webp"
                                | "bmp"
                                | "mp4"
                                | "webm"
                                | "mov"
                                | "mkv"
                                | "avi"
                                | "gif"
                        )
                    {
                        self.media_viewer
                            .open_media(ctx, path_buf, title, caption, is_video_hint);
                    } else {
                        let _ = open::that(&local_path);
                    }
                }
                AppEvent::AvatarLoaded { chat_id, image } => {
                    let tex = ctx.load_texture(
                        format!("avatar_{chat_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.avatar_textures.insert(chat_id, tex);
                }
                AppEvent::StickersLoaded(items) => {
                    self.stickers = items
                        .into_iter()
                        .map(|(hash, img)| {
                            let tex = ctx.load_texture(
                                format!("stk_{hash}"),
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            (hash, tex)
                        })
                        .collect();
                }
                AppEvent::SessionStatusUpdated { account_id, status } => {
                    if let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                        acc.status = status;
                    }
                }
                AppEvent::WsStatusChanged { instance_id, state } => {
                    self.ws_states.insert(instance_id, state);
                }
                AppEvent::SendResult { outcome, .. } => {
                    self.sending_in_flight = false;
                    match outcome {
                        Ok(SendOutcome::Sent { .. }) => {
                            self.composer_text.clear();
                            self.ambiguous_send_warning = false;
                            self.banner_error = None;
                        }
                        Ok(SendOutcome::AmbiguousTimeout) => {
                            self.ambiguous_send_warning = true;
                        }
                        Ok(SendOutcome::ReadOnly403) => {
                            if let Some(acc) = self.current_account_mut() {
                                acc.read_only = true;
                            }
                            self.banner_info = Some(
                                "Mode baca-saja (403): API key tidak memiliki scope 'send' (FR-022)."
                                    .into(),
                            );
                        }
                        Err(e) => {
                            self.banner_error = Some(e);
                        }
                    }
                }
                AppEvent::SearchResults(res) => {
                    self.search_results = res;
                }
                AppEvent::AccountWiped {
                    account_id,
                    guidance,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.selected_account_id = None;
                        self.selected_chat_id = None;
                        self.chats.clear();
                        self.messages.clear();
                    }
                    self.banner_info = Some(guidance);
                }
                AppEvent::InstanceWiped {
                    instance_id,
                    guidance,
                } => {
                    self.ws_states.remove(&instance_id);
                    self.selected_account_id = None;
                    self.selected_chat_id = None;
                    self.chats.clear();
                    self.messages.clear();
                    self.banner_info = Some(guidance);
                    self.confirm_wipe_all = false;
                }
                AppEvent::SecurityEventsLoaded(evs) => {
                    self.security_events = evs;
                }
                AppEvent::StatusNotice(msg) => {
                    self.banner_info = Some(msg);
                }
                AppEvent::Error(err) => {
                    self.banner_error = Some(err);
                }
            }
        }
    }

    fn request_missing_media(&mut self, account_id: &str) {
        let mut requested_this_batch = 0usize;
        for m in self.messages.iter().rev() {
            if requested_this_batch >= 12 {
                break;
            }
            let is_video_or_gif = m.msg_type == "video"
                || m.msg_type == "gif"
                || m.body.starts_with("[Video]")
                || m.body.starts_with("[GIF]");
            let is_image_or_sticker = m.msg_type == "image"
                || m.msg_type == "sticker"
                || m.body.starts_with("[Foto]")
                || m.body.starts_with("[Gambar]")
                || m.body.starts_with("[Stiker]");
            if (is_image_or_sticker || is_video_or_gif)
                && !self.media_textures.contains_key(&m.message_id)
                && self.media_requested.insert(m.message_id.clone())
            {
                requested_this_batch += 1;
                let _ = self.worker.cmd_tx.send(AppCommand::FetchMedia {
                    account_id: account_id.to_string(),
                    message_id: m.message_id.clone(),
                    open_after: false,
                    thumb_only: is_video_or_gif,
                });
            }
        }
    }

    fn current_account(&self) -> Option<&Account> {
        let id = self.selected_account_id.as_deref()?;
        self.accounts.iter().find(|a| a.id == id)
    }

    fn current_account_mut(&mut self) -> Option<&mut Account> {
        let id = self.selected_account_id.clone()?;
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    fn current_chat(&self) -> Option<&Chat> {
        let id = self.selected_chat_id.as_deref()?;
        self.chats.iter().find(|c| c.chat_id == id)
    }

    fn trigger_send(&mut self) {
        if self.sending_in_flight || self.composer_text.trim().is_empty() {
            return;
        }
        let Some(account_id) = self.selected_account_id.clone() else {
            return;
        };
        let Some(chat_id) = self.selected_chat_id.clone() else {
            return;
        };
        self.sending_in_flight = true;
        self.ambiguous_send_warning = false;
        let reply_to = self.reply_target.take();
        let _ = self.worker.cmd_tx.send(AppCommand::SendMessage {
            account_id,
            chat_id,
            text: self.composer_text.trim().to_string(),
            reply_to,
        });
    }
}

impl eframe::App for WahaDeskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_sticker_drawer = false;
            self.confirm_wipe_all = false;
        }

        // Screen 2: WhatsApp Web — Loading (Sinkronisasi) during initial bootstrap
        if self.bootstrapping {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    ui::login_loading::render_loading_screen(
                        ui,
                        "Menyinkronkan sesi, kontak, dan pesan lokal Anda...",
                    );
                });
            return;
        }

        // Screen 1: WhatsApp Web — Login (Light Mode) ONLY when no account is connected OR user explicitly opened QR pairing
        let has_connected = self.accounts.iter().any(|a| a.status == "WORKING");
        let qr_active = (!has_connected || self.explicit_qr_mode)
            && (self.qr_texture.is_some() || self.qr_session.is_some())
            && self.nav_tab != NavTab::Settings;
        if qr_active {
            let sess_title = self
                .qr_session
                .clone()
                .unwrap_or_else(|| "default".to_string());
            let mut login_action = ui::login_loading::LoginAction::None;
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::LOGIN_BG)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    login_action = ui::login_loading::render_login_screen(
                        ui,
                        &sess_title,
                        self.qr_texture.as_ref(),
                        &mut self.stay_logged_in,
                        has_connected,
                    );
                });
            match login_action {
                ui::login_loading::LoginAction::RefreshQr => {
                    if let Some(acc) = self.current_account().cloned() {
                        let _ = self.worker.cmd_tx.send(AppCommand::FetchQr {
                            instance_id: acc.instance_id,
                            session_name: acc.session_name,
                        });
                    }
                }
                ui::login_loading::LoginAction::OpenRemoteSettings => {
                    self.nav_tab = NavTab::Settings;
                    self.settings_section = SettingsSection::AccountsAndDevices;
                }
                ui::login_loading::LoginAction::CancelToChats => {
                    self.explicit_qr_mode = false;
                    self.qr_texture = None;
                    self.qr_session = None;
                }
                ui::login_loading::LoginAction::None => {}
            }
            return;
        }

        if let Some(err) = self.banner_error.clone() {
            egui::TopBottomPanel::top("error_banner")
                .frame(
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(75, 25, 25))
                        .inner_margin(6.0),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 160, 160),
                            format!("Galat: {err}"),
                        );
                        if ui.small_button("Tutup").clicked() {
                            self.banner_error = None;
                        }
                    });
                });
        }

        if let Some(info) = self.banner_info.clone() {
            egui::TopBottomPanel::top("info_banner")
                .frame(egui::Frame::new().fill(ACTIVE_PILL_BG).inner_margin(6.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(ACTIVE_PILL_TEXT, info);
                        if ui.small_button("Tutup").clicked() {
                            self.banner_info = None;
                        }
                    });
                });
        }

        // Col 1: Left Navigation Rail (64px, #1D1F1F)
        let total_unread: u32 = self
            .chats
            .iter()
            .filter(|c| !c.is_archived && c.unread_count > 0)
            .count() as u32;
        let unviewed_statuses = self.statuses.iter().filter(|s| !s.viewed).count();
        let channels_count = self
            .chats
            .iter()
            .filter(|c| c.is_channel || c.chat_id.ends_with("@newsletter"))
            .count();
        let archived_count = self.chats.iter().filter(|c| c.is_archived).count();
        let account_initial = self
            .current_account()
            .and_then(|a| a.display_name.as_deref().or(Some(a.session_name.as_str())))
            .and_then(|s| s.chars().next())
            .unwrap_or('A')
            .to_uppercase()
            .to_string();

        match ui::nav_rail::render_nav_rail(
            ctx,
            self.nav_tab,
            total_unread,
            unviewed_statuses,
            channels_count,
            archived_count,
            &account_initial,
        ) {
            ui::nav_rail::NavRailAction::SelectTab(tab) => {
                self.nav_tab = tab;
                if tab == NavTab::Settings {
                    self.right_drawer = RightDrawerMode::None;
                    let _ = self.worker.cmd_tx.send(AppCommand::LoadSecurityEvents);
                } else if tab == NavTab::Status {
                    self.right_drawer = RightDrawerMode::None;
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        let _ = self
                            .worker
                            .cmd_tx
                            .send(AppCommand::LoadStatuses { account_id: acc_id });
                    }
                }
            }
            ui::nav_rail::NavRailAction::OpenMediaHub => {
                self.media_hub_open = true;
            }
            ui::nav_rail::NavRailAction::None => {}
        }

        // Col 4: Right Drawer (412px, #161717) — Info Grup (Screen 5) or Cari Pesan + Kalender (Screens 10 & 11)
        if !matches!(self.nav_tab, NavTab::Settings | NavTab::Status)
            && self.right_drawer != RightDrawerMode::None
        {
            let active_chat = self.current_chat().cloned();
            match ui::right_drawer::render_right_drawer(
                ctx,
                self.right_drawer,
                active_chat.as_ref(),
                &self.messages,
                &self.media_textures,
                &self.avatar_textures,
                &mut self.drawer_search_query,
                &mut self.calendar,
            ) {
                ui::right_drawer::RightDrawerAction::Close => {
                    self.right_drawer = RightDrawerMode::None;
                }
                ui::right_drawer::RightDrawerAction::OpenMediaHub(tab) => {
                    self.media_hub_tab = tab;
                    self.media_hub_open = true;
                }
                ui::right_drawer::RightDrawerAction::None => {}
            }
        }

        // Col 2 (412px) + Col 3 (964px / 552px)
        match self.nav_tab {
            NavTab::Settings => self.render_settings_view(ctx),
            NavTab::Status => self.render_status_tab(ctx),
            NavTab::Chats | NavTab::Channels | NavTab::Communities | NavTab::Archived => {
                self.render_chats_view(ctx);
            }
        }

        // Screen 12: Menu Opsi Chat Popover (248x436, #232626)
        let is_group_chat = self
            .selected_chat_id
            .as_deref()
            .map(|id| id.ends_with("@g.us") || id.ends_with("@newsletter"))
            .unwrap_or(false);
        let is_fav_chat = self
            .selected_chat_id
            .as_deref()
            .map(|id| self.favorite_chats.contains(id))
            .unwrap_or(false);
        match ui::overlays::render_chat_options_popover(
            ctx,
            &mut self.chat_options_open,
            self.chat_options_anchor,
            is_group_chat,
            is_fav_chat,
        ) {
            ui::overlays::ChatMenuAction::OpenGroupInfo => {
                self.right_drawer = RightDrawerMode::GroupInfo;
            }
            ui::overlays::ChatMenuAction::OpenSearch => {
                self.right_drawer = RightDrawerMode::SearchMessages;
            }
            ui::overlays::ChatMenuAction::OpenMediaHub => {
                self.media_hub_tab = MediaHubTab::Media;
                self.media_hub_open = true;
            }
            ui::overlays::ChatMenuAction::ToggleFavorite => {
                if let Some(cid) = self.selected_chat_id.clone() {
                    if !self.favorite_chats.remove(&cid) {
                        self.favorite_chats.insert(cid);
                    }
                }
            }
            ui::overlays::ChatMenuAction::CloseChat => {
                self.selected_chat_id = None;
                self.right_drawer = RightDrawerMode::None;
            }
            ui::overlays::ChatMenuAction::Notify(msg) => {
                if msg.contains("disenyapkan") {
                    if let Some(cid) = self.selected_chat_id.clone() {
                        if self.muted_chats.remove(&cid) {
                            self.banner_info = Some("Notifikasi obrolan diaktifkan kembali".into());
                        } else {
                            self.muted_chats.insert(cid);
                            self.banner_info = Some("Notifikasi obrolan disenyapkan".into());
                        }
                    }
                } else if msg.contains("label") {
                    if let Some(cid) = self.selected_chat_id.clone() {
                        let lbl = self
                            .selected_label
                            .clone()
                            .unwrap_or_else(|| "Penting".to_string());
                        self.chat_labels.entry(cid).or_default().insert(lbl.clone());
                        self.banner_info = Some(format!("Obrolan ditambahkan ke daftar '{lbl}'"));
                    }
                } else if msg.contains("Privasi") {
                    self.nav_tab = NavTab::Settings;
                    self.settings_section = SettingsSection::Privacy;
                } else {
                    self.banner_info = Some(msg);
                }
            }
            ui::overlays::ChatMenuAction::None => {}
        }

        // Screen 13: Filter Daftar & Label Dropdown (224x324, #232626)
        if let Some(notice) = ui::overlays::render_label_filter_dropdown(
            ctx,
            &mut self.label_filter_open,
            self.label_filter_anchor,
            &mut self.selected_label,
        ) {
            self.banner_info = Some(notice);
        }

        // Screen 9: Status Viewer Fullscreen Overlay (#0B0C0C)
        match ui::status_view::render_status_viewer_overlay(
            ctx,
            &mut self.statuses,
            &mut self.active_status_idx,
            &self.media_textures,
            &mut self.status_reply_draft,
        ) {
            ui::status_view::StatusViewerAction::OpenMedia { status_id } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    let _ = self.worker.cmd_tx.send(AppCommand::FetchMedia {
                        account_id: acc_id,
                        message_id: status_id,
                        open_after: true,
                        thumb_only: false,
                    });
                }
            }
            ui::status_view::StatusViewerAction::SendReply {
                sender_jid,
                sender_name,
                text,
            } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    if !sender_jid.is_empty() {
                        let _ = self.worker.cmd_tx.send(AppCommand::SendMessage {
                            account_id: acc_id,
                            chat_id: sender_jid,
                            text,
                            reply_to: None,
                        });
                        self.banner_info = Some(format!("Balasan status dikirim ke {sender_name}"));
                    }
                }
            }
            ui::status_view::StatusViewerAction::None => {}
        }

        // Screens 14, 15, 16: Media Hub Modal (1152x812, radius 18px, scrim rgba(11,12,12,0.72))
        let hub_chat_title = self
            .current_chat()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Semua Obrolan".to_string());
        match ui::media_hub::render_media_hub_modal(
            ctx,
            &mut self.media_hub_open,
            &mut self.media_hub_tab,
            &hub_chat_title,
            &self.messages,
            &self.media_textures,
        ) {
            ui::media_hub::MediaHubAction::OpenLocalFile(path) => {
                let pb = PathBuf::from(&path);
                let ext = pb
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    ext.as_str(),
                    "jpg"
                        | "jpeg"
                        | "png"
                        | "webp"
                        | "bmp"
                        | "mp4"
                        | "webm"
                        | "mov"
                        | "mkv"
                        | "avi"
                        | "gif"
                ) {
                    let is_vid =
                        matches!(ext.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi" | "gif");
                    let name = pb
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Media")
                        .to_string();
                    self.media_viewer
                        .open_media(ctx, pb, name, String::new(), is_vid);
                } else {
                    let _ = open::that(&path);
                }
            }
            ui::media_hub::MediaHubAction::OpenUrl(url) => {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            ui::media_hub::MediaHubAction::None => {}
        }

        // In-App Photo Lightbox & Native Video Player (zero external media player popup)
        self.media_viewer.render(ctx);

        if self.confirm_wipe_all {
            egui::Window::new("Konfirmasi Putuskan & Hapus Semua Data (FR-017)")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Tindakan ini akan menghapus seluruh cache pesan lokal, media, sesi WhatsApp lokal, dan API key di OS Keyring.");
                    ui.horizontal(|ui| {
                        if ui.button("Ya, Hapus Semua Data Lokal").clicked() {
                            for inst in self.instances.clone() {
                                let _ = self.worker.cmd_tx.send(AppCommand::WipeInstance {
                                    instance_id: inst.id,
                                });
                            }
                            self.confirm_wipe_all = false;
                        }
                        if ui.button("Batal").clicked() {
                            self.confirm_wipe_all = false;
                        }
                    });
                });
        }
    }
}

impl WahaDeskApp {
    fn render_status_tab(&mut self, ctx: &egui::Context) {
        let my_name = self
            .current_account()
            .and_then(|a| a.display_name.clone())
            .unwrap_or_else(|| "Anda".to_string());

        egui::SidePanel::left("figcraft_status_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
                match ui::status_view::render_status_sidebar(
                    ui,
                    &self.statuses,
                    &self.avatar_textures,
                    &my_name,
                ) {
                    ui::status_view::StatusSidebarAction::OpenStatus(idx) => {
                        self.active_status_idx = Some(idx);
                        if let (Some(acc_id), Some(st)) =
                            (self.selected_account_id.clone(), self.statuses.get(idx))
                        {
                            if matches!(st.msg_type.as_str(), "image" | "video" | "gif")
                                && !self.media_textures.contains_key(&st.id)
                            {
                                let _ = self.worker.cmd_tx.send(AppCommand::FetchMedia {
                                    account_id: acc_id,
                                    message_id: st.id.clone(),
                                    open_after: false,
                                    thumb_only: false,
                                });
                            }
                        }
                    }
                    ui::status_view::StatusSidebarAction::Refresh => {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            let _ = self
                                .worker
                                .cmd_tx
                                .send(AppCommand::LoadStatuses { account_id: acc_id });
                        }
                    }
                    ui::status_view::StatusSidebarAction::None => {}
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                ui::status_view::render_status_empty_panel(ui);
            });
    }

    fn render_chats_view(&mut self, ctx: &egui::Context) {
        let today = Local::now().date_naive();
        // Left Chat Sidebar
        egui::SidePanel::left("whatsapp_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            .frame(egui::Frame::new().fill(BG_SIDEBAR).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Chats")
                            .size(22.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let new_btn = egui::Button::new(
                            egui::RichText::new("+ Baru")
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(ACCENT_GREEN);
                        if ui.add(new_btn).clicked() {
                            self.show_new_chat = !self.show_new_chat;
                        }
                    });
                });

                // Multi-account switcher bar (H1)
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for acc in self.accounts.clone() {
                        let selected = self.selected_account_id.as_deref() == Some(acc.id.as_str());
                        let ws_ok = matches!(
                            self.ws_states.get(&acc.instance_id),
                            Some(WsConnectionState::Connected)
                        );
                        let dot = if ws_ok && acc.status == "WORKING" {
                            "● "
                        } else {
                            "○ "
                        };
                        let label = format!(
                            "{dot}{}",
                            acc.display_name.as_deref().unwrap_or(&acc.session_name)
                        );
                        let text = if selected {
                            egui::RichText::new(label).color(ACCENT_GREEN).strong()
                        } else {
                            egui::RichText::new(label).color(TEXT_MUTED)
                        };
                        if ui.selectable_label(selected, text).clicked() {
                            self.selected_account_id = Some(acc.id.clone());
                            self.selected_chat_id = None;
                            self.messages.clear();
                            if acc.status == "WORKING" {
                                self.explicit_qr_mode = false;
                                self.qr_texture = None;
                                self.qr_session = None;
                            }
                            let _ = self.worker.cmd_tx.send(AppCommand::SelectAccount {
                                account_id: acc.id.clone(),
                            });
                        }
                        if acc.status == "SCAN_QR_CODE" && ui.small_button("QR").clicked() {
                            self.explicit_qr_mode = true;
                            let _ = self.worker.cmd_tx.send(AppCommand::FetchQr {
                                instance_id: acc.instance_id.clone(),
                                session_name: acc.session_name.clone(),
                            });
                        }
                    }
                    if ui.small_button("+ Akun").clicked() {
                        self.nav_tab = NavTab::Settings;
                        self.settings_section = SettingsSection::AccountsAndDevices;
                    }
                });

                if self.show_new_chat {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .corner_radius(8.0)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_chat_phone)
                                        .hint_text("Nomor WA (mis. 62812...)")
                                        .desired_width(ui.available_width() - 58.0),
                                );
                                let enter = resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if (enter || ui.button("Buka").clicked())
                                    && !self.new_chat_phone.trim().is_empty()
                                {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        let phone = self.new_chat_phone.clone();
                                        self.new_chat_phone.clear();
                                        self.show_new_chat = false;
                                        let _ = self.worker.cmd_tx.send(AppCommand::StartNewChat {
                                            account_id: acc_id,
                                            phone_or_jid: phone,
                                        });
                                    }
                                }
                            });
                        });
                }

                // Rounded Search Bar
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .corner_radius(18.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .frame(false)
                                    .hint_text("Cari chat atau pesan (Enter)...")
                                    .desired_width(ui.available_width() - 32.0),
                            );
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && !self.search_query.trim().is_empty()
                            {
                                if let Some(acc_id) = self.selected_account_id.clone() {
                                    let _ = self.worker.cmd_tx.send(AppCommand::SearchLocal {
                                        account_id: acc_id,
                                        query: self.search_query.trim().to_string(),
                                    });
                                }
                            }
                            if !self.search_query.is_empty() && ui.small_button("x").clicked() {
                                self.search_query.clear();
                                self.search_results.clear();
                            }
                        });
                    });

                // Filter Chips Row (Semua | Belum dibaca | Favorit | Grup | Daftar ▾) — FigCraft 1:1
                ui.add_space(6.0);
                let unread_chats = self
                    .chats
                    .iter()
                    .filter(|c| !c.is_archived && c.unread_count > 0)
                    .count();
                let group_chats = self
                    .chats
                    .iter()
                    .filter(|c| !c.is_archived && c.chat_id.ends_with("@g.us"))
                    .count();
                let archived_chats = self.chats.iter().filter(|c| c.is_archived).count();

                if self.nav_tab == NavTab::Archived {
                    egui::Frame::new()
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("←").size(16.0).color(TEXT_BRIGHT),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    self.nav_tab = NavTab::Chats;
                                }
                                ui.label(
                                    egui::RichText::new(format!("Diarsipkan ({archived_chats})"))
                                        .strong()
                                        .size(14.5)
                                        .color(TEXT_BRIGHT),
                                );
                            });
                            ui.label(
                                egui::RichText::new(
                                    "Chat ini tetap diarsipkan meskipun pesan baru diterima.",
                                )
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else if self.nav_tab == NavTab::Communities {
                    egui::Frame::new()
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new("Komunitas")
                                    .strong()
                                    .size(15.5)
                                    .color(TEXT_BRIGHT),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Pengumuman & {group_chats} grup yang Anda ikuti"
                                ))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else if self.nav_tab == NavTab::Channels {
                    egui::Frame::new()
                        .fill(BG_NAV_RAIL)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new("Saluran (Channels)")
                                    .strong()
                                    .size(15.5)
                                    .color(TEXT_BRIGHT),
                            );
                            ui.label(
                                egui::RichText::new("Pembaruan saluran WhatsApp yang Anda ikuti")
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(6.0);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let pills: &[(ChatFilter, String)] = &[
                            (ChatFilter::All, "Semua".into()),
                            (
                                ChatFilter::Unread,
                                if unread_chats > 0 {
                                    format!("Belum dibaca {unread_chats}")
                                } else {
                                    "Belum dibaca".into()
                                },
                            ),
                            (ChatFilter::Favorites, "Favorit".into()),
                            (
                                ChatFilter::Groups,
                                if group_chats > 0 {
                                    format!("Grup {group_chats}")
                                } else {
                                    "Grup".into()
                                },
                            ),
                        ];
                        for (filt, lbl) in pills {
                            let active = self.chat_filter == *filt && self.selected_label.is_none();
                            let btn = egui::Button::new(
                                egui::RichText::new(lbl).size(12.0).color(if active {
                                    ACTIVE_PILL_TEXT
                                } else {
                                    ICON_MUTED
                                }),
                            )
                            .corner_radius(16.0)
                            .fill(if active {
                                ACTIVE_PILL_BG
                            } else {
                                BG_INPUT
                            });
                            if ui.add(btn).clicked() {
                                self.chat_filter = *filt;
                                self.selected_label = None;
                            }
                        }

                        // Screen 13 trigger: Label / Daftar dropdown chip
                        let lbl_text = self
                            .selected_label
                            .as_deref()
                            .map(|l| format!("{l} ▾"))
                            .unwrap_or_else(|| "Daftar ▾".to_string());
                        let lbl_active = self.selected_label.is_some() || self.label_filter_open;
                        let lbl_btn = ui.add(
                            egui::Button::new(egui::RichText::new(lbl_text).size(12.0).color(
                                if lbl_active {
                                    ACTIVE_PILL_TEXT
                                } else {
                                    ICON_MUTED
                                },
                            ))
                            .corner_radius(16.0)
                            .fill(if lbl_active {
                                ACTIVE_PILL_BG
                            } else {
                                BG_INPUT
                            }),
                        );
                        if lbl_btn.clicked() {
                            self.label_filter_anchor = lbl_btn.rect.left_bottom();
                            self.label_filter_open = !self.label_filter_open;
                        }

                        if ui
                            .small_button("↻")
                            .on_hover_text("Segarkan daftar chat")
                            .clicked()
                        {
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                let _ = self
                                    .worker
                                    .cmd_tx
                                    .send(AppCommand::SelectAccount { account_id: acc_id });
                            }
                        }
                    });

                    // Dedicated 46px Diarsipkan row (Screen 3/4 -> opens Screen 7)
                    if archived_chats > 0 {
                        ui.add_space(4.0);
                        let (ar, aresp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 42.0),
                            egui::Sense::click(),
                        );
                        if aresp.hovered() {
                            ui.painter().rect_filled(
                                ar,
                                8.0,
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }
                        ui.painter().text(
                            egui::pos2(ar.left() + 18.0, ar.center().y),
                            egui::Align2::CENTER_CENTER,
                            "🗄",
                            egui::FontId::proportional(15.0),
                            ACCENT_GREEN,
                        );
                        ui.painter().text(
                            egui::pos2(ar.left() + 42.0, ar.center().y),
                            egui::Align2::LEFT_CENTER,
                            "Diarsipkan",
                            egui::FontId::proportional(14.5),
                            TEXT_PRIMARY,
                        );
                        ui.painter().text(
                            egui::pos2(ar.right() - 14.0, ar.center().y),
                            egui::Align2::RIGHT_CENTER,
                            archived_chats.to_string(),
                            egui::FontId::proportional(12.5),
                            ACCENT_GREEN,
                        );
                        if aresp.clicked() {
                            self.nav_tab = NavTab::Archived;
                        }
                        let (d, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(d, 0.0, BORDER_DIVIDER_SOFT);
                    }
                }

                ui.add_space(4.0);

                // Virtualized Chat Cards (`show_rows`) — zero scroll stutter!
                let q_lower = self.search_query.trim().to_ascii_lowercase();
                let visible_indices: Vec<usize> = self
                    .chats
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        let matches_tab = match self.nav_tab {
                            NavTab::Archived => c.is_archived,
                            NavTab::Channels => c.is_channel || c.chat_id.ends_with("@newsletter"),
                            NavTab::Communities => !c.is_archived && c.chat_id.ends_with("@g.us"),
                            _ => match self.chat_filter {
                                ChatFilter::All => !c.is_archived && !c.is_channel,
                                ChatFilter::Unread => !c.is_archived && c.unread_count > 0,
                                ChatFilter::Favorites => {
                                    !c.is_archived && self.favorite_chats.contains(&c.chat_id)
                                }
                                ChatFilter::Groups => {
                                    !c.is_archived && c.chat_id.ends_with("@g.us")
                                }
                            },
                        };
                        if !matches_tab {
                            return false;
                        }
                        if let Some(ref lbl) = self.selected_label {
                            let has_lbl = self
                                .chat_labels
                                .get(&c.chat_id)
                                .map(|set| set.contains(lbl))
                                .unwrap_or(false);
                            if !has_lbl {
                                return false;
                            }
                        }
                        if !q_lower.is_empty() {
                            let in_name = c.name.to_ascii_lowercase().contains(&q_lower);
                            let in_prev = c
                                .last_message_preview
                                .as_deref()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .contains(&q_lower);
                            return in_name || in_prev;
                        }
                        true
                    })
                    .map(|(idx, _)| idx)
                    .collect();

                let mut clicked_chat_id: Option<String> = None;
                let active_acc_for_av = self.selected_account_id.clone();

                egui::ScrollArea::vertical()
                    .id_salt("virtual_chat_list")
                    .auto_shrink([false; 2])
                    .show_rows(ui, 64.0, visible_indices.len(), |ui, row_range| {
                        for row_idx in row_range {
                            let idx = visible_indices[row_idx];
                            let chat = &self.chats[idx];

                            // Lazy-load real profile photo ONLY for visible rows
                            if let Some(ref acc_id) = active_acc_for_av {
                                if !self.avatar_textures.contains_key(&chat.chat_id)
                                    && self.avatar_requested.insert(chat.chat_id.clone())
                                {
                                    let _ = self.worker.cmd_tx.send(AppCommand::FetchAvatar {
                                        account_id: acc_id.clone(),
                                        chat_id: chat.chat_id.clone(),
                                    });
                                }
                            }

                            let is_selected =
                                self.selected_chat_id.as_deref() == Some(chat.chat_id.as_str());
                            let card_fill = if is_selected {
                                BG_CHAT_SELECTED
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let photo = self.avatar_textures.get(&chat.chat_id);

                            let resp = egui::Frame::new()
                                .fill(card_fill)
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(8, 7))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        draw_avatar_or_photo(ui, &chat.name, 22.0, photo);
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(
                                                        &chat.name, 23,
                                                    ))
                                                    .size(14.5)
                                                    .strong()
                                                    .color(TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let ts_str = format_short_time_with_today(
                                                            chat.last_message_ts.unwrap_or(0),
                                                            today,
                                                        );
                                                        let ts_color = if chat.unread_count > 0 {
                                                            ACCENT_GREEN
                                                        } else {
                                                            TEXT_MUTED
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(ts_str)
                                                                .size(11.0)
                                                                .color(ts_color),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                let prev = chat
                                                    .last_message_preview
                                                    .as_deref()
                                                    .unwrap_or("");
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(prev, 29))
                                                        .size(12.5)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if chat.unread_count > 0 {
                                                            egui::Frame::new()
                                                                .fill(ACCENT_GREEN)
                                                                .corner_radius(10.0)
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(6, 1),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            chat.unread_count
                                                                                .to_string(),
                                                                        )
                                                                        .size(11.0)
                                                                        .strong()
                                                                        .color(BG_SIDEBAR),
                                                                    );
                                                                });
                                                        }
                                                        if chat.is_pinned {
                                                            ui.label(
                                                                egui::RichText::new("PIN")
                                                                    .size(10.0)
                                                                    .color(TEXT_MUTED),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                clicked_chat_id = Some(chat.chat_id.clone());
                            }
                        }
                    });

                if let Some(cid) = clicked_chat_id {
                    self.selected_chat_id = Some(cid.clone());
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.unread_count = 0;
                    }
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        let _ = self.worker.cmd_tx.send(AppCommand::SelectChat {
                            account_id: acc_id,
                            chat_id: cid,
                        });
                    }
                }
            });

        // Right Panel: QR or Conversation
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(0.0))
            .show(ctx, |ui| {
                if let Some(tex) = self.qr_texture.clone() {
                    // WhatsApp Web style pairing page (#FCF5EB cream canvas, white 25px-radius bordered card)
                    let cream_bg = egui::Color32::from_rgb(252, 245, 235); // #FCF5EB
                    let ink_dark = egui::Color32::from_rgb(29, 31, 31);    // #1D1F1F
                    let ink_muted = egui::Color32::from_rgb(95, 102, 106);
                    let wa_green = egui::Color32::from_rgb(37, 211, 102);  // #25D366

                    let full_rect = ui.available_rect_before_wrap();
                    ui.painter().rect_filled(full_rect, 0.0, cream_bg);

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(20.0);
                        // Top brand header
                        ui.horizontal(|ui| {
                            ui.add_space(32.0);
                            egui::Frame::new()
                                .fill(wa_green)
                                .corner_radius(14.0)
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("W")
                                            .size(16.0)
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    );
                                });
                            ui.label(
                                egui::RichText::new("WahaDesk")
                                    .size(20.0)
                                    .strong()
                                    .color(wa_green),
                            );
                        });

                        ui.add_space(28.0);
                        let card_w = (ui.available_width() - 64.0).clamp(520.0, 774.0);
                        let sess_title = self.qr_session.clone().unwrap_or_else(|| "default".to_string());

                        ui.vertical_centered(|ui| {
                            egui::Frame::new()
                                .fill(egui::Color32::WHITE)
                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::BLACK))
                                .corner_radius(25.0)
                                .inner_margin(egui::Margin::symmetric(44, 40))
                                .show(ui, |ui| {
                                    ui.set_width(card_w - 88.0);
                                    ui.horizontal_top(|ui| {
                                        // Left column: Title + numbered steps 1-2-3
                                        ui.vertical(|ui| {
                                            ui.set_width((card_w - 350.0).max(240.0));
                                            ui.label(
                                                egui::RichText::new("Scan to log in")
                                                    .size(30.0)
                                                    .color(ink_dark),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("Sesi: {sess_title}"))
                                                    .size(13.0)
                                                    .color(ink_muted),
                                            );
                                            ui.add_space(22.0);

                                            let steps = [
                                                "Buka WhatsApp di ponsel Anda",
                                                "Ketuk Menu / Pengaturan > Perangkat Tertaut > Tautkan Perangkat",
                                                "Arahkan kamera ke kode QR di samping untuk menautkan akun",
                                            ];
                                            for (idx, step_text) in steps.iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    let (badge_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(24.0, 24.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let p = ui.painter();
                                                    p.circle(
                                                        badge_rect.center(),
                                                        11.5,
                                                        egui::Color32::WHITE,
                                                        egui::Stroke::new(1.0_f32, egui::Color32::BLACK),
                                                    );
                                                    p.text(
                                                        badge_rect.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        (idx + 1).to_string(),
                                                        egui::FontId::proportional(13.0),
                                                        egui::Color32::BLACK,
                                                    );
                                                    ui.add_space(8.0);
                                                    ui.label(
                                                        egui::RichText::new(*step_text)
                                                            .size(15.5)
                                                            .color(ink_dark),
                                                    );
                                                });
                                                ui.add_space(16.0);
                                            }

                                            ui.add_space(6.0);
                                            let reload_btn = egui::Button::new(
                                                egui::RichText::new("Muat ulang kode QR ↻")
                                                    .size(14.0)
                                                    .strong()
                                                    .color(ink_dark),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(egui::Stroke::new(1.0_f32, wa_green))
                                            .corner_radius(16.0);
                                            if ui.add(reload_btn).clicked() {
                                                if let Some(acc) = self.current_account().cloned() {
                                                    let _ = self.worker.cmd_tx.send(AppCommand::FetchQr {
                                                        instance_id: acc.instance_id,
                                                        session_name: acc.session_name,
                                                    });
                                                }
                                            }
                                        });

                                        ui.add_space(20.0);

                                        // Right column: Crisp 228x228 QR Code
                                        ui.vertical_centered(|ui| {
                                            egui::Frame::new()
                                                .fill(egui::Color32::WHITE)
                                                .corner_radius(8.0)
                                                .inner_margin(4.0)
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Image::new(&tex)
                                                            .fit_to_exact_size(egui::vec2(228.0, 228.0)),
                                                    );
                                                });
                                        });
                                    });

                                    ui.add_space(26.0);

                                    // Bottom row inside card: Stay logged in + Remote WAHA link
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut self.stay_logged_in,
                                            egui::RichText::new("Stay logged in on this device")
                                                .size(14.0)
                                                .color(ink_dark),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let remote_btn = egui::Button::new(
                                                    egui::RichText::new("Gunakan WAHA Remote >")
                                                        .size(14.0)
                                                        .strong()
                                                        .color(ink_dark),
                                                )
                                                .fill(egui::Color32::TRANSPARENT);
                                                if ui.add(remote_btn).clicked() {
                                                    self.nav_tab = NavTab::Settings;
                                                    self.settings_section =
                                                        SettingsSection::AccountsAndDevices;
                                                }
                                            },
                                        );
                                    });
                                });

                            ui.add_space(24.0);
                            ui.label(
                                egui::RichText::new("🔒 Your personal messages are end-to-end encrypted")
                                    .size(13.5)
                                    .color(ink_muted),
                            );
                            ui.add_space(24.0);
                        });
                    });
                    return;
                }

                if !self.search_results.is_empty() {
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(format!(
                                    "Hasil Pencarian Lokal ({} pesan)",
                                    self.search_results.len()
                                ));
                                if ui.small_button("Bersihkan").clicked() {
                                    self.search_results.clear();
                                }
                            });
                            for m in self.search_results.iter().take(8) {
                                ui.colored_label(TEXT_MUTED, format!("[{}] {}", m.chat_id, m.body));
                            }
                        });
                }

                let Some(chat_id) = self.selected_chat_id.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("WahaDesk")
                                    .size(28.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.colored_label(
                                TEXT_MUTED,
                                "Pilih percakapan di panel kiri atau klik '+ Baru' untuk memulai chat.",
                            );
                        });
                    });
                    return;
                };

                let chat_title = self
                    .current_chat()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| chat_id.clone());

                // Chat Header (64px, #161717, bottom 1px rgba(255,255,255,0.10)) — FigCraft 1:1
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(44.0);
                        ui.horizontal(|ui| {
                            let header_left = ui
                                .horizontal(|ui| {
                                    draw_avatar_or_photo(
                                        ui,
                                        &chat_title,
                                        20.0,
                                        self.avatar_textures.get(&chat_id),
                                    );
                                    ui.add_space(8.0);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(&chat_title)
                                                .size(15.5)
                                                .strong()
                                                .color(TEXT_BRIGHT),
                                        );
                                        ui.label(
                                            egui::RichText::new("Klik untuk info grup / kontak")
                                                .size(11.5)
                                                .color(TEXT_SECONDARY),
                                        );
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if header_left.clicked() {
                                self.right_drawer = if self.right_drawer == RightDrawerMode::GroupInfo {
                                    RightDrawerMode::None
                                } else {
                                    RightDrawerMode::GroupInfo
                                };
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                // ⋮ More Menu (Screen 12: Menu Opsi Chat)
                                let more_btn = ui.add(
                                    egui::Button::new(
                                        egui::RichText::new("⋮").size(18.0).color(TEXT_BRIGHT),
                                    )
                                    .frame(false),
                                );
                                let more_anchor = more_btn.rect.right_bottom();
                                if more_btn.on_hover_text("Menu opsi chat").clicked() {
                                    self.chat_options_anchor = more_anchor;
                                    self.chat_options_open = !self.chat_options_open;
                                }
                                ui.add_space(10.0);

                                // 🔍 Search Messages (Screen 10 & 11)
                                let search_active =
                                    self.right_drawer == RightDrawerMode::SearchMessages;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("🔍").size(15.0).color(
                                                if search_active {
                                                    ACCENT_GREEN
                                                } else {
                                                    TEXT_BRIGHT
                                                },
                                            ),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("Cari pesan & kalender")
                                    .clicked()
                                {
                                    self.right_drawer = if search_active {
                                        RightDrawerMode::None
                                    } else {
                                        RightDrawerMode::SearchMessages
                                    };
                                }
                                ui.add_space(10.0);

                                // 🖼 Media Hub quick button (Screens 14, 15, 16)
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("🖼").size(15.0).color(ICON_MUTED),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("Media, dokumen & tautan")
                                    .clicked()
                                {
                                    self.media_hub_tab = MediaHubTab::Media;
                                    self.media_hub_open = true;
                                }
                                ui.add_space(10.0);

                                // ↻ Refresh messages
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("↻").size(15.0).color(ICON_MUTED),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("Segarkan pesan")
                                    .clicked()
                                {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        let _ = self.worker.cmd_tx.send(AppCommand::SelectChat {
                                            account_id: acc_id,
                                            chat_id: chat_id.clone(),
                                        });
                                    }
                                }
                            });
                        });
                    });
                let (hdr_div, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(hdr_div, 0.0, BORDER_SUBTLE);

                // Messages Area (leaving space for optional Sticker Drawer + Composer Bar)
                let drawer_h = if self.show_sticker_drawer { 220.0 } else { 0.0 };
                let composer_h = if self.ambiguous_send_warning { 92.0 } else { 64.0 };
                let scroll_h = (ui.available_height() - composer_h - drawer_h).max(120.0);

                let active_acc = self.selected_account_id.clone();
                let mut deferred_reply: Option<(String, String, String)> = None;
                let mut deferred_banner: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt(("chat_msgs", &chat_id))
                    .max_height(scroll_h)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add_space(10.0);
                        let max_bubble_w = (ui.available_width() * 0.68).clamp(240.0, 620.0);

                        let is_multi_party =
                            chat_id.ends_with("@g.us") || chat_id.ends_with("@newsletter");

                        for msg_idx in 0..self.messages.len() {
                            let msg = &self.messages[msg_idx];
                            let is_out = msg.direction == MessageDirection::Outbound;
                            let mut text = if msg.is_revoked {
                                "[Pesan ditarik]".to_string()
                            } else {
                                msg.body.clone()
                            };
                            if msg.is_edited {
                                text.push_str(" (diedit)");
                            }
                            let time_str = format_short_time_with_today(msg.timestamp, today);
                            let bubble_fill = if is_out { BG_BUBBLE_OUT } else { BG_BUBBLE_IN };

                            let sender_display = msg
                                .sender_name
                                .as_deref()
                                .or(msg.sender_phone.as_deref())
                                .unwrap_or(&chat_title)
                                .to_string();

                            // Lazy-fetch group sender profile photo
                            if is_multi_party && !is_out {
                                if let (Some(ref acc_id), Some(ref sjid)) =
                                    (&active_acc, &msg.sender_jid)
                                {
                                    if !self.avatar_textures.contains_key(sjid)
                                        && self.avatar_requested.insert(sjid.clone())
                                    {
                                        let _ = self.worker.cmd_tx.send(AppCommand::FetchAvatar {
                                            account_id: acc_id.clone(),
                                            chat_id: sjid.clone(),
                                        });
                                    }
                                }
                            }

                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                let align = if is_out {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                };
                                ui.with_layout(align, |ui| {
                                    if is_out {
                                        ui.add_space(14.0);
                                    } else if is_multi_party {
                                        let s_photo = msg
                                            .sender_jid
                                            .as_deref()
                                            .and_then(|j| self.avatar_textures.get(j));
                                        draw_avatar_or_photo(ui, &sender_display, 15.0, s_photo);
                                        ui.add_space(6.0);
                                    }

                                    // Compute tight content-hugging bubble width so right-to-left
                                    // header/timestamp never stretches short bubbles to full width.
                                    let media_display_size = self.media_textures.get(&msg.message_id).map(|tex| {
                                        let sz = tex.size_vec2();
                                        let max_w = if msg.msg_type == "sticker" {
                                            148.0_f32
                                        } else {
                                            320.0_f32
                                        };
                                        let max_h = if msg.msg_type == "sticker" {
                                            148.0_f32
                                        } else {
                                            340.0_f32
                                        };
                                        let scale = (max_w / sz.x.max(1.0))
                                            .min(max_h / sz.y.max(1.0))
                                            .min(1.0);
                                        sz * scale
                                    });

                                    let longest_line_chars = text
                                        .lines()
                                        .map(|l| l.chars().count())
                                        .max()
                                        .unwrap_or(0);
                                    let text_est_w = (longest_line_chars as f32) * 7.6 + 64.0;
                                    let header_est_w = if is_multi_party && !is_out {
                                        let name_len = sender_display.chars().count() + 2;
                                        let phone_len = msg
                                            .sender_phone
                                            .as_deref()
                                            .map(|ph| ph.chars().count())
                                            .unwrap_or(0);
                                        ((name_len + phone_len) as f32) * 7.2 + 28.0
                                    } else {
                                        0.0
                                    };
                                    let quote_est_w = msg
                                        .quoted_body
                                        .as_deref()
                                        .map(|qb| (qb.chars().count().min(60) as f32) * 7.0 + 36.0)
                                        .unwrap_or(0.0);

                                    let bubble_w = if let Some(msz) = media_display_size {
                                        if msg.msg_type == "sticker" {
                                            msz.x.max(header_est_w).clamp(150.0, 260.0)
                                        } else {
                                            // Image/Video card: bubble hugs the media width like WhatsApp
                                            msz.x.max(header_est_w).clamp(240.0, 340.0)
                                        }
                                    } else {
                                        text_est_w
                                            .max(header_est_w)
                                            .max(quote_est_w)
                                            .clamp(110.0, max_bubble_w)
                                    };

                                    let frame_resp = egui::Frame::new()
                                        .fill(bubble_fill)
                                        .corner_radius(10.0)
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.set_width(bubble_w);
                                            ui.set_max_width(bubble_w);
                                            ui.vertical(|ui| {
                                                // Group / Channel Sender Header: ~ Name + Phone
                                                if is_multi_party && !is_out {
                                                    let s_color = sender_name_color(&sender_display);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(format!("~ {sender_display}"))
                                                                .size(12.5)
                                                                .strong()
                                                                .color(s_color),
                                                        );
                                                        if let Some(ref phone) = msg.sender_phone {
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(egui::Align::Center),
                                                                |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(phone)
                                                                            .size(11.0)
                                                                            .color(TEXT_MUTED),
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    });
                                                    ui.add_space(3.0);
                                                }

                                                // Quoted Reply Card with colored left accent bar
                                                if let Some(ref q_body) = msg.quoted_body {
                                                    let q_sender = msg
                                                        .quoted_sender
                                                        .as_deref()
                                                        .unwrap_or("Pesan dibalas");
                                                    let q_color = sender_name_color(q_sender);
                                                    let q_bg = if is_out {
                                                        egui::Color32::from_rgb(2, 75, 62)
                                                    } else {
                                                        egui::Color32::from_rgb(24, 34, 41)
                                                    };
                                                    egui::Frame::new()
                                                        .fill(q_bg)
                                                        .corner_radius(6.0)
                                                        .inner_margin(egui::Margin::symmetric(8, 5))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                let (bar_rect, _) = ui.allocate_exact_size(
                                                                    egui::vec2(3.5, 32.0),
                                                                    egui::Sense::hover(),
                                                                );
                                                                ui.painter().rect_filled(bar_rect, 2.0, q_color);
                                                                ui.vertical(|ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(q_sender)
                                                                            .size(11.5)
                                                                            .strong()
                                                                            .color(q_color),
                                                                    );
                                                                    ui.label(
                                                                        egui::RichText::new(truncate_preview(q_body, 60))
                                                                            .size(12.0)
                                                                            .color(TEXT_MUTED),
                                                                    );
                                                                });
                                                            });
                                                        });
                                                    ui.add_space(4.0);
                                                }

                                                // Inline Image / Sticker / Video / GIF rendering
                                                if let Some(tex) =
                                                    self.media_textures.get(&msg.message_id)
                                                {
                                                    let draw_sz = media_display_size.unwrap_or_else(|| tex.size_vec2());
                                                    let fit_sz = if msg.msg_type == "sticker" {
                                                        draw_sz
                                                    } else {
                                                        // Fill bubble width cleanly while preserving aspect ratio
                                                        let ratio = draw_sz.y / draw_sz.x.max(1.0);
                                                        egui::vec2(bubble_w, (bubble_w * ratio).min(360.0))
                                                    };
                                                    ui.add(
                                                        egui::Image::new(tex)
                                                            .fit_to_exact_size(fit_sz)
                                                            .corner_radius(6.0),
                                                    );
                                                    if msg.msg_type == "video" || msg.msg_type == "gif" {
                                                        let lbl = if msg.msg_type == "gif" {
                                                            "▶ Putar GIF"
                                                        } else {
                                                            "▶ Putar Video"
                                                        };
                                                        if ui.button(lbl).clicked() {
                                                            if let Some(ref acc_id) = active_acc {
                                                                let _ = self.worker.cmd_tx.send(
                                                                    AppCommand::FetchMedia {
                                                                        account_id: acc_id.clone(),
                                                                        message_id: msg.message_id.clone(),
                                                                        open_after: true,
                                                                        thumb_only: false,
                                                                    },
                                                                );
                                                            }
                                                        }
                                                    }
                                                    ui.add_space(4.0);
                                                } else if msg.msg_type == "image"
                                                    || msg.msg_type == "sticker"
                                                {
                                                    if ui.small_button("Muat Gambar/Stiker").clicked() {
                                                        if let Some(ref acc_id) = active_acc {
                                                            let _ = self.worker.cmd_tx.send(
                                                                AppCommand::FetchMedia {
                                                                    account_id: acc_id.clone(),
                                                                    message_id: msg.message_id.clone(),
                                                                    open_after: false,
                                                                    thumb_only: false,
                                                                },
                                                            );
                                                        }
                                                    }
                                                } else if msg.msg_type == "video" || msg.msg_type == "gif" {
                                                    let lbl = if msg.msg_type == "gif" {
                                                        "▶ Unduh & Putar GIF"
                                                    } else {
                                                        "▶ Unduh & Putar Video"
                                                    };
                                                    if ui.button(lbl).clicked() {
                                                        if let Some(ref acc_id) = active_acc {
                                                            let _ = self.worker.cmd_tx.send(
                                                                AppCommand::FetchMedia {
                                                                    account_id: acc_id.clone(),
                                                                    message_id: msg.message_id.clone(),
                                                                    open_after: true,
                                                                    thumb_only: false,
                                                                },
                                                            );
                                                        }
                                                    }
                                                } else if msg.msg_type == "document" {
                                                    if ui.button("Unduh & Buka Dokumen").clicked() {
                                                        if let Some(ref acc_id) = active_acc {
                                                            let _ = self.worker.cmd_tx.send(
                                                                AppCommand::FetchMedia {
                                                                    account_id: acc_id.clone(),
                                                                    message_id: msg.message_id.clone(),
                                                                    open_after: true,
                                                                    thumb_only: false,
                                                                },
                                                            );
                                                        }
                                                    }
                                                } else if msg.msg_type == "audio"
                                                    && ui.button("▶ Putar Voice Note / Audio").clicked()
                                                {
                                                    if let Some(ref acc_id) = active_acc {
                                                        let _ = self.worker.cmd_tx.send(
                                                            AppCommand::FetchMedia {
                                                                account_id: acc_id.clone(),
                                                                message_id: msg.message_id.clone(),
                                                                open_after: true,
                                                                thumb_only: false,
                                                            },
                                                        );
                                                    }
                                                }

                                                let has_tex = self.media_textures.contains_key(&msg.message_id);
                                                let clean_caption = if has_tex && (text == "[Foto]" || text == "[Gambar]" || text == "[Stiker]") {
                                                    ""
                                                } else if has_tex {
                                                    text.strip_prefix("[Foto] ")
                                                        .or_else(|| text.strip_prefix("[Gambar] "))
                                                        .unwrap_or(&text)
                                                } else {
                                                    &text
                                                };
                                                if !clean_caption.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(clean_caption)
                                                            .size(14.0)
                                                            .color(TEXT_PRIMARY),
                                                    );
                                                }
                                                ui.horizontal(|ui| {
                                                    if let Some(ref react) = msg.reaction {
                                                        egui::Frame::new()
                                                            .fill(BG_SIDEBAR)
                                                            .corner_radius(10.0)
                                                            .inner_margin(egui::Margin::symmetric(6, 1))
                                                            .show(ui, |ui| {
                                                                ui.label(egui::RichText::new(react).size(12.0));
                                                            });
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Min),
                                                        |ui| {
                                                            let meta = if is_out {
                                                                format!("{time_str} ✓")
                                                            } else {
                                                                time_str
                                                            };
                                                            ui.label(
                                                                egui::RichText::new(meta)
                                                                    .size(10.5)
                                                                    .color(TEXT_MUTED),
                                                            );
                                                        },
                                                    );
                                                });
                                            });
                                        })
                                        .response
                                        .interact(egui::Sense::click());

                                    // Right-click Context Menu (Reply, React, Copy, Open Media, Info)
                                    frame_resp.context_menu(|ui| {
                                        ui.horizontal(|ui| {
                                            for emoji in ["👍", "❤️", "😂", "😮", "😢", "🙏"] {
                                                if ui.button(emoji).clicked() {
                                                    if let Some(ref acc_id) = active_acc {
                                                        let _ = self.worker.cmd_tx.send(
                                                            AppCommand::ReactMessage {
                                                                account_id: acc_id.clone(),
                                                                chat_id: chat_id.clone(),
                                                                message_id: msg.message_id.clone(),
                                                                sender_jid: msg.sender_jid.clone(),
                                                                emoji: emoji.to_string(),
                                                            },
                                                        );
                                                    }
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                        ui.separator();
                                        if ui.button("Balas (Reply)").clicked() {
                                            deferred_reply = Some((
                                                msg.message_id.clone(),
                                                msg.sender_jid
                                                    .clone()
                                                    .unwrap_or_else(|| sender_display.clone()),
                                                text.clone(),
                                            ));
                                            ui.close_menu();
                                        }
                                        if ui.button("Salin Teks").clicked() {
                                            ctx.copy_text(text.clone());
                                            deferred_banner = Some("Teks pesan disalin ke clipboard.".into());
                                            ui.close_menu();
                                        }
                                        if msg.msg_type != "text"
                                            && ui.button("Unduh / Buka Media").clicked()
                                        {
                                            if let Some(ref acc_id) = active_acc {
                                                let _ = self.worker.cmd_tx.send(
                                                    AppCommand::FetchMedia {
                                                        account_id: acc_id.clone(),
                                                        message_id: msg.message_id.clone(),
                                                        open_after: true,
                                                        thumb_only: false,
                                                    },
                                                );
                                            }
                                            ui.close_menu();
                                        }
                                        if ui.button("Info Pesan").clicked() {
                                            deferred_banner = Some(format!(
                                                "Pengirim: {sender_display} | Tipe: {} | Waktu: {}",
                                                msg.msg_type,
                                                format_short_time_with_today(msg.timestamp, today)
                                            ));
                                            ui.close_menu();
                                        }
                                    });
                                });
                            });
                            ui.add_space(5.0);
                        }
                        ui.add_space(8.0);
                        if self.scroll_to_bottom_frames > 0 {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            self.scroll_to_bottom_frames -= 1;
                        }
                    });
                if let Some(rt) = deferred_reply {
                    self.reply_target = Some(rt);
                }
                if let Some(bi) = deferred_banner {
                    self.banner_info = Some(bi);
                }

                // Optional Sticker Drawer right above composer bar
                if self.show_sticker_drawer {
                    egui::Frame::new()
                        .fill(BG_SIDEBAR)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(204.0);
                            ui.horizontal(|ui| {
                                ui.strong(format!(
                                    "Stiker Tersinkron ({})",
                                    self.stickers.len()
                                ));
                                if ui.small_button("Segarkan Stiker").clicked() {
                                    if let Some(ref acc_id) = active_acc {
                                        let _ = self.worker.cmd_tx.send(AppCommand::LoadStickers {
                                            account_id: acc_id.clone(),
                                        });
                                    }
                                }
                                if ui.small_button("+ Impor Stiker (.webp/.png)").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Sticker", &["webp", "png"])
                                        .pick_file()
                                    {
                                        if let Some(ref acc_id) = active_acc {
                                            let _ = self.worker.cmd_tx.send(
                                                AppCommand::SendMediaFile {
                                                    account_id: acc_id.clone(),
                                                    chat_id: chat_id.clone(),
                                                    path,
                                                    kind_override: Some("sticker".into()),
                                                },
                                            );
                                            self.show_sticker_drawer = false;
                                        }
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Tutup").clicked() {
                                            self.show_sticker_drawer = false;
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                if self.stickers.is_empty() {
                                    ui.colored_label(
                                        TEXT_MUTED,
                                        "Belum ada stiker tersinkron. Kirim/terima stiker di WhatsApp atau klik '+ Impor Stiker'.",
                                    );
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        for (hash, tex) in self.stickers.clone() {
                                            let btn = egui::ImageButton::new(
                                                egui::Image::new(&tex)
                                                    .fit_to_exact_size(egui::vec2(72.0, 72.0)),
                                            );
                                            if ui.add(btn).clicked() {
                                                if let Some(ref acc_id) = active_acc {
                                                    let _ = self.worker.cmd_tx.send(
                                                        AppCommand::SendStickerByHash {
                                                            account_id: acc_id.clone(),
                                                            chat_id: chat_id.clone(),
                                                            sha256: hash,
                                                        },
                                                    );
                                                    self.show_sticker_drawer = false;
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                        });
                }

                // Bottom Composer Bar: [📎 File] [😀 Stiker] [Ketik pesan...] [Kirim] [🎤 VN]
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some((_, ref rsender, ref rbody)) = self.reply_target.clone() {
                            egui::Frame::new()
                                .fill(BG_SIDEBAR)
                                .corner_radius(6.0)
                                .inner_margin(egui::Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            ACCENT_GREEN,
                                            format!("Membalas {rsender}: {}", truncate_preview(rbody, 55)),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button("x").clicked() {
                                                self.reply_target = None;
                                            }
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if self.ambiguous_send_warning {
                            ui.colored_label(
                                egui::Color32::from_rgb(245, 195, 75),
                                "Status kirim tidak pasti (timeout). Periksa dulu sebelum kirim ulang (FR-008).",
                            );
                        }

                        let is_read_only =
                            self.current_account().map(|a| a.read_only).unwrap_or(false);
                        if is_read_only {
                            ui.colored_label(
                                egui::Color32::from_rgb(220, 175, 80),
                                "Mode baca-saja: API key tidak memiliki izin 'send' (FR-022).",
                            );
                        } else {
                            ui.horizontal(|ui| {
                                // 📎 Attach File / Image
                                if ui
                                    .button("📎 File")
                                    .on_hover_text("Lampirkan gambar, dokumen, atau audio (maks 25 MB)")
                                    .clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                                        if let Some(ref acc_id) = active_acc {
                                            let _ = self.worker.cmd_tx.send(
                                                AppCommand::SendMediaFile {
                                                    account_id: acc_id.clone(),
                                                    chat_id: chat_id.clone(),
                                                    path,
                                                    kind_override: None,
                                                },
                                            );
                                        }
                                    }
                                }

                                // 😀 Sticker Drawer toggle
                                if ui
                                    .button("Stiker")
                                    .on_hover_text("Buka galeri stiker WhatsApp tersinkron")
                                    .clicked()
                                {
                                    self.show_sticker_drawer = !self.show_sticker_drawer;
                                    if self.show_sticker_drawer {
                                        if let Some(ref acc_id) = active_acc {
                                            let _ = self.worker.cmd_tx.send(
                                                AppCommand::LoadStickers {
                                                    account_id: acc_id.clone(),
                                                },
                                            );
                                        }
                                    }
                                }

                                // Text input
                                let edit = ui.add_enabled(
                                    !self.sending_in_flight,
                                    egui::TextEdit::singleline(&mut self.composer_text)
                                        .hint_text("Ketik pesan...")
                                        .desired_width((ui.available_width() - 155.0).max(120.0)),
                                );
                                let enter_send = edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));

                                let send_btn = egui::Button::new(
                                    egui::RichText::new("Kirim")
                                        .color(egui::Color32::WHITE)
                                        .strong(),
                                )
                                .fill(ACCENT_GREEN)
                                .corner_radius(8.0);
                                let btn_send = ui
                                    .add_enabled(!self.sending_in_flight, send_btn)
                                    .clicked();

                                if enter_send || btn_send {
                                    self.trigger_send();
                                }

                                // 🎤 Voice Note record / stop & send
                                if self.voice_recorder.is_recording() {
                                    let stop_btn = egui::Button::new(
                                        egui::RichText::new("⏹ Kirim VN")
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(egui::Color32::from_rgb(200, 50, 50));
                                    if ui.add(stop_btn).clicked() {
                                        match self.voice_recorder.stop_and_read() {
                                            Ok((filename, bytes)) => {
                                                if let Some(ref acc_id) = active_acc {
                                                    let _ = self.worker.cmd_tx.send(
                                                        AppCommand::SendVoiceBytes {
                                                            account_id: acc_id.clone(),
                                                            chat_id: chat_id.clone(),
                                                            filename,
                                                            bytes,
                                                        },
                                                    );
                                                }
                                            }
                                            Err(e) => self.banner_error = Some(e),
                                        }
                                    }
                                } else if ui
                                    .button("🎤 VN")
                                    .on_hover_text("Rekam & kirim Voice Note dari mikrofon")
                                    .clicked()
                                {
                                    let temp_dir = self.data_dir.join("tmp_vn");
                                    if let Err(e) = self.voice_recorder.start(&temp_dir) {
                                        self.banner_error = Some(e);
                                    } else {
                                        self.banner_info = Some(
                                            "Merekam Voice Note... klik '⏹ Kirim VN' untuk mengirim."
                                                .into(),
                                        );
                                    }
                                }
                            });
                        }
                    });
            });
    }

    fn render_settings_view(&mut self, ctx: &egui::Context) {
        let profile_name = self
            .current_account()
            .and_then(|a| a.display_name.clone())
            .unwrap_or_else(|| "WahaDesk User".to_string());

        // Left Settings List (matching WhatsApp Desktop screenshot)
        egui::SidePanel::left("settings_sidebar")
            .resizable(true)
            .default_width(320.0)
            .min_width(270.0)
            .frame(egui::Frame::new().fill(BG_SIDEBAR).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(&profile_name)
                        .size(18.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .corner_radius(16.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings_search)
                                .frame(false)
                                .hint_text("Cari pengaturan...")
                                .desired_width(ui.available_width()),
                        );
                    });

                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    draw_avatar(ui, &profile_name, 34.0);
                });
                ui.add_space(14.0);

                let items: &[(SettingsSection, &str, &str)] = &[
                    (
                        SettingsSection::General,
                        "General",
                        "Folder media, startup & penyimpanan",
                    ),
                    (
                        SettingsSection::AccountsAndDevices,
                        "Accounts & Devices",
                        "Multi-akun WhatsApp & WAHA Remote",
                    ),
                    (
                        SettingsSection::Profile,
                        "Profile",
                        "Nama, JID akun & status",
                    ),
                    (
                        SettingsSection::Privacy,
                        "Privacy & Security",
                        "Retensi cache, rate limit, log keamanan",
                    ),
                    (
                        SettingsSection::Chats,
                        "Chats",
                        "Tema gelap & auto-download media",
                    ),
                    (
                        SettingsSection::VoiceAndAudio,
                        "Voice & Audio",
                        "Mikrofon voice note & pemutar",
                    ),
                    (
                        SettingsSection::Notifications,
                        "Notifications",
                        "Preview pesan & notifikasi",
                    ),
                    (
                        SettingsSection::Shortcuts,
                        "Keyboard Shortcuts",
                        "Pintasan cepat aplikasi",
                    ),
                    (
                        SettingsSection::Logout,
                        "Log out",
                        "Putuskan akun atau hapus data lokal",
                    ),
                ];

                let q = self.settings_search.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for &(sec, title, subtitle) in items {
                        if !q.is_empty()
                            && !title.to_ascii_lowercase().contains(&q)
                            && !subtitle.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let selected = self.settings_section == sec;
                        let fill = if selected {
                            BG_CHAT_SELECTED
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let title_color = if sec == SettingsSection::Logout {
                            egui::Color32::from_rgb(240, 95, 95)
                        } else {
                            TEXT_PRIMARY
                        };
                        let resp = egui::Frame::new()
                            .fill(fill)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(title)
                                            .size(14.5)
                                            .strong()
                                            .color(title_color),
                                    );
                                    ui.label(
                                        egui::RichText::new(subtitle).size(12.0).color(TEXT_MUTED),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            self.settings_section = sec;
                            if sec == SettingsSection::Privacy {
                                let _ = self.worker.cmd_tx.send(AppCommand::LoadSecurityEvents);
                            }
                        }
                    }
                });
            });

        // Right Settings Detail Pane
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(24.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.settings_section {
                    SettingsSection::General => {
                        ui.heading("General");
                        ui.add_space(10.0);
                        ui.strong("Lokasi Penyimpanan Media & Stiker (di luar SQLite)");
                        ui.colored_label(
                            TEXT_MUTED,
                            "Foto, dokumen, voice note, dan stiker disimpan berbasis hash SHA-256 (otomatis deduplikasi).",
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.media_dir_input)
                                    .desired_width(380.0),
                            );
                            if ui.button("Pilih Folder...").clicked() {
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    self.media_dir_input = folder.to_string_lossy().to_string();
                                }
                            }
                            if ui.button("Simpan").clicked() {
                                let _ = self
                                    .worker
                                    .cmd_tx
                                    .send(AppCommand::UpdateMediaDir(self.media_dir_input.clone()));
                            }
                        });
                    }
                    SettingsSection::AccountsAndDevices => {
                        ui.heading("Accounts & Devices (Multi-Akun + WAHA Remote)");
                        ui.add_space(10.0);

                        // Multi-account add section (H1)
                        egui::Frame::new()
                            .fill(BG_SIDEBAR)
                            .corner_radius(10.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.strong("Tambah Akun / Tautkan Device WhatsApp Lokal Baru");
                                ui.colored_label(
                                    TEXT_MUTED,
                                    "Hubungkan lebih dari 1 nomor WhatsApp dalam satu jendela. Setiap akun punya sesi & QR sendiri.",
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Nama sesi (huruf/angka/-/_):");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_account_name)
                                            .desired_width(160.0),
                                    );
                                    let add_btn = egui::Button::new(
                                        egui::RichText::new("+ Tambah Akun & Tampilkan QR")
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(ACCENT_GREEN);
                                    if ui.add(add_btn).clicked()
                                        && !self.new_account_name.trim().is_empty()
                                    {
                                        let name = self.new_account_name.trim().to_string();
                                        let _ = self.worker.cmd_tx.send(
                                            AppCommand::AddEmbeddedAccount { session_name: name },
                                        );
                                    }
                                });
                            });

                        ui.add_space(12.0);
                        ui.strong(format!("Akun Tertaut ({})", self.accounts.len()));
                        for acc in self.accounts.clone() {
                            egui::Frame::new()
                                .fill(BG_HEADER)
                                .corner_radius(8.0)
                                .inner_margin(10.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        draw_avatar(
                                            ui,
                                            acc.display_name.as_deref().unwrap_or(&acc.session_name),
                                            16.0,
                                        );
                                        ui.vertical(|ui| {
                                            ui.strong(format!(
                                                "{} ({})",
                                                acc.display_name
                                                    .as_deref()
                                                    .unwrap_or(&acc.session_name),
                                                acc.session_name
                                            ));
                                            ui.colored_label(
                                                TEXT_MUTED,
                                                format!(
                                                    "Status: {} | Engine: {} | ID: {}",
                                                    acc.status,
                                                    acc.engine_name.as_deref().unwrap_or("-"),
                                                    acc.me_id.as_deref().unwrap_or("belum tertaut")
                                                ),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Logout").clicked() {
                                                    let _ = self.worker.cmd_tx.send(
                                                        AppCommand::LogoutAccount {
                                                            account_id: acc.id.clone(),
                                                        },
                                                    );
                                                }
                                                if acc.status == "SCAN_QR_CODE"
                                                    && ui.small_button("Tampilkan QR").clicked()
                                                {
                                                    let _ = self.worker.cmd_tx.send(
                                                        AppCommand::FetchQr {
                                                            instance_id: acc.instance_id.clone(),
                                                            session_name: acc.session_name.clone(),
                                                        },
                                                    );
                                                }
                                                if ui.small_button("Buka Chat").clicked() {
                                                    self.selected_account_id = Some(acc.id.clone());
                                                    if acc.status == "WORKING" {
                                                        self.explicit_qr_mode = false;
                                                        self.qr_texture = None;
                                                        self.qr_session = None;
                                                    }
                                                    self.nav_tab = NavTab::Chats;
                                                    let _ = self.worker.cmd_tx.send(
                                                        AppCommand::SelectAccount {
                                                            account_id: acc.id.clone(),
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }

                        ui.add_space(16.0);
                        // Remote WAHA HTTPS section
                        egui::Frame::new()
                            .fill(BG_SIDEBAR)
                            .corner_radius(10.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.strong("Tambahkan Server WAHA Remote (HTTPS) / Eksternal");
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Mode:");
                                    ui.radio_value(
                                        &mut self.form_kind,
                                        ConnectionKind::Remote,
                                        "Remote (HTTPS)",
                                    );
                                    ui.radio_value(
                                        &mut self.form_kind,
                                        ConnectionKind::Local,
                                        "Local (Loopback)",
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Nama:");
                                    ui.text_edit_singleline(&mut self.form_name);
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Base URL:");
                                    ui.text_edit_singleline(&mut self.form_url);
                                });
                                ui.horizontal(|ui| {
                                    ui.label("API Key:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.form_api_key)
                                            .password(true),
                                    );
                                });
                                if self.form_kind == ConnectionKind::Remote {
                                    ui.horizontal(|ui| {
                                        ui.label("CA PEM (opsional):");
                                        ui.text_edit_singleline(&mut self.form_ca_path);
                                    });
                                }
                                if let Some(ref res) = self.last_test_result {
                                    ui.label(format!("Hasil uji: {}", res.label()));
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui.button("Uji Koneksi").clicked() {
                                        let _ = self.worker.cmd_tx.send(
                                            AppCommand::TestConnection {
                                                base_url: self.form_url.clone(),
                                                kind: self.form_kind,
                                                api_key: self.form_api_key.clone(),
                                                custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                            },
                                        );
                                    }
                                    if ui.button("Simpan ke Keyring").clicked() {
                                        let _ = self.worker.cmd_tx.send(
                                            AppCommand::SaveInstance {
                                                name: self.form_name.clone(),
                                                base_url: self.form_url.clone(),
                                                kind: self.form_kind,
                                                api_key: self.form_api_key.clone(),
                                                custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                            },
                                        );
                                    }
                                });
                            });
                    }
                    SettingsSection::Profile => {
                        ui.heading("Profile");
                        ui.add_space(10.0);
                        if let Some(acc) = self.current_account() {
                            ui.label(format!(
                                "Nama: {}",
                                acc.display_name.as_deref().unwrap_or(&acc.session_name)
                            ));
                            ui.label(format!("Sesi: {}", acc.session_name));
                            ui.label(format!(
                                "WhatsApp ID: {}",
                                acc.me_id.as_deref().unwrap_or("Belum tertaut")
                            ));
                            ui.label(format!("Status: {}", acc.status));
                            ui.label(format!(
                                "Engine: {}",
                                acc.engine_name.as_deref().unwrap_or("-")
                            ));
                        } else {
                            ui.colored_label(TEXT_MUTED, "Belum ada akun yang dipilih.");
                        }
                    }
                    SettingsSection::Privacy => {
                        ui.heading("Privacy & Security");
                        ui.add_space(10.0);
                        ui.label("Cache SQLite lokal mengandalkan enkripsi disk OS (ADR-05). API key Remote disimpan hanya di OS Keyring (FR-003).");
                        ui.label("Batas kirim anti-ban aktif: maksimal 10 pesan/menit per akun (FR-023).");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Mode Auth WebSocket:");
                            ui.radio_value(
                                &mut self.ws_auth_mode,
                                WsAuthMode::Header,
                                "Header X-Api-Key",
                            );
                            ui.radio_value(
                                &mut self.ws_auth_mode,
                                WsAuthMode::QueryParam,
                                "Query x-api-key",
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Retensi cache pesan (hari):");
                            ui.add(egui::DragValue::new(&mut self.retention_days).range(1..=365));
                            if ui.button("Terapkan").clicked() {
                                let _ = self
                                    .worker
                                    .cmd_tx
                                    .send(AppCommand::UpdateRetentionDays(self.retention_days));
                            }
                        });
                        ui.add_space(12.0);
                        ui.strong("Log Kejadian Keamanan Tersanitasi (FR-018)");
                        if self.security_events.is_empty() {
                            ui.colored_label(TEXT_MUTED, "Belum ada kejadian keamanan tercatat.");
                        } else {
                            for ev in &self.security_events {
                                ui.label(format!(
                                    "[{}] {} — {} ({})",
                                    ev.created_at.format("%Y-%m-%d %H:%M"),
                                    ev.event_type,
                                    ev.outcome,
                                    ev.metadata_redacted
                                ));
                            }
                        }
                    }
                    SettingsSection::Chats => {
                        ui.heading("Chats");
                        ui.add_space(10.0);
                        ui.checkbox(
                            &mut self.auto_download_media,
                            "Otomatis unduh & tampilkan gambar/stiker saat chat dibuka",
                        );
                        ui.colored_label(
                            TEXT_MUTED,
                            "Dokumen dan voice note tetap diunduh on-demand saat kamu klik tombol Buka/Putar.",
                        );
                    }
                    SettingsSection::VoiceAndAudio => {
                        ui.heading("Voice & Audio");
                        ui.add_space(10.0);
                        ui.label("Rekam Voice Note menggunakan perangkat mikrofon default Windows (MCI waveaudio).");
                        ui.label("Pemutaran Voice Note menggunakan pemutar audio default sistem.");
                    }
                    SettingsSection::Notifications => {
                        ui.heading("Notifications");
                        ui.add_space(10.0);
                        ui.checkbox(
                            &mut self.hide_notif_preview,
                            "Samarkan preview isi pesan untuk privasi (FR-014)",
                        );
                    }
                    SettingsSection::Shortcuts => {
                        ui.heading("Keyboard Shortcuts");
                        ui.add_space(10.0);
                        ui.label("• Enter — Kirim pesan / jalankan pencarian");
                        ui.label("• Esc — Tutup drawer stiker atau dialog konfirmasi");
                    }
                    SettingsSection::Logout => {
                        ui.heading("Log out & Hapus Data Lokal");
                        ui.add_space(10.0);
                        if let Some(acc) = self.current_account().cloned() {
                            if ui.button(format!("Logout Akun '{}'", acc.session_name)).clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::LogoutAccount {
                                    account_id: acc.id,
                                });
                            }
                        }
                        ui.add_space(10.0);
                        if ui
                            .button(
                                egui::RichText::new("Putuskan & Hapus Semua Data Lokal (FR-017)")
                                    .color(egui::Color32::from_rgb(240, 95, 95)),
                            )
                            .clicked()
                        {
                            self.confirm_wipe_all = true;
                        }
                    }
                });
            });
    }
}
