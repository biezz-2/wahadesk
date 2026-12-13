use chrono::{Local, TimeZone};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::demo::{
    build_demo_snapshot, DemoConfig, DemoScreen, DemoScreenPreset, DemoStore, DEMO_QR_RAW,
};
use crate::theme::{self, ACTIVE_PILL_BG, ACTIVE_PILL_TEXT, BG_SURFACE, BORDER_SUBTLE};
use crate::ui::helpers::build_qr_texture;
use crate::ui::{
    is_muted_at, popover_outside_click_closes, CalendarPickerState, ChatFilter, MediaHubTab,
    NavTab, RightDrawerMode, SettingsSection, StatusItem,
};
use crate::voice::VoiceRecorder;
use crate::worker::{
    canonical_user_jid, normalize_chat_id, spawn_worker, AppCommand, AppEvent, ReplyTarget,
    WorkerHandle, WsConnectionState,
};
use wahadesk_core::{
    Account, Chat, ChatLabel, ChatPresence, CommunitySummary, ConnectionKind, ConnectionTestResult,
    EngineCapabilities, EngineHealth, FeatureFlags, GroupMetadata, MediaHubItem, Message,
    MessageDirection, PresenceKind, SecurityEvent, WahaInstance,
};
use wahadesk_storage::{ChatListFilter, DEFAULT_RETENTION_DAYS};
use wahadesk_waha_client::{SendOutcome, StickerCountsDto, StickerDto, StickerPackDto, WsAuthMode};

pub(crate) enum AppRuntime {
    Live(WorkerHandle),
    Demo(DemoStore),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StickerTab {
    Recent,
    Favorite,
    Packs,
    All,
}

pub(crate) struct StickerEntry {
    pub(crate) meta: StickerDto,
    pub(crate) texture: Option<egui::TextureHandle>,
}

pub(crate) struct PendingSend {
    pub(crate) text: String,
    pub(crate) reply_target: Option<ReplyTarget>,
}

pub(crate) const CHAT_THEME_NAMES: &[&str] = &["Dark FigCraft", "Midnight Slate", "Deep Forest"];

pub(crate) fn chat_theme_idx_from_setting(value: &str) -> Option<usize> {
    if let Ok(idx) = value.trim().parse::<usize>() {
        return (idx < CHAT_THEME_NAMES.len()).then_some(idx);
    }
    CHAT_THEME_NAMES
        .iter()
        .position(|name| *name == value.trim())
}

/// Keadaan muat satu halaman (issue 3): membedakan sedang memuat,
/// kosong beneran (Loaded + data kosong), dan gagal + retry, agar
/// halaman tidak tampil kosong diam seolah belum ter-load.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum PageLoadState {
    #[default]
    Idle,
    Loading,
    Loaded,
    Failed(String),
}

pub(crate) struct WahaDeskApp {
    pub(crate) runtime: AppRuntime,
    pub(crate) data_dir: PathBuf,
    pub(crate) nav_tab: NavTab,
    pub(crate) settings_section: SettingsSection,
    pub(crate) settings_search: String,

    pub(crate) instances: Vec<WahaInstance>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) ws_states: HashMap<String, WsConnectionState>,
    pub(crate) ws_auth_mode: WsAuthMode,
    pub(crate) selected_account_id: Option<String>,
    pub(crate) chats: Vec<Chat>,
    pub(crate) selected_chat_id: Option<String>,
    pub(crate) messages: Vec<Message>,
    /// Pemilik `messages`: render hanya boleh menampilkan pesan bila
    /// sama dengan `selected_chat_id` (anti bubble chat lama, P0).
    pub(crate) messages_chat_id: Option<String>,
    /// Cache pesan per chat (memori saja) agar klik kembali instan.
    pub(crate) messages_cache: HashMap<String, Vec<Message>>,
    /// Galat muat pesan chat aktif; kanvas kosong + pesan jujur,
    /// bukan pesan basi chat sebelumnya.
    pub(crate) messages_load_error: Option<String>,
    /// Minta fokus composer sekali setelah buka chat (dikonsumsi composer).
    pub(crate) focus_composer_pending: bool,
    pub(crate) scroll_to_bottom_frames: u8,
    pub(crate) reply_target: Option<ReplyTarget>,
    /// Minta fokus composer pada frame berikutnya (aksi "Kirim pesan").
    pub(crate) focus_composer: bool,

    // Media textures & synced stickers in memory
    pub(crate) media_textures: HashMap<String, egui::TextureHandle>,
    pub(crate) media_requested: HashSet<String>,
    /// State pratinjau per pesan (loading/ready/gagal-bisa-coba-lagi).
    pub(crate) media_preview_states: HashMap<String, crate::ui::media_viewer::MediaPreviewState>,
    /// Path berkas PENUH yang sudah terunduh (bukan thumbnail), agar klik
    /// berikutnya membuka viewer seketika dari cache lokal.
    pub(crate) media_full_paths: HashMap<String, String>,
    /// Pesan yang sedang mengunduh berkas penuh untuk dibuka di viewer.
    pub(crate) media_opening: HashSet<String>,
    /// Kegagalan membuka berkas penuh per pesan (thumbnail tetap tampil).
    pub(crate) media_open_errors: HashMap<String, String>,
    pub(crate) avatar_textures: HashMap<String, egui::TextureHandle>,
    pub(crate) avatar_requested: HashSet<String>,
    pub(crate) stickers: Vec<StickerEntry>,
    pub(crate) sticker_packs: Vec<StickerPackDto>,
    pub(crate) sticker_counts: StickerCountsDto,
    pub(crate) sticker_tab: StickerTab,
    pub(crate) sticker_status: Option<String>,
    pub(crate) sticker_loading: bool,
    pub(crate) sticker_visible: usize,
    pub(crate) show_sticker_drawer: bool,
    pub(crate) auto_download_media: bool,
    pub(crate) stay_logged_in: bool,
    pub(crate) hide_notif_preview: bool,
    pub(crate) desktop_notifications: bool,
    /// Kegagalan toast terakhir (ditampilkan di Pengaturan), None = sehat.
    pub(crate) notif_status: Option<String>,
    /// Keadaan bersama UI->worker untuk keputusan notifikasi desktop.
    pub(crate) notify_shared: crate::notify::SharedNotifyState,
    /// Preferensi gerak tri-state + zoom UI (persisten via app_settings).
    pub(crate) motion_preference: crate::ui::responsive::MotionPreference,
    pub(crate) ui_zoom: f32,
    /// Mode satu panel (<900): true = percakapan tampil, false = daftar.
    pub(crate) compact_show_conversation: bool,

    // Voice recorder
    pub(crate) voice_recorder: VoiceRecorder,

    // Filters & search
    pub(crate) chat_filter: ChatFilter,
    pub(crate) show_new_chat: bool,
    pub(crate) new_chat_phone: String,
    pub(crate) search_query: String,
    pub(crate) search_results: Vec<Message>,
    pub(crate) composer_text: String,
    pub(crate) sending_in_flight: bool,
    pub(crate) ambiguous_send_warning: bool,

    // Multi-account add form
    pub(crate) new_account_name: String,

    // In-memory visual QR code
    pub(crate) qr_session: Option<String>,
    pub(crate) qr_texture: Option<egui::TextureHandle>,
    pub(crate) qr_last_refresh_at: f64,
    pub(crate) pairing: crate::ui::login_loading::PairingUiState,
    pub(crate) chats_total: Option<usize>,
    pub(crate) chats_has_more: bool,
    pub(crate) chats_loading_more: bool,
    pub(crate) chats_next_offset: usize,
    pub(crate) chats_load_more_error: Option<String>,
    pub(crate) messages_total: Option<usize>,
    pub(crate) messages_has_more: bool,
    pub(crate) older_loading: bool,
    pub(crate) older_error: Option<String>,
    pub(crate) pending_window_grow: usize,
    pub(crate) search_total: Option<i64>,

    // Remote WAHA form inside Settings
    pub(crate) form_name: String,
    pub(crate) form_url: String,
    pub(crate) form_kind: ConnectionKind,
    pub(crate) form_api_key: String,
    pub(crate) form_ca_path: String,
    pub(crate) last_test_result: Option<ConnectionTestResult>,

    // Settings & diagnostics
    pub(crate) retention_days: i64,
    pub(crate) media_dir_input: String,
    pub(crate) security_events: Vec<SecurityEvent>,
    pub(crate) confirm_wipe_all: bool,
    pub(crate) banner_info: Option<String>,
    pub(crate) banner_error: Option<String>,

    // FigCraft 16-screen UI state
    pub(crate) bootstrapping: bool,
    pub(crate) explicit_qr_mode: bool,
    pub(crate) right_drawer: RightDrawerMode,
    /// Last non-None drawer mode, kept so the close slide can render content.
    pub(crate) drawer_last_mode: RightDrawerMode,
    pub(crate) drawer_search_query: String,
    pub(crate) calendar: CalendarPickerState,
    pub(crate) chat_options_open: bool,
    pub(crate) chat_options_anchor: egui::Pos2,
    /// Chat sasaran menu opsi (chevron/klik-kanan tidak membuka chat);
    /// `None` berarti chat terpilih.
    pub(crate) chat_options_target: Option<String>,
    pub(crate) chat_options_opened_at: f64,
    pub(crate) label_filter_open: bool,
    pub(crate) label_filter_anchor: egui::Pos2,
    pub(crate) label_filter_opened_at: f64,
    pub(crate) selected_label: Option<String>,
    pub(crate) favorite_chats: HashSet<String>,
    pub(crate) muted_chats: HashSet<String>,
    pub(crate) chat_labels: HashMap<String, HashSet<String>>,
    pub(crate) statuses: Vec<StatusItem>,
    pub(crate) active_status_idx: Option<usize>,
    pub(crate) status_reply_draft: String,
    pub(crate) media_hub_open: bool,
    pub(crate) media_hub_tab: MediaHubTab,
    pub(crate) media_viewer: crate::ui::media_viewer::InAppMediaViewer,
    pub(crate) show_design_sheet: bool,

    // F3 / §3.3 / §3.6 state: capabilities, engine health, feature flags, rail popovers
    pub(crate) feature_flags: FeatureFlags,
    pub(crate) engine_health: EngineHealth,
    pub(crate) engine_capabilities: EngineCapabilities,
    pub(crate) sync_progress: Option<f32>,
    pub(crate) show_assistant_rail_icon: bool,
    pub(crate) assistant_activation_open: bool,
    pub(crate) profile_popover_open: bool,
    pub(crate) profile_popover_anchor: egui::Pos2,
    pub(crate) profile_popover_opened_at: f64,
    pub(crate) last_sync_ts: Option<i64>,

    // F4 state: drafts, selection mode, quote jump/highlight, PIN gate, composer menus, banner delay
    pub(crate) drafts: HashMap<String, String>,
    pub(crate) chat_initial_unread: usize,
    pub(crate) selection_mode: bool,
    pub(crate) selected_message_ids: HashSet<String>,
    pub(crate) scroll_to_message_id: Option<String>,
    pub(crate) highlighted_message_id: Option<(String, f64)>,
    pub(crate) unhealthy_since: Option<f64>,
    pub(crate) unlocked_chats: HashSet<String>,
    pub(crate) pin_input: String,
    pub(crate) pin_error: Option<String>,
    pub(crate) local_pin_hash: Option<String>,
    pub(crate) show_attach_menu: bool,
    pub(crate) show_emoji_picker: bool,
    pub(crate) vn_record_started: Option<f64>,
    pub(crate) sidebar_menu_open: bool,
    pub(crate) sidebar_menu_anchor: egui::Pos2,
    pub(crate) sidebar_menu_opened_at: f64,
    pub(crate) dangerous_file_warning: Option<String>,
    pub(crate) ban_info_modal_open: bool,

    // F5–F7 state: group metadata, communities, archived setting, persistent labels, media hub scope
    pub(crate) group_metadata: HashMap<String, GroupMetadata>,
    pub(crate) group_info_ui: crate::ui::right_drawer::GroupInfoUiState,
    pub(crate) communities: Vec<CommunitySummary>,
    pub(crate) communities_loading: bool,
    pub(crate) communities_error: Option<String>,
    pub(crate) selected_community_jid: Option<String>,
    pub(crate) keep_archived: bool,
    pub(crate) labels: Vec<ChatLabel>,
    pub(crate) media_hub_scope_chat_id: Option<String>,
    pub(crate) media_hub_items: Vec<MediaHubItem>,

    // F6 state: status viewer & composers, menu submenus, label creator, PIN dialog, confirm modals
    pub(crate) status_viewer_ui: crate::ui::status_view::StatusViewerUiState,
    pub(crate) my_last_status_time: Option<String>,
    pub(crate) chat_menu_sub: crate::ui::overlays::ChatMenuSubmenuState,
    pub(crate) create_label_dlg: crate::ui::overlays::CreateLabelDialogState,
    pub(crate) pin_dialog: crate::pin_lock::PinDialogState,
    pub(crate) confirm_clear_chat_id: Option<String>,
    pub(crate) confirm_leave_group_id: Option<String>,
    pub(crate) blocked_contacts: Vec<wahadesk_core::BlockedContact>,
    pub(crate) create_dialog: Option<crate::ui::groups_admin::CreateDialogState>,
    pub(crate) group_admin_ui: crate::ui::groups_admin::GroupAdminUiState,
    pub(crate) group_invite_link: Option<(String, String)>,
    pub(crate) confirm_block_contact: Option<(String, String, bool)>,
    pub(crate) confirm_participant_action: Option<(String, String, String, String)>,
    pub(crate) confirm_logout_account_id: Option<String>,
    /// Akun yang labelnya terakhir diminta, untuk deteksi ganti akun.
    pub(crate) labels_account_id: Option<String>,
    pub(crate) chat_theme_idx: usize,
    pub(crate) media_hub_ui: crate::ui::media_hub::MediaHubUiState,
    pub(crate) assistant_ui: crate::ui::assistant::AssistantUiState,
    pub(crate) calls_ui: crate::ui::calls::CallsUiState,
    // F11-03: App-level Argon2id PIN lock screen
    // Perbaikan kelompok 2: state per-chat yang tidak boleh bocor antar-chat.
    pub(crate) pending_sends: HashMap<String, PendingSend>,
    /// Presence nyata per chat (event presence.update / GET presence).
    pub(crate) presences: HashMap<String, Vec<ChatPresence>>,
    /// DM status (hati/balasan) menunggu hasil kirim untuk banner jujur:
    /// (chat_id, nama pengirim, apakah hati).
    pub(crate) pending_status_dm: Option<(String, String, bool)>,
    /// Throttle startTyping: (chat_id, waktu egui terakhir dikirim).
    pub(crate) typing_sent: Option<(String, f64)>,
    pub(crate) saved_reply_targets: HashMap<String, ReplyTarget>,
    pub(crate) pending_open_chat_id: Option<String>,
    pub(crate) group_info_inflight: HashSet<String>,
    pub(crate) group_info_failed: HashSet<String>,
    pub(crate) conversation_near_bottom: bool,
    pub(crate) pending_new_message_count: usize,
    pub(crate) awaiting_initial_messages: bool,
    pub(crate) unread_banner_seen_chats: HashSet<String>,
    pub(crate) focus_drawer_search: bool,
    pub(crate) app_lock_enabled: bool,
    pub(crate) app_locked: bool,
    pub(crate) app_lock_pin_input: String,
    pub(crate) app_lock_error: Option<String>,
    // Issue 3: keadaan muat per halaman + pelacakan tab/akun untuk
    // pemicu fetch terpusat dan merge daftar chat.
    pub(crate) archived_page_state: PageLoadState,
    pub(crate) channels_page_state: PageLoadState,
    pub(crate) status_page_state: PageLoadState,
    pub(crate) communities_page_state: PageLoadState,
    pub(crate) calls_page_state: PageLoadState,
    pub(crate) chats_account_id: Option<String>,
    pub(crate) last_nav_tab: Option<NavTab>,
    pub(crate) last_channel_reload_ts: i64,
}

/// Urutan daftar chat sama seperti storage: pinned, pesan terakhir,
/// nama, chat_id (tiebreak stabil untuk paginasi).
pub(crate) fn sort_chats_for_list(chats: &mut [Chat]) {
    chats.sort_by(|a, b| {
        b.is_pinned
            .cmp(&a.is_pinned)
            .then_with(|| {
                b.last_message_ts
                    .unwrap_or(0)
                    .cmp(&a.last_message_ts.unwrap_or(0))
            })
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.chat_id.cmp(&b.chat_id))
    });
}

/// Gabungkan hasil fetch (jendela utama 200 atau halaman
/// Arsip/Channel) ke daftar yang sudah ada tanpa membuang chat di
/// luar jendela itu (issue 3). Baris masuk menggantikan baris lama
/// dengan chat_id sama; bendera lokal favorit/kunci dipertahankan
/// bila baris masuk tidak membawanya.
pub(crate) fn merge_chats(existing: &mut Vec<Chat>, incoming: Vec<Chat>) {
    for mut chat in incoming {
        if let Some(old) = existing.iter_mut().find(|c| c.chat_id == chat.chat_id) {
            if old.is_favorite {
                chat.is_favorite = true;
            }
            if old.is_locked {
                chat.is_locked = true;
            }
            if chat.community_jid.is_none() {
                chat.community_jid = old.community_jid.clone();
            }
            if chat.description.is_none() {
                chat.description = old.description.clone();
            }
            if chat.participant_count == 0 {
                chat.participant_count = old.participant_count;
            }
            *old = chat;
        } else {
            existing.push(chat);
        }
    }
    sort_chats_for_list(existing);
}

/// Gabungkan halaman pesan lebih lama: dedupe per message_id,
/// urut (timestamp, message_id). Return jumlah pesan baru.
pub(crate) fn merge_older_messages(existing: &mut Vec<Message>, older: Vec<Message>) -> usize {
    let mut added = 0;
    for msg in older {
        if !existing.iter().any(|m| m.message_id == msg.message_id) {
            existing.push(msg);
            added += 1;
        }
    }
    existing.sort_by(|a, b| {
        a.timestamp
            .cmp(&b.timestamp)
            .then_with(|| a.message_id.cmp(&b.message_id))
    });
    added
}

/// Kelompokkan status per pengirim untuk tampilan + viewer: grup
/// diurutkan dari status terbaru grupnya, di dalam grup dari yang
/// terlama ke terbaru (urutan putar WhatsApp). Input diasumsikan
/// urut timestamp menurun dari engine.
pub(crate) fn group_status_items(items: Vec<StatusItem>) -> Vec<StatusItem> {
    let mut group_order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<StatusItem>> = HashMap::new();
    for item in items {
        if !groups.contains_key(&item.sender_jid) {
            group_order.push(item.sender_jid.clone());
        }
        groups
            .entry(item.sender_jid.clone())
            .or_default()
            .push(item);
    }
    let mut out = Vec::new();
    for sender in group_order {
        if let Some(mut group) = groups.remove(&sender) {
            group.reverse();
            out.extend(group);
        }
    }
    out
}

impl WahaDeskApp {
    pub(crate) fn new(ctx: egui::Context, db_path: PathBuf) -> Self {
        let data_dir = db_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let notify_shared = crate::notify::new_shared_notify_state();
        let worker = spawn_worker(ctx, db_path, notify_shared.clone());
        let _ = worker.cmd_tx.send(AppCommand::Bootstrap);

        let mut app = Self {
            runtime: AppRuntime::Live(worker),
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
            messages_chat_id: None,
            messages_cache: HashMap::new(),
            messages_load_error: None,
            focus_composer_pending: false,
            scroll_to_bottom_frames: 0,
            reply_target: None,
            media_textures: HashMap::new(),
            media_requested: HashSet::new(),
            media_preview_states: HashMap::new(),
            media_full_paths: HashMap::new(),
            media_opening: HashSet::new(),
            media_open_errors: HashMap::new(),
            avatar_textures: HashMap::new(),
            avatar_requested: HashSet::new(),
            stickers: Vec::new(),
            sticker_packs: Vec::new(),
            sticker_counts: StickerCountsDto::default(),
            sticker_tab: StickerTab::Recent,
            sticker_status: None,
            sticker_loading: false,
            sticker_visible: 96,
            show_sticker_drawer: false,
            auto_download_media: true,
            stay_logged_in: true,
            hide_notif_preview: false,
            desktop_notifications: true,
            notif_status: None,
            notify_shared: crate::notify::new_shared_notify_state(),
            motion_preference: crate::ui::responsive::MotionPreference::System,
            ui_zoom: 1.0,
            compact_show_conversation: false,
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
            qr_last_refresh_at: 0.0,
            pairing: crate::ui::login_loading::PairingUiState::default(),
            chats_total: None,
            chats_has_more: false,
            chats_loading_more: false,
            chats_next_offset: 0,
            chats_load_more_error: None,
            messages_total: None,
            messages_has_more: false,
            older_loading: false,
            older_error: None,
            pending_window_grow: 0,
            search_total: None,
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
            drawer_last_mode: RightDrawerMode::GroupInfo,
            drawer_search_query: String::new(),
            calendar: CalendarPickerState::default(),
            chat_options_open: false,
            chat_options_anchor: egui::pos2(0.0, 0.0),
            chat_options_target: None,
            chat_options_opened_at: f64::NEG_INFINITY,
            label_filter_open: false,
            label_filter_anchor: egui::pos2(0.0, 0.0),
            label_filter_opened_at: f64::NEG_INFINITY,
            selected_label: None,
            favorite_chats: HashSet::new(),
            muted_chats: HashSet::new(),
            chat_labels: HashMap::new(),
            statuses: Vec::new(),
            active_status_idx: None,
            status_reply_draft: String::new(),
            media_hub_open: false,
            media_hub_tab: MediaHubTab::Media,
            media_viewer: crate::ui::media_viewer::InAppMediaViewer::default(),
            show_design_sheet: false,
            feature_flags: FeatureFlags::default(),
            engine_health: EngineHealth::Connecting,
            engine_capabilities: EngineCapabilities::limited_unknown(),
            sync_progress: None,
            show_assistant_rail_icon: true,
            assistant_activation_open: false,
            profile_popover_open: false,
            profile_popover_anchor: egui::pos2(64.0, 820.0),
            profile_popover_opened_at: f64::NEG_INFINITY,
            last_sync_ts: None,
            drafts: HashMap::new(),
            chat_initial_unread: 0,
            selection_mode: false,
            selected_message_ids: HashSet::new(),
            scroll_to_message_id: None,
            highlighted_message_id: None,
            unhealthy_since: Some(0.0),
            unlocked_chats: HashSet::new(),
            pin_input: String::new(),
            pin_error: None,
            local_pin_hash: None,
            show_attach_menu: false,
            show_emoji_picker: false,
            vn_record_started: None,
            sidebar_menu_open: false,
            sidebar_menu_anchor: egui::pos2(440.0, 56.0),
            sidebar_menu_opened_at: f64::NEG_INFINITY,
            dangerous_file_warning: None,
            ban_info_modal_open: false,
            group_metadata: HashMap::new(),
            group_info_ui: crate::ui::right_drawer::GroupInfoUiState::default(),
            communities: Vec::new(),
            communities_loading: false,
            communities_error: None,
            selected_community_jid: None,
            keep_archived: true,
            labels: Vec::new(),
            media_hub_scope_chat_id: None,
            media_hub_items: Vec::new(),
            status_viewer_ui: crate::ui::status_view::StatusViewerUiState::default(),
            my_last_status_time: None,
            chat_menu_sub: crate::ui::overlays::ChatMenuSubmenuState::default(),
            create_label_dlg: crate::ui::overlays::CreateLabelDialogState::default(),
            pin_dialog: crate::pin_lock::PinDialogState::default(),
            confirm_clear_chat_id: None,
            confirm_leave_group_id: None,
            blocked_contacts: Vec::new(),
            create_dialog: None,
            group_admin_ui: Default::default(),
            group_invite_link: None,
            confirm_block_contact: None,
            confirm_participant_action: None,
            confirm_logout_account_id: None,
            labels_account_id: None,
            chat_theme_idx: 0,
            media_hub_ui: crate::ui::media_hub::MediaHubUiState::default(),
            assistant_ui: crate::ui::assistant::AssistantUiState::default(),
            calls_ui: crate::ui::calls::CallsUiState::default(),
            pending_sends: HashMap::new(),
            presences: HashMap::new(),
            pending_status_dm: None,
            typing_sent: None,
            saved_reply_targets: HashMap::new(),
            pending_open_chat_id: None,
            focus_composer: false,
            group_info_inflight: HashSet::new(),
            group_info_failed: HashSet::new(),
            conversation_near_bottom: true,
            pending_new_message_count: 0,
            awaiting_initial_messages: false,
            unread_banner_seen_chats: HashSet::new(),
            focus_drawer_search: false,
            app_lock_enabled: false,
            app_locked: false,
            app_lock_pin_input: String::new(),
            app_lock_error: None,
            archived_page_state: PageLoadState::Idle,
            channels_page_state: PageLoadState::Idle,
            status_page_state: PageLoadState::Idle,
            communities_page_state: PageLoadState::Idle,
            calls_page_state: PageLoadState::Idle,
            chats_account_id: None,
            last_nav_tab: None,
            last_channel_reload_ts: 0,
        };
        // Worker dan UI harus berbagi keadaan notifikasi yang sama.
        app.notify_shared = notify_shared;
        app
    }

    pub(crate) fn new_demo(ctx: egui::Context, config: DemoConfig) -> Self {
        let snap = build_demo_snapshot();
        let preset = DemoScreenPreset::for_screen(config.screen);

        let mut demo_messages = snap.messages.clone();
        if preset.show_emoji_picker {
            if let Some(last) = demo_messages.last().cloned() {
                let matrix = [
                    "Matriks emoji: \u{1f469}\u{200d}\u{1f4bb} \u{1f44d}\u{1f3fd} \u{1f1ee}\u{1f1e9} 1\u{fe0f}\u{20e3} \u{2764}\u{fe0f} \u{1f525} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
                    "\u{1f602}\u{1f602}\u{1f602}",
                    "Siap, sampai jumpa besok \u{1f64f}\u{1f3fd} https://example.com/emoji",
                ];
                for (k, body) in matrix.iter().enumerate() {
                    let mut m = last.clone();
                    m.message_id = format!("demo-emoji-{k}");
                    m.body = body.to_string();
                    m.msg_type = "text".to_string();
                    m.media_ref = None;
                    m.timestamp += 60 * (k as i64 + 1);
                    m.reaction = (k == 0).then(|| "\u{2764}\u{fe0f}".to_string());
                    demo_messages.push(m);
                }
            }
        }

        let mut ws_states = HashMap::new();
        for inst in &snap.instances {
            ws_states.insert(inst.id.clone(), WsConnectionState::Connected);
        }

        let (demo_stickers, demo_packs, demo_counts) = build_demo_stickers(&ctx);

        let (qr_session, qr_texture) = if preset.explicit_qr_mode {
            (
                Some("default".to_string()),
                build_qr_texture(&ctx, DEMO_QR_RAW),
            )
        } else {
            (None, None)
        };

        let mut app = Self {
            runtime: AppRuntime::Demo(snap.store),
            data_dir: PathBuf::from("."),
            nav_tab: preset.nav_tab,
            settings_section: SettingsSection::AccountsAndDevices,
            settings_search: String::new(),
            instances: snap.instances,
            accounts: snap.accounts,
            ws_states,
            ws_auth_mode: WsAuthMode::Header,
            selected_account_id: Some(snap.selected_account_id),
            chats: snap.chats,
            selected_chat_id: Some(snap.selected_chat_id.clone()),
            messages: demo_messages,
            messages_chat_id: Some(snap.selected_chat_id),
            messages_cache: HashMap::new(),
            messages_load_error: None,
            focus_composer_pending: false,
            scroll_to_bottom_frames: 2,
            reply_target: None,
            media_textures: HashMap::new(),
            media_requested: HashSet::new(),
            media_preview_states: HashMap::new(),
            media_full_paths: HashMap::new(),
            media_opening: HashSet::new(),
            media_open_errors: HashMap::new(),
            avatar_textures: HashMap::new(),
            avatar_requested: HashSet::new(),
            stickers: demo_stickers,
            sticker_packs: demo_packs,
            sticker_counts: demo_counts,
            sticker_tab: StickerTab::Recent,
            sticker_status: Some(
                "Mode demo: stiker sintetis (Terbaru/Favorit/Paket). Pack terpasang di HP tidak dapat didaftar protokol; hanya pack yang diketahui yang tampil."
                    .to_string(),
            ),
            sticker_loading: false,
            sticker_visible: 96,
            show_sticker_drawer: false,
            auto_download_media: true,
            stay_logged_in: true,
            hide_notif_preview: false,
            desktop_notifications: true,
            notif_status: None,
            notify_shared: crate::notify::new_shared_notify_state(),
            motion_preference: crate::ui::responsive::MotionPreference::System,
            ui_zoom: 1.0,
            compact_show_conversation: false,
            voice_recorder: VoiceRecorder::default(),
            chat_filter: preset.chat_filter,
            show_new_chat: false,
            new_chat_phone: String::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            composer_text: String::new(),
            sending_in_flight: false,
            ambiguous_send_warning: false,
            new_account_name: "akun-2".into(),
            qr_session,
            qr_texture,
            qr_last_refresh_at: 0.0,
            pairing: crate::ui::login_loading::PairingUiState::default(),
            chats_total: None,
            chats_has_more: false,
            chats_loading_more: false,
            chats_next_offset: 0,
            chats_load_more_error: None,
            messages_total: None,
            messages_has_more: false,
            older_loading: false,
            older_error: None,
            pending_window_grow: 0,
            search_total: None,
            form_name: "WAHA Remote".into(),
            form_url: "https://waha.example.com".into(),
            form_kind: ConnectionKind::Remote,
            form_api_key: String::new(),
            form_ca_path: String::new(),
            last_test_result: None,
            retention_days: DEFAULT_RETENTION_DAYS,
            media_dir_input: "(mode demo)".to_string(),
            security_events: snap.security_events,
            confirm_wipe_all: false,
            banner_info: None,
            banner_error: None,
            bootstrapping: preset.bootstrapping,
            explicit_qr_mode: preset.explicit_qr_mode,
            right_drawer: preset.right_drawer,
            drawer_last_mode: if preset.right_drawer == RightDrawerMode::None {
                RightDrawerMode::GroupInfo
            } else {
                preset.right_drawer
            },
            drawer_search_query: String::new(),
            calendar: preset.calendar,
            chat_options_open: preset.chat_options_open,
            chat_options_anchor: preset.chat_options_anchor,
            chat_options_target: None,
            chat_options_opened_at: f64::NEG_INFINITY,
            label_filter_open: preset.label_filter_open,
            label_filter_anchor: preset.label_filter_anchor,
            label_filter_opened_at: f64::NEG_INFINITY,
            selected_label: None,
            favorite_chats: snap.favorite_chats,
            muted_chats: snap.muted_chats,
            chat_labels: snap.chat_labels,
            statuses: snap.statuses,
            active_status_idx: preset.active_status_idx,
            status_reply_draft: String::new(),
            media_hub_open: preset.media_hub_open,
            media_hub_tab: preset.media_hub_tab,
            media_viewer: crate::ui::media_viewer::InAppMediaViewer::default(),
            show_design_sheet: preset.show_design_sheet,
            feature_flags: FeatureFlags::default(),
            engine_health: preset.engine_health.clone(),
            engine_capabilities: EngineCapabilities::embedded_go(),
            // Tidak ada persen sinkronisasi nyata; indeterminate jujur.
            sync_progress: None,
            show_assistant_rail_icon: true,
            assistant_activation_open: false,
            profile_popover_open: false,
            profile_popover_anchor: egui::pos2(64.0, 820.0),
            profile_popover_opened_at: f64::NEG_INFINITY,
            last_sync_ts: Some(Local::now().timestamp()),
            drafts: HashMap::new(),
            chat_initial_unread: 1,
            selection_mode: false,
            selected_message_ids: HashSet::new(),
            scroll_to_message_id: None,
            highlighted_message_id: None,
            unhealthy_since: if matches!(preset.engine_health, EngineHealth::Healthy) {
                None
            } else {
                Some(-5.0)
            },
            unlocked_chats: HashSet::new(),
            pin_input: String::new(),
            pin_error: None,
            local_pin_hash: None,
            show_attach_menu: false,
            show_emoji_picker: preset.show_emoji_picker,
            vn_record_started: None,
            sidebar_menu_open: false,
            sidebar_menu_anchor: egui::pos2(440.0, 56.0),
            sidebar_menu_opened_at: f64::NEG_INFINITY,
            dangerous_file_warning: None,
            ban_info_modal_open: false,
            group_metadata: snap.group_metadata,
            group_info_ui: crate::ui::right_drawer::GroupInfoUiState::default(),
            selected_community_jid: if preset.nav_tab == NavTab::Communities {
                snap.communities.first().map(|c| c.jid.clone())
            } else {
                None
            },
            communities: snap.communities,
            communities_loading: false,
            communities_error: None,
            keep_archived: true,
            labels: crate::ui::DEFAULT_LABELS
                .iter()
                .enumerate()
                .map(|(i, (name, col))| ChatLabel {
                    id: format!("demo-lbl-{i}"),
                    account_id: crate::demo::DEMO_ACCOUNT_ID.to_string(),
                    name: (*name).to_string(),
                    color_hex: format!("#{:02X}{:02X}{:02X}", col.r(), col.g(), col.b()),
                    is_local: true,
                    created_at: i as i64,
                })
                .collect(),
            media_hub_scope_chat_id: None,
            media_hub_items: Vec::new(),
            status_viewer_ui: crate::ui::status_view::StatusViewerUiState::default(),
            my_last_status_time: None,
            chat_menu_sub: crate::ui::overlays::ChatMenuSubmenuState::default(),
            create_label_dlg: crate::ui::overlays::CreateLabelDialogState::default(),
            pin_dialog: crate::pin_lock::PinDialogState::default(),
            confirm_clear_chat_id: None,
            confirm_leave_group_id: None,
            blocked_contacts: Vec::new(),
            create_dialog: None,
            group_admin_ui: Default::default(),
            group_invite_link: None,
            confirm_block_contact: None,
            confirm_participant_action: None,
            confirm_logout_account_id: None,
            labels_account_id: None,
            chat_theme_idx: 0,
            media_hub_ui: crate::ui::media_hub::MediaHubUiState::default(),
            assistant_ui: crate::ui::assistant::AssistantUiState::default(),
            calls_ui: {
                let mut ui_calls = crate::ui::calls::CallsUiState::default();
                let now_ts = Local::now().timestamp();
                ui_calls.history = vec![
                    wahadesk_storage::CallRecord {
                        id: "demo-call-1".into(),
                        account_id: crate::demo::DEMO_ACCOUNT_ID.into(),
                        call_id: "wa-demo-call-1".into(),
                        peer_jid: "6280000000006@s.whatsapp.net".into(),
                        peer_name: "Joko Contoh".into(),
                        direction: "outgoing".into(),
                        is_video: false,
                        is_group: false,
                        started_at: now_ts - 3600,
                        duration_s: 258,
                        outcome: "completed".into(),
                    },
                    wahadesk_storage::CallRecord {
                        id: "demo-call-2".into(),
                        account_id: crate::demo::DEMO_ACCOUNT_ID.into(),
                        call_id: "wa-demo-call-2".into(),
                        peer_jid: "6280000000007@s.whatsapp.net".into(),
                        peer_name: "Siti Rahmawati".into(),
                        direction: "incoming".into(),
                        is_video: true,
                        is_group: false,
                        started_at: now_ts - 86_400,
                        duration_s: 0,
                        outcome: "missed".into(),
                    },
                ];
                ui_calls
            },
            pending_sends: HashMap::new(),
            presences: HashMap::new(),
            pending_status_dm: None,
            typing_sent: None,
            saved_reply_targets: HashMap::new(),
            pending_open_chat_id: None,
            focus_composer: false,
            group_info_inflight: HashSet::new(),
            group_info_failed: HashSet::new(),
            conversation_near_bottom: true,
            pending_new_message_count: 0,
            awaiting_initial_messages: false,
            unread_banner_seen_chats: HashSet::new(),
            focus_drawer_search: false,
            app_lock_enabled: false,
            app_locked: false,
            app_lock_pin_input: String::new(),
            app_lock_error: None,
            archived_page_state: PageLoadState::Loaded,
            channels_page_state: PageLoadState::Loaded,
            status_page_state: PageLoadState::Loaded,
            communities_page_state: PageLoadState::Loaded,
            calls_page_state: PageLoadState::Loaded,
            chats_account_id: None,
            last_nav_tab: Some(preset.nav_tab),
            last_channel_reload_ts: 0,
        };
        if config.screen == DemoScreen::MediaPreview {
            // Layar demo pratinjau media: chat sintetis berisi foto, video,
            // GIF, dan satu pratinjau gagal dengan tombol coba lagi.
            let demo_chat = "628000000006@s.whatsapp.net".to_string();
            if let AppRuntime::Demo(store) = &app.runtime {
                app.messages = store.messages_for(&demo_chat);
            }
            app.selected_chat_id = Some(demo_chat);
            let gradient = |w: usize, h: usize, top: [u8; 3], bottom: [u8; 3]| {
                let mut rgba = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    let t = y as f32 / h.max(1) as f32;
                    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
                    for _ in 0..w {
                        rgba.extend_from_slice(&[
                            mix(top[0], bottom[0]),
                            mix(top[1], bottom[1]),
                            mix(top[2], bottom[2]),
                            255,
                        ]);
                    }
                }
                egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
            };
            for (id, img) in [
                (
                    "demo-media-photo",
                    gradient(320, 200, [0x21, 0xC0, 0x63], [0x0B, 0x3D, 0x2E]),
                ),
                (
                    "demo-media-video",
                    gradient(320, 180, [0x53, 0xBD, 0xEB], [0x1D, 0x2B, 0x53]),
                ),
                (
                    "demo-media-gif",
                    gradient(280, 200, [0xF1, 0x5C, 0x6D], [0x5C, 0x1D, 0x2E]),
                ),
            ] {
                let tex =
                    ctx.load_texture(format!("media_{id}"), img, egui::TextureOptions::LINEAR);
                app.media_textures.insert(id.to_string(), tex);
                app.media_preview_states.insert(
                    id.to_string(),
                    crate::ui::media_viewer::MediaPreviewState::Ready,
                );
            }
            app.media_preview_states.insert(
                "demo-media-failed".to_string(),
                crate::ui::media_viewer::MediaPreviewState::Failed(
                    "Thumbnail tidak tersedia untuk media ini. Ketuk Coba lagi atau Unduh penuh."
                        .to_string(),
                ),
            );
        }
        app
    }

    /// F4-15: Read receipts must NEVER be sent while the desktop window is unfocused/hidden
    /// or while the chat is still behind a PIN lock gate.
    pub(crate) fn should_send_read_receipt(
        window_focused: bool,
        has_unread: bool,
        is_locked: bool,
    ) -> bool {
        window_focused && has_unread && !is_locked
    }

    /// Chat terkunci yang PIN-nya belum dibuka pada sesi ini.
    pub(crate) fn chat_locked_behind_pin(&self, chat_id: &str) -> bool {
        self.chats
            .iter()
            .any(|c| c.chat_id == chat_id && c.is_locked)
            && !self.unlocked_chats.contains(chat_id)
    }

    /// Hidrasi set favorit/senyap dari data chat (DB), agar toggle setelah
    /// restart tidak berbalik dari keadaan tersimpan.
    pub(crate) fn hydrate_chat_flags(&mut self) {
        let now_ts = Local::now().timestamp();
        self.favorite_chats = self
            .chats
            .iter()
            .filter(|c| c.is_favorite)
            .map(|c| c.chat_id.clone())
            .collect();
        self.muted_chats = self
            .chats
            .iter()
            .filter(|c| is_muted_at(c.muted_until, now_ts))
            .map(|c| c.chat_id.clone())
            .collect();
    }

    /// Simpan pesan aktif ke cache per-chat (batas 24 chat, buang
    /// entri lain secara arbitrer; chat aktif tidak pernah dibuang).
    pub(crate) fn cache_current_messages(&mut self) {
        let Some(cid) = self.messages_chat_id.clone() else {
            return;
        };
        self.messages_cache
            .insert(cid.clone(), self.messages.clone());
        while self.messages_cache.len() > 24 {
            let Some(victim) = self.messages_cache.keys().find(|k| **k != cid).cloned() else {
                break;
            };
            self.messages_cache.remove(&victim);
        }
    }

    /// Tetapkan pesan milik `chat_id` sebagai pesan aktif + cache.
    pub(crate) fn set_messages(&mut self, chat_id: &str, messages: Vec<Message>) {
        self.messages_cache
            .insert(chat_id.to_string(), messages.clone());
        self.messages = messages;
        self.messages_chat_id = Some(chat_id.to_string());
        self.messages_load_error = None;
    }

    /// Kosongkan pesan aktif beserta pemiliknya (tutup/ganti akun/wipe).
    pub(crate) fn clear_active_messages(&mut self) {
        self.messages.clear();
        self.messages_chat_id = None;
        self.messages_load_error = None;
        self.awaiting_initial_messages = false;
        self.focus_composer_pending = false;
    }

    /// Urutan chat yang benar-benar terlihat di sidebar (tab, filter,
    /// label, pencarian) — sumber yang sama dengan render daftar,
    /// dipakai Alt+Up/Down agar tidak melompat ke chat tersembunyi.
    pub(crate) fn visible_chat_ids(&self) -> Vec<String> {
        let q_lower = self.search_query.trim().to_ascii_lowercase();
        self.chats
            .iter()
            .filter(|c| {
                let matches_tab = match self.nav_tab {
                    NavTab::Archived => c.is_archived,
                    NavTab::Channels => c.is_channel || c.chat_id.ends_with("@newsletter"),
                    NavTab::Communities => !c.is_archived && c.chat_id.ends_with("@g.us"),
                    _ => match self.chat_filter {
                        ChatFilter::All => !c.is_archived && !c.is_channel,
                        ChatFilter::Unread => !c.is_archived && c.unread_count > 0,
                        ChatFilter::Favorites => {
                            !c.is_archived
                                && (c.is_favorite || self.favorite_chats.contains(&c.chat_id))
                        }
                        ChatFilter::Groups => !c.is_archived && c.chat_id.ends_with("@g.us"),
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
            .map(|c| c.chat_id.clone())
            .collect()
    }

    /// F4-17: Saves the active chat's composer text as a draft, selects `new_chat_id`,
    /// restores any draft for `new_chat_id`, and respects F4-15 focus rules.
    pub(crate) fn open_chat(&mut self, new_chat_id: String, window_focused: bool) {
        // Mode satu panel (<900): membuka chat menampilkan percakapan.
        self.compact_show_conversation = true;
        let reopening_same = self.selected_chat_id.as_deref() == Some(new_chat_id.as_str());
        // Klik chat yang sama = no-op total: tidak reset drawer/seleksi/
        // draf dan tidak reload. Pengecualian: muat sebelumnya gagal
        // (klik ulang = refresh eksplisit) atau pesan aktif bukan milik
        // chat ini (state belum konsisten, harus dimuat).
        if reopening_same
            && self.messages_chat_id.as_deref() == Some(new_chat_id.as_str())
            && self.messages_load_error.is_none()
        {
            return;
        }
        // Cache pesan chat sebelumnya sebelum berpindah.
        self.cache_current_messages();
        if let Some(prev_cid) = self.selected_chat_id.clone() {
            if self.composer_text.trim().is_empty() {
                self.drafts.remove(&prev_cid);
            } else {
                self.drafts
                    .insert(prev_cid.clone(), self.composer_text.clone());
            }
            match self.reply_target.take() {
                Some(rt) => {
                    self.saved_reply_targets.insert(prev_cid, rt);
                }
                None => {
                    self.saved_reply_targets.remove(&prev_cid);
                }
            }
        }
        self.composer_text = self.drafts.get(&new_chat_id).cloned().unwrap_or_default();
        self.reply_target = self.saved_reply_targets.get(&new_chat_id).cloned();
        self.selection_mode = false;
        self.selected_message_ids.clear();
        self.pin_input.clear();
        self.pin_error = None;
        // State per-chat tidak boleh bocor ke chat berikutnya (draft tetap).
        self.drawer_search_query.clear();
        self.calendar.open = false;
        self.calendar.selected_date = None;
        self.calendar = CalendarPickerState {
            opened_at: self.calendar.opened_at,
            ..CalendarPickerState::default()
        };
        self.show_attach_menu = false;
        self.show_emoji_picker = false;
        self.show_sticker_drawer = false;
        self.chat_options_open = false;
        self.chat_options_target = None;
        self.highlighted_message_id = None;
        self.scroll_to_message_id = None;
        self.pending_new_message_count = 0;
        self.conversation_near_bottom = true;
        self.awaiting_initial_messages = true;
        self.messages_total = None;
        self.messages_has_more = false;
        self.older_loading = false;
        self.older_error = None;
        self.pending_window_grow = 0;
        self.group_info_failed.remove(&new_chat_id);

        let (initial_unread, is_locked) = self
            .chats
            .iter()
            .find(|c| c.chat_id == new_chat_id)
            .map(|c| {
                (
                    c.unread_count.max(0) as usize,
                    c.is_locked && !self.unlocked_chats.contains(&c.chat_id),
                )
            })
            .unwrap_or((0, false));
        // Banner unread hanya pada pembukaan pertama; membuka ulang chat
        // yang sama / kembali setelah dibaca tidak menampilkannya lagi.
        // Pesan unread baru saat chat tidak aktif menghapus tanda ini
        // (lihat IncomingMessage).
        if reopening_same || self.unread_banner_seen_chats.contains(&new_chat_id) {
            self.chat_initial_unread = 0;
        } else {
            self.chat_initial_unread = initial_unread;
            if initial_unread > 0 {
                self.unread_banner_seen_chats.insert(new_chat_id.clone());
            }
        }
        self.selected_chat_id = Some(new_chat_id.clone());
        // Immediacy (P0): seketika tampilkan cache chat ini bila ada,
        // selain itu kanvas kosong/skeleton — TIDAK PERNAH bubble chat
        // sebelumnya. Worker tetap menyegarkan di latar.
        self.messages = self
            .messages_cache
            .get(&new_chat_id)
            .cloned()
            .unwrap_or_default();
        self.messages_chat_id = Some(new_chat_id.clone());
        self.messages_load_error = None;
        if !self.messages.is_empty() {
            self.scroll_to_bottom_frames = 2;
        }
        // Fokus composer sekali, kecuali terkunci PIN / baca-saja.
        self.focus_composer_pending = !is_locked && !self.chat_is_read_only(&new_chat_id);

        let send_read_receipt =
            Self::should_send_read_receipt(window_focused, initial_unread > 0, is_locked);
        if send_read_receipt {
            if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == new_chat_id) {
                c.unread_count = 0;
            }
        }

        if let Some(acc_id) = self.selected_account_id.clone() {
            self.send_cmd(AppCommand::SelectChat {
                account_id: acc_id,
                chat_id: new_chat_id,
                send_read_receipt,
            });
        }
    }

    pub(crate) fn is_sending_in_chat(&self, chat_id: &str) -> bool {
        self.pending_sends.contains_key(chat_id)
    }

    /// Baca-saja untuk chat tertentu: akun tanpa scope send, saluran
    /// (@newsletter), atau grup pengumuman tempat pengguna bukan admin.
    pub(crate) fn chat_is_read_only(&self, chat_id: &str) -> bool {
        if self.current_account().map(|a| a.read_only).unwrap_or(false) {
            return true;
        }
        if chat_id.ends_with("@newsletter") {
            return true;
        }
        if let Some(meta) = self.group_metadata.get(chat_id) {
            if meta.is_announcement {
                let my_jid = self.current_account().and_then(|a| a.me_id.as_deref());
                let am_admin = my_jid
                    .map(|me| meta.members.iter().any(|m| m.jid == me && m.is_admin))
                    .unwrap_or(false);
                return !am_admin;
            }
        }
        false
    }

    pub(crate) fn set_engine_health(&mut self, new_health: EngineHealth, now_secs: f64) {
        if matches!(new_health, EngineHealth::Healthy) {
            self.unhealthy_since = None;
        } else if self.unhealthy_since.is_none() {
            self.unhealthy_since = Some(now_secs);
        }
        self.engine_health = new_health;
    }

    /// F3-05: Enforces the "Stay logged in" checkbox when the desktop window closes.
    /// Returns `true` if a non-persistent session cleanup was triggered.
    pub(crate) fn handle_exit_cleanup(&mut self) -> bool {
        if self.stay_logged_in {
            return false;
        }
        let accounts: Vec<String> = self.accounts.iter().map(|a| a.id.clone()).collect();
        for acc_id in accounts {
            self.send_cmd(AppCommand::LogoutAccount { account_id: acc_id });
        }
        self.selected_account_id = None;
        self.selected_chat_id = None;
        self.chats.clear();
        self.messages_cache.clear();
        self.clear_active_messages();
        true
    }

    pub(crate) fn is_demo(&self) -> bool {
        matches!(self.runtime, AppRuntime::Demo(_))
    }
    /// Pemicu fetch terpusat saat halaman dibuka (issue 3). Dipanggil
    /// detektor perubahan tab di render_ui sehingga SEMUA jalur masuk
    /// (rail, baris Diarsipkan, drawer, menu) memuat datanya, bukan
    /// hanya jalur yang kebetulan mengirim command. Klik ulang tab
    /// yang sama juga memanggil ini sebagai refresh.
    pub(crate) fn begin_tab_load(&mut self, tab: NavTab) {
        if self.is_demo() {
            match tab {
                NavTab::Archived => self.archived_page_state = PageLoadState::Loaded,
                NavTab::Channels => self.channels_page_state = PageLoadState::Loaded,
                NavTab::Status => self.status_page_state = PageLoadState::Loaded,
                NavTab::Communities => self.communities_page_state = PageLoadState::Loaded,
                NavTab::Calls => self.calls_page_state = PageLoadState::Loaded,
                _ => {}
            }
            return;
        }
        let acc_id = self.selected_account_id.clone();
        let no_account = "Tidak ada akun terpilih; halaman tidak dapat dimuat.".to_string();
        match tab {
            NavTab::Archived => match acc_id {
                Some(acc_id) => {
                    self.archived_page_state = PageLoadState::Loading;
                    self.send_cmd(AppCommand::LoadChatPage {
                        account_id: acc_id,
                        filter: ChatListFilter::Archived,
                    });
                }
                None => self.archived_page_state = PageLoadState::Failed(no_account),
            },
            NavTab::Channels => match acc_id {
                Some(acc_id) => {
                    self.channels_page_state = PageLoadState::Loading;
                    self.last_channel_reload_ts = Local::now().timestamp();
                    self.send_cmd(AppCommand::LoadChatPage {
                        account_id: acc_id,
                        filter: ChatListFilter::Channels,
                    });
                }
                None => self.channels_page_state = PageLoadState::Failed(no_account),
            },
            NavTab::Status => match acc_id {
                Some(acc_id) => {
                    self.status_page_state = PageLoadState::Loading;
                    self.send_cmd(AppCommand::LoadStatuses { account_id: acc_id });
                }
                None => self.status_page_state = PageLoadState::Failed(no_account),
            },
            NavTab::Communities => match acc_id {
                Some(acc_id) => {
                    self.communities_page_state = PageLoadState::Loading;
                    self.communities_loading = true;
                    self.communities_error = None;
                    self.send_cmd(AppCommand::LoadCommunities { account_id: acc_id });
                }
                None => self.communities_page_state = PageLoadState::Failed(no_account),
            },
            NavTab::Calls => match acc_id {
                Some(acc_id) => {
                    self.calls_page_state = PageLoadState::Loading;
                    self.send_cmd(AppCommand::LoadCalls { account_id: acc_id });
                }
                None => self.calls_page_state = PageLoadState::Failed(no_account),
            },
            NavTab::Settings => {
                self.send_cmd(AppCommand::LoadSecurityEvents);
                self.send_cmd(AppCommand::LoadAssistantProvider);
                if let Some(acc_id) = acc_id {
                    self.send_cmd(AppCommand::LoadAssistantAudit { account_id: acc_id });
                }
            }
            NavTab::Assistant => {
                self.send_cmd(AppCommand::LoadAssistantProvider);
                if let Some(acc_id) = acc_id {
                    self.send_cmd(AppCommand::LoadAssistantAudit { account_id: acc_id });
                }
            }
            NavTab::Chats => {}
        }
    }

    pub(crate) fn page_state_mut(&mut self, tab: NavTab) -> Option<&mut PageLoadState> {
        match tab {
            NavTab::Archived => Some(&mut self.archived_page_state),
            NavTab::Channels => Some(&mut self.channels_page_state),
            NavTab::Status => Some(&mut self.status_page_state),
            NavTab::Communities => Some(&mut self.communities_page_state),
            NavTab::Calls => Some(&mut self.calls_page_state),
            _ => None,
        }
    }

    pub(crate) fn calls_supported(&self) -> bool {
        self.is_demo()
            || (self.feature_flags.calls_audio && self.engine_capabilities.supports_any_calls())
    }
    pub(crate) fn save_bool_setting(&mut self, key: &str, value: bool) {
        self.send_cmd(AppCommand::SaveSetting {
            key: key.into(),
            value: if value { "1".into() } else { "0".into() },
        });
    }
    pub(crate) fn apply_bool_setting(&mut self, key: &str, on: bool) {
        match key {
            "show_assistant_rail_icon" => self.show_assistant_rail_icon = on,
            "auto_download_media" => self.auto_download_media = on,
            "stay_logged_in" => self.stay_logged_in = on,
            "desktop_notifications" => self.desktop_notifications = on,
            "hide_notif_preview" => self.hide_notif_preview = on,
            "calls_audio" => self.feature_flags.calls_audio = on,
            "calls_video" => self.feature_flags.calls_video = on,
            "calls_group" => self.feature_flags.calls_group = on,
            "assistant_enabled" => {
                self.feature_flags.assistant = on;
                self.assistant_ui.policy.assistant_enabled = on;
            }
            "assistant_provider_enabled" => {
                self.assistant_ui.provider_enabled = on;
            }
            "assistant_mcp_server" => self.feature_flags.assistant_mcp_server = on,
            _ => {}
        }
        self.sync_calls_policy();
    }
    pub(crate) fn open_media_hub(&mut self, scope_chat_id: Option<String>, tab: MediaHubTab) {
        self.media_hub_scope_chat_id = scope_chat_id;
        self.media_hub_tab = tab;
        self.media_hub_items.clear();
        self.media_hub_ui = crate::ui::media_hub::MediaHubUiState::default();
        self.media_hub_open = true;
    }
    pub(crate) fn send_cmd(&mut self, cmd: AppCommand) {
        // Ganti akun (dari jalur UI mana pun): label akun baru wajib dimuat
        // ulang dan filter label/pencarian akun lama direset. Segarkan akun
        // yang sama hanya memuat ulang label, tanpa mereset filter.
        let mut reload_labels_for: Option<String> = None;
        if let AppCommand::SelectAccount { account_id } = &cmd {
            if self.labels_account_id.as_deref() != Some(account_id.as_str()) {
                self.selected_label = None;
                self.label_filter_open = false;
                self.search_query.clear();
                self.search_results.clear();
            }
            self.labels_account_id = Some(account_id.clone());
            reload_labels_for = Some(account_id.clone());
            // Daftar blokir akun ini agar status blokir di info kontak
            // benar tanpa membuka dialog daftar terblokir dulu.
            self.blocked_contacts.clear();
            if let AppRuntime::Live(tx) = &self.runtime {
                let _ = tx.cmd_tx.send(AppCommand::LoadBlockedContacts {
                    account_id: account_id.clone(),
                });
            }
        }
        // Chat baru (live): tandai sebagai tujuan buka agar MessagesLoaded
        // untuk chat itu boleh diterapkan; event latar lain tidak boleh
        // membajak chat aktif.
        if matches!(self.runtime, AppRuntime::Live(_)) {
            if let AppCommand::StartNewChat { phone_or_jid, .. } = &cmd {
                let cid = normalize_chat_id(phone_or_jid);
                if !cid.is_empty() {
                    self.pending_open_chat_id = Some(cid);
                }
            }
        }
        match &mut self.runtime {
            AppRuntime::Live(worker) => {
                let _ = worker.cmd_tx.send(cmd);
            }
            AppRuntime::Demo(store) => match cmd {
                AppCommand::SelectChat { chat_id, .. } => {
                    self.selected_chat_id = Some(chat_id.clone());
                    let msgs = store.messages_for(&chat_id);
                    self.set_messages(&chat_id, msgs);
                    self.awaiting_initial_messages = false;
                    self.scroll_to_bottom_frames = 2;
                }
                AppCommand::SendMessage {
                    account_id,
                    chat_id,
                    text,
                    reply_to,
                } => {
                    let msg = store.append_outbound(&account_id, &chat_id, &text, reply_to);
                    if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        chat.last_message_ts = Some(msg.timestamp);
                        chat.last_message_preview = Some(msg.body.clone());
                        chat.last_message_from_me = Some(true);
                        chat.last_message_ack = Some(msg.ack);
                    }
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.messages.push(msg);
                        self.scroll_to_bottom_frames = 2;
                    }
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.composer_text.clear();
                    }
                    self.drafts.remove(&chat_id);
                    self.pending_sends.remove(&chat_id);
                    self.sending_in_flight = !self.pending_sends.is_empty();
                    self.ambiguous_send_warning = false;
                }
                AppCommand::StarMessage {
                    chat_id,
                    message_id,
                    starred,
                    ..
                } => {
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        if let Some(m) = self
                            .messages
                            .iter_mut()
                            .find(|m| m.message_id == message_id)
                        {
                            m.is_starred = starred;
                        }
                    }
                }
                AppCommand::ReactMessage {
                    chat_id,
                    message_id,
                    emoji,
                    ..
                } => {
                    store.react_message(&chat_id, &message_id, &emoji);
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        if let Some(m) = self
                            .messages
                            .iter_mut()
                            .find(|m| m.message_id == message_id)
                        {
                            m.reaction = Some(emoji);
                        }
                    }
                }
                AppCommand::SearchLocal { query, .. } => {
                    self.search_results = store.search_messages(&query);
                    self.search_total = Some(self.search_results.len() as i64);
                }
                AppCommand::RequestPairingCode { phone, .. } => {
                    match wahadesk_waha_client::normalize_pairing_phone(&phone) {
                        Ok(_) => {
                            self.pairing.loading = false;
                            self.pairing.error = None;
                            self.pairing.code = Some("DEMO-1234".into());
                            self.pairing.expires_at = None;
                            self.pairing.notice =
                                Some("Kode sintetis mode demo; bukan kode WhatsApp asli.".into());
                        }
                        Err(e) => {
                            self.pairing.loading = false;
                            self.pairing.error = Some(e);
                        }
                    }
                }
                AppCommand::LoadMoreChats { .. } => {
                    self.chats_loading_more = false;
                    self.chats_has_more = false;
                    self.chats_total = Some(self.chats.len());
                }
                AppCommand::LoadOlderMessages { .. } => {
                    self.older_loading = false;
                    self.messages_has_more = false;
                    self.messages_total = Some(self.messages.len());
                }
                AppCommand::StartNewChat {
                    account_id,
                    phone_or_jid,
                    display_name,
                } => {
                    let cid = normalize_chat_id(&phone_or_jid);
                    if cid.is_empty() {
                        self.banner_info = Some("Nomor WhatsApp tidak valid".into());
                    } else if !self.chats.iter().any(|c| c.chat_id == cid) {
                        let name = display_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|n| !n.is_empty() && !n.contains('@'))
                            .map(str::to_string)
                            .unwrap_or_else(|| phone_or_jid.trim().to_string());
                        self.chats.insert(
                            0,
                            Chat {
                                account_id,
                                chat_id: cid.clone(),
                                name,
                                unread_count: 0,
                                last_message_ts: Some(Local::now().timestamp()),
                                last_message_preview: Some("Obrolan demo baru".to_string()),
                                picture_ref: None,
                                is_archived: false,
                                is_pinned: false,
                                is_channel: false,
                                ..Default::default()
                            },
                        );
                    }
                    if !cid.is_empty() {
                        self.selected_chat_id = Some(cid.clone());
                        let msgs = store.messages_for(&cid);
                        self.set_messages(&cid, msgs);
                        self.awaiting_initial_messages = false;
                    }
                }
                AppCommand::FetchQr { session_name, .. } => {
                    self.qr_session = Some(session_name);
                    self.banner_info = Some("Kode QR sintetis dimuat (mode demo).".into());
                }
                AppCommand::SetChatArchived {
                    chat_id, archived, ..
                } => {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.is_archived = archived;
                    }
                    self.banner_info = Some(if archived {
                        "Obrolan diarsipkan (mode demo, hanya lokal).".into()
                    } else {
                        "Obrolan dibatalkan dari arsip (mode demo, hanya lokal).".into()
                    });
                }
                AppCommand::SetChatFavorite {
                    chat_id, favorite, ..
                } => {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.is_favorite = favorite;
                    }
                    if favorite {
                        self.favorite_chats.insert(chat_id);
                    } else {
                        self.favorite_chats.remove(&chat_id);
                    }
                }
                AppCommand::SetChatMuted {
                    chat_id,
                    muted_until,
                    ..
                } => {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.muted_until = muted_until;
                    }
                    if muted_until.is_some() {
                        self.muted_chats.insert(chat_id);
                        self.banner_info =
                            Some("Notifikasi obrolan disenyapkan (mode demo, hanya lokal).".into());
                    } else {
                        self.muted_chats.remove(&chat_id);
                        self.banner_info = Some(
                            "Notifikasi obrolan dibunyikan kembali (mode demo, hanya lokal)."
                                .into(),
                        );
                    }
                }
                AppCommand::SetChatPinned {
                    chat_id, pinned, ..
                } => {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.is_pinned = pinned;
                    }
                    self.banner_info = Some(if pinned {
                        "Obrolan disematkan (mode demo, hanya lokal).".into()
                    } else {
                        "Sematan obrolan dilepas (mode demo, hanya lokal).".into()
                    });
                }
                AppCommand::SetTyping { .. } => {}
                AppCommand::HideMessagesLocal { message_ids, .. } => {
                    let count = message_ids.len();
                    self.messages
                        .retain(|m| !message_ids.contains(&m.message_id));
                    self.banner_info = Some(format!(
                        "{count} pesan disembunyikan di komputer ini (mode demo); pesan tetap ada di WhatsApp."
                    ));
                }
                AppCommand::DeleteMessagesForEveryone { message_ids, .. } => {
                    let count = message_ids.len();
                    self.messages
                        .retain(|m| !message_ids.contains(&m.message_id));
                    self.banner_info = Some(format!(
                        "{count} pesan dihapus untuk semua orang (mode demo)."
                    ));
                }
                AppCommand::SetChatLocked {
                    chat_id, locked, ..
                } => {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.is_locked = locked;
                    }
                    if !locked {
                        self.unlocked_chats.remove(&chat_id);
                    }
                }
                AppCommand::ClearChatMessages { chat_id, .. } => {
                    store.messages_by_chat.remove(&chat_id);
                    self.messages_cache.remove(&chat_id);
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.messages.clear();
                        self.messages_chat_id = Some(chat_id.clone());
                    }
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.last_message_preview = None;
                        c.unread_count = 0;
                    }
                    self.banner_info =
                        Some("Pesan obrolan dibersihkan (hanya di komputer ini).".into());
                }
                AppCommand::CreateLabel {
                    account_id,
                    name,
                    color_hex,
                } => {
                    let id = format!("demo-lbl-{}", self.labels.len() + 1);
                    self.labels.push(ChatLabel {
                        id,
                        account_id,
                        name: name.clone(),
                        color_hex,
                        is_local: true,
                        created_at: Local::now().timestamp(),
                    });
                    self.banner_info = Some(format!("Daftar '{name}' berhasil dibuat."));
                }
                AppCommand::ToggleChatLabel {
                    chat_id, label_id, ..
                } => {
                    if let Some(lbl) = self.labels.iter().find(|l| l.id == label_id) {
                        let entry = self.chat_labels.entry(chat_id).or_default();
                        if !entry.remove(&lbl.name) {
                            entry.insert(lbl.name.clone());
                        }
                    }
                }
                AppCommand::LeaveGroup { group_jid, .. } => {
                    self.chats.retain(|c| c.chat_id != group_jid);
                    self.messages_cache.remove(&group_jid);
                    if self.selected_chat_id.as_deref() == Some(group_jid.as_str()) {
                        self.selected_chat_id = None;
                        self.clear_active_messages();
                    }
                    self.banner_info = Some("Anda telah keluar dari grup (mode demo).".into());
                }
                AppCommand::PostStatus { payload, .. } => {
                    let (msg_type, caption, accent) = match payload {
                        wahadesk_core::StatusPostPayload::Text {
                            text,
                            background_hex,
                        } => (
                            "text".to_string(),
                            text,
                            crate::ui::overlays::parse_hex_color(&background_hex),
                        ),
                        wahadesk_core::StatusPostPayload::Media { caption, .. } => (
                            "image".to_string(),
                            if caption.is_empty() {
                                "[Foto] Status baru".to_string()
                            } else {
                                caption
                            },
                            egui::Color32::from_rgb(0x1D, 0x3B, 0x53),
                        ),
                    };
                    let now_lbl = format!("Hari ini pukul {}", Local::now().format("%H.%M"));
                    self.my_last_status_time = Some(now_lbl.clone());
                    self.statuses.insert(
                        0,
                        StatusItem {
                            id: format!("demo-my-st-{}", self.statuses.len() + 1),
                            sender_jid: "628000000000@s.whatsapp.net".to_string(),
                            name: "Status saya".to_string(),
                            timestamp_label: now_lbl,
                            caption,
                            msg_type,
                            media_path: None,
                            accent,
                            viewed: false,
                        },
                    );
                    self.banner_info = Some("Pembaruan status dipublikasikan (mode demo).".into());
                }
                AppCommand::PostStatusMediaFile { caption, .. } => {
                    let now_lbl = format!("Hari ini pukul {}", Local::now().format("%H.%M"));
                    self.my_last_status_time = Some(now_lbl.clone());
                    self.statuses.insert(
                        0,
                        StatusItem {
                            id: format!("demo-my-st-{}", self.statuses.len() + 1),
                            sender_jid: "628000000000@s.whatsapp.net".to_string(),
                            name: "Status saya".to_string(),
                            timestamp_label: now_lbl,
                            caption: if caption.is_empty() {
                                "[Foto] Status baru".to_string()
                            } else {
                                caption
                            },
                            msg_type: "image".to_string(),
                            media_path: None,
                            accent: egui::Color32::from_rgb(0x1D, 0x3B, 0x53),
                            viewed: false,
                        },
                    );
                    self.banner_info =
                        Some("Pembaruan status media dipublikasikan (mode demo).".into());
                }
                AppCommand::LoadMediaHub {
                    chat_id,
                    tab,
                    query,
                    sort,
                    cursor_ts,
                    ..
                } => {
                    let q_lower = query
                        .as_deref()
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty());
                    let mut items: Vec<MediaHubItem> = Vec::new();
                    for (cid, msgs) in &store.messages_by_chat {
                        if let Some(ref only_cid) = chat_id {
                            if cid != only_cid {
                                continue;
                            }
                        } else if self.chats.iter().any(|c| c.chat_id == *cid && c.is_locked) {
                            // F7-05: Always exclude locked chats in global cross-chat Media Hub!
                            continue;
                        }
                        let cname = self
                            .chats
                            .iter()
                            .find(|c| c.chat_id == *cid)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| cid.clone());
                        for m in msgs {
                            if m.is_view_once || m.is_revoked {
                                continue;
                            }
                            let tab_ok = match tab {
                                wahadesk_core::MediaHubTabKind::Media => {
                                    matches!(
                                        m.msg_type.as_str(),
                                        "image" | "video" | "gif" | "sticker"
                                    )
                                }
                                wahadesk_core::MediaHubTabKind::Documents => {
                                    m.msg_type == "document"
                                }
                                wahadesk_core::MediaHubTabKind::Links => {
                                    !crate::ui::extract_urls(&m.body).is_empty()
                                }
                            };
                            if !tab_ok {
                                continue;
                            }
                            if let Some(ref ql) = q_lower {
                                let in_b = m.body.to_ascii_lowercase().contains(ql);
                                let in_f = m
                                    .file_name
                                    .as_deref()
                                    .unwrap_or("")
                                    .to_ascii_lowercase()
                                    .contains(ql);
                                let in_c = cname.to_ascii_lowercase().contains(ql);
                                if !(in_b || in_f || in_c) {
                                    continue;
                                }
                            }
                            if let Some(cts) = cursor_ts {
                                if sort == wahadesk_core::MediaHubSort::Oldest {
                                    if m.timestamp <= cts {
                                        continue;
                                    }
                                } else if m.timestamp >= cts {
                                    continue;
                                }
                            }
                            items.push(MediaHubItem {
                                account_id: m.account_id.clone(),
                                message_id: m.message_id.clone(),
                                chat_id: m.chat_id.clone(),
                                chat_name: cname.clone(),
                                sender_name: m.sender_name.clone(),
                                msg_type: m.msg_type.clone(),
                                body: m.body.clone(),
                                media_ref: m.media_ref.clone(),
                                file_name: m.file_name.clone(),
                                file_size_bytes: m.file_size,
                                mime_type: m.mime_type.clone(),
                                duration_s: m.duration_s,
                                timestamp: m.timestamp,
                            });
                        }
                    }
                    match sort {
                        wahadesk_core::MediaHubSort::Newest => {
                            items.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
                        }
                        wahadesk_core::MediaHubSort::Oldest => {
                            items.sort_by_key(|a| a.timestamp);
                        }
                        wahadesk_core::MediaHubSort::NameAsc => {
                            items.sort_by(|a, b| {
                                let na = a.file_name.as_deref().unwrap_or(&a.body).to_lowercase();
                                let nb = b.file_name.as_deref().unwrap_or(&b.body).to_lowercase();
                                na.cmp(&nb)
                            });
                        }
                        wahadesk_core::MediaHubSort::SizeDesc => {
                            items
                                .sort_by_key(|a| std::cmp::Reverse(a.file_size_bytes.unwrap_or(0)));
                        }
                    }
                    if cursor_ts.is_some() {
                        self.media_hub_items.extend(items);
                    } else {
                        self.media_hub_items = items;
                    }
                }
                AppCommand::SaveAssistantProvider { .. } => {
                    self.banner_info = Some("Penyedia Asisten tersimpan (mode demo).".into());
                }
                AppCommand::TestAssistantProvider { config, .. } => {
                    let url = config
                        .resolved_endpoint_url()
                        .unwrap_or_else(|e| e.to_string());
                    self.assistant_ui.provider_test_status = Some(format!(
                        "Mode demo: konfigurasi valid menuju {url} (model: {}).",
                        config.model
                    ));
                }
                AppCommand::SetAssistantToolPolicy { .. }
                | AppCommand::LoadAssistantAudit { .. }
                | AppCommand::ClearAssistantAudit { .. }
                | AppCommand::ClearAssistantHistory { .. }
                | AppCommand::LoadAssistantProvider
                | AppCommand::ClearAssistantProviderApiKey { .. }
                | AppCommand::SummarizeChatWithProvider { .. }
                | AppCommand::LoadCalls { .. } => {}
                AppCommand::SaveCallRecord { record } => {
                    self.calls_ui.history.insert(0, record);
                }
                AppCommand::LoadStickers { .. } => {
                    self.sticker_loading = false;
                    self.sticker_status = Some(
                        "Mode demo: stiker sintetis tersinkron lokal (tanpa jaringan).".into(),
                    );
                }
                AppCommand::SendStickerByHash {
                    account_id,
                    chat_id,
                    sha256,
                    ..
                } => {
                    if let Some(entry) = self.stickers.iter_mut().find(|e| e.meta.sha256 == sha256)
                    {
                        entry.meta.is_recent = true;
                        entry.meta.last_sent_ts = Local::now().timestamp();
                    }
                    let msg = store.append_outbound_sticker(&account_id, &chat_id, &sha256);
                    if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        chat.last_message_ts = Some(msg.timestamp);
                        chat.last_message_preview = Some(msg.body.clone());
                    }
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.messages.push(msg);
                        self.scroll_to_bottom_frames = 2;
                    }
                    self.banner_info = Some("Stiker terkirim (mode demo, lokal).".into());
                }
                AppCommand::MarkChatRead { .. }
                | AppCommand::FetchAvatar { .. }
                | AppCommand::FetchMedia { .. }
                | AppCommand::LoadStatuses { .. }
                | AppCommand::LoadChatPage { .. }
                | AppCommand::LoadSecurityEvents
                | AppCommand::SelectAccount { .. }
                | AppCommand::FetchGroupInfo { .. }
                | AppCommand::LoadCommunities { .. }
                | AppCommand::LoadLabels { .. }
                | AppCommand::SaveSetting { .. }
                | AppCommand::LoadSetting { .. } => {}
                _ => {
                    self.banner_info = Some("Aksi dinonaktifkan di mode demo (offline).".into());
                }
            },
        }
        if let Some(account_id) = reload_labels_for {
            self.send_cmd(AppCommand::LoadLabels { account_id });
        }
    }

    pub(crate) fn drain_events(&mut self, ctx: &egui::Context) {
        const MAX_EVENTS_PER_FRAME: usize = 64;
        let events: Vec<AppEvent> = match &mut self.runtime {
            AppRuntime::Live(worker) => {
                let mut batch = Vec::new();
                while batch.len() < MAX_EVENTS_PER_FRAME {
                    match worker.evt_rx.try_recv() {
                        Ok(ev) => batch.push(ev),
                        Err(_) => break,
                    }
                }
                if batch.len() == MAX_EVENTS_PER_FRAME {
                    ctx.request_repaint();
                }
                batch
            }
            AppRuntime::Demo(_) => return,
        };

        for ev in events {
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
                            self.selected_account_id = Some(acc.clone());
                            self.labels_account_id = Some(acc.clone());
                            self.send_cmd(AppCommand::LoadLabels { account_id: acc });
                        }
                    }
                    for key in [
                        "local_pin_hash",
                        "keep_archived",
                        "chat_theme",
                        "app_lock_enabled",
                        "show_assistant_rail_icon",
                        "auto_download_media",
                        "stay_logged_in",
                        "desktop_notifications",
                        "hide_notif_preview",
                        "ws_auth_mode",
                        "calls_audio",
                        "calls_video",
                        "calls_group",
                        "assistant_enabled",
                        "assistant_provider_enabled",
                        "assistant_mcp_server",
                        "motion_preference",
                        "ui_zoom",
                    ] {
                        self.send_cmd(AppCommand::LoadSetting { key: key.into() });
                    }
                    self.send_cmd(AppCommand::LoadAssistantProvider);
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
                    self.send_cmd(AppCommand::RefreshSessions {
                        instance_id: inst.id.clone(),
                        include_stopped: true,
                    });
                    self.send_cmd(AppCommand::ConnectWebSocket {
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
                        self.qr_last_refresh_at = ctx.input(|i| i.time);
                        self.qr_session = Some(session_name);
                        self.qr_texture = build_qr_texture(ctx, &qr_raw);
                        if self.explicit_qr_mode {
                            self.nav_tab = NavTab::Chats;
                        }
                    }
                }
                AppEvent::PairingCodeLoaded {
                    code,
                    expires_in_secs,
                    ..
                } => {
                    self.pairing.loading = false;
                    self.pairing.error = None;
                    self.pairing.code = Some(code);
                    self.pairing.expires_at =
                        expires_in_secs.map(|s| ctx.input(|i| i.time) + s as f64);
                    self.pairing.notice =
                        Some("Masukkan kode ini di ponsel sebelum kedaluwarsa.".into());
                }
                AppEvent::PairingCodeFailed { error, .. } => {
                    self.pairing.loading = false;
                    self.pairing.error = Some(error);
                }
                AppEvent::ChatsPagination {
                    account_id,
                    total,
                    has_more,
                    next_offset,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        || self.chats_account_id.as_deref() == Some(account_id.as_str())
                    {
                        self.chats_total = total;
                        self.chats_has_more = has_more;
                        self.chats_next_offset = next_offset;
                    }
                }
                AppEvent::ChatsPageAppended {
                    account_id,
                    chats,
                    total,
                    has_more,
                    next_offset,
                } => {
                    self.chats_loading_more = false;
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        merge_chats(&mut self.chats, chats);
                        self.hydrate_chat_flags();
                        self.chats_total = total.or(self.chats_total);
                        self.chats_has_more = has_more;
                        self.chats_next_offset = next_offset;
                        self.chats_load_more_error = None;
                    }
                }
                AppEvent::ChatsPageAppendFailed { error } => {
                    self.chats_loading_more = false;
                    self.chats_load_more_error = Some(error);
                }
                AppEvent::MessagesPagination {
                    chat_id,
                    total,
                    has_more,
                    ..
                } => {
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.messages_total = total;
                        self.messages_has_more = has_more;
                    }
                }
                AppEvent::OlderMessagesLoaded {
                    chat_id,
                    messages,
                    total,
                    has_more,
                    warning,
                    ..
                } => {
                    self.older_loading = false;
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str())
                        && self.messages_chat_id.as_deref() == Some(chat_id.as_str())
                    {
                        let anchor = self.messages.first().map(|m| m.message_id.clone());
                        let mut merged = self.messages.clone();
                        let added = merge_older_messages(&mut merged, messages);
                        if added > 0 {
                            self.set_messages(&chat_id, merged);
                            self.pending_window_grow += added;
                            // Jangkar: tetap di pesan yang tadi teratas.
                            if let Some(anchor) = anchor {
                                self.scroll_to_message_id = Some(anchor);
                            }
                        }
                        self.messages_total = total.or(self.messages_total);
                        self.messages_has_more = has_more && added > 0;
                        self.older_error = warning;
                    }
                }
                AppEvent::OlderMessagesLoadFailed { chat_id, error } => {
                    self.older_loading = false;
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                        self.older_error = Some(error);
                    }
                }
                AppEvent::QrCleared => {
                    self.explicit_qr_mode = false;
                    self.qr_session = None;
                    self.qr_texture = None;
                }
                AppEvent::StatusesLoaded(list) => {
                    self.status_page_state = PageLoadState::Loaded;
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
                    let mut cmds: Vec<AppCommand> = Vec::new();
                    self.statuses = list
                        .into_iter()
                        .enumerate()
                        .map(|(i, rs)| {
                            if let Some(ref acc_id) = acc_id_opt {
                                if !rs.sender_jid.is_empty()
                                    && !self.avatar_textures.contains_key(&rs.sender_jid)
                                    && self.avatar_requested.insert(rs.sender_jid.clone())
                                {
                                    cmds.push(AppCommand::FetchAvatar {
                                        account_id: acc_id.clone(),
                                        chat_id: rs.sender_jid.clone(),
                                    });
                                }
                                if matches!(rs.msg_type.as_str(), "image" | "video" | "gif")
                                    && !self.media_textures.contains_key(&rs.id)
                                    && self
                                        .media_preview_states
                                        .entry(rs.id.clone())
                                        .or_default()
                                        .begin(false)
                                {
                                    self.media_requested.insert(rs.id.clone());
                                    cmds.push(AppCommand::FetchMedia {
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
                            let name = if wahadesk_core::is_placeholder_name(
                                &rs.sender_name,
                                &rs.sender_jid,
                            ) {
                                wahadesk_core::format_phone_from_jid(&rs.sender_jid).unwrap_or_else(
                                    || wahadesk_core::display_label_for_jid(&rs.sender_jid),
                                )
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
                    let items = std::mem::take(&mut self.statuses);
                    self.statuses = group_status_items(items);
                    for cmd in cmds {
                        self.send_cmd(cmd);
                    }
                }
                AppEvent::StatusesLoadFailed(msg) => {
                    self.status_page_state = PageLoadState::Failed(msg.clone());
                    self.banner_error = Some(msg);
                }
                AppEvent::ChatPageLoaded {
                    account_id,
                    filter,
                    chats,
                    truncated,
                } => {
                    if self.selected_account_id.is_none()
                        || self.selected_account_id.as_deref() == Some(account_id.as_str())
                    {
                        self.selected_account_id = Some(account_id.clone());
                        if self.chats_account_id.as_deref() != Some(account_id.as_str()) {
                            self.chats.clear();
                            self.chats_account_id = Some(account_id);
                        }
                        if !truncated {
                            // Hasil halaman otoritatif: chat lokal yang
                            // tidak ada di hasil sudah unarchive /
                            // leave-channel di perangkat lain.
                            let keep: HashSet<&str> =
                                chats.iter().map(|c| c.chat_id.as_str()).collect();
                            for chat in self.chats.iter_mut() {
                                if keep.contains(chat.chat_id.as_str()) {
                                    continue;
                                }
                                match filter {
                                    ChatListFilter::Archived if chat.is_archived => {
                                        chat.is_archived = false;
                                    }
                                    ChatListFilter::Channels
                                        if chat.is_channel && !chat.is_archived =>
                                    {
                                        chat.is_channel = false;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        merge_chats(&mut self.chats, chats);
                        self.hydrate_chat_flags();
                        self.last_sync_ts = Some(Local::now().timestamp());
                        match filter {
                            ChatListFilter::Archived => {
                                self.archived_page_state = PageLoadState::Loaded
                            }
                            ChatListFilter::Channels => {
                                self.channels_page_state = PageLoadState::Loaded
                            }
                            ChatListFilter::All => {}
                        }
                        if truncated {
                            self.banner_info = Some(
                                "Menampilkan 5.000 entri pertama halaman ini; sisanya belum dimuat."
                                    .into(),
                            );
                        }
                    }
                }
                AppEvent::ChatPageLoadFailed { filter, error } => {
                    match filter {
                        ChatListFilter::Archived => {
                            self.archived_page_state = PageLoadState::Failed(error.clone())
                        }
                        ChatListFilter::Channels => {
                            self.channels_page_state = PageLoadState::Failed(error.clone())
                        }
                        ChatListFilter::All => {}
                    }
                    self.banner_error = Some(error);
                }
                AppEvent::ChatFlagsChanged {
                    account_id,
                    chat_id,
                    archived,
                    pinned,
                    muted_until,
                    is_channel,
                    unread_count,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        let present = self.chats.iter().any(|c| c.chat_id == chat_id);
                        if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                            if let Some(v) = archived {
                                chat.is_archived = v;
                            }
                            if let Some(v) = pinned {
                                chat.is_pinned = v;
                            }
                            if let Some(v) = muted_until {
                                chat.muted_until = v;
                            }
                            if let Some(v) = is_channel {
                                chat.is_channel = v;
                            }
                            if let Some(v) = unread_count {
                                chat.unread_count = v;
                            }
                        }
                        sort_chats_for_list(&mut self.chats);
                        self.hydrate_chat_flags();
                        // Chat yang baru masuk subset halaman aktif tapi
                        // belum ada di memori: muat ulang halaman itu.
                        if !present {
                            if archived == Some(true)
                                && self.nav_tab == NavTab::Archived
                                && self.archived_page_state != PageLoadState::Loading
                            {
                                self.begin_tab_load(NavTab::Archived);
                            } else if is_channel == Some(true)
                                && self.nav_tab == NavTab::Channels
                                && self.channels_page_state != PageLoadState::Loading
                            {
                                self.begin_tab_load(NavTab::Channels);
                            }
                        }
                    }
                }
                AppEvent::ChatFlagsSynced { account_id } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        && matches!(self.nav_tab, NavTab::Archived | NavTab::Channels)
                    {
                        let tab = self.nav_tab;
                        self.begin_tab_load(tab);
                    }
                }
                AppEvent::StatusPageStale { account_id } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        && self.nav_tab == NavTab::Status
                        && self.status_page_state != PageLoadState::Loading
                    {
                        self.begin_tab_load(NavTab::Status);
                    }
                }
                AppEvent::ChannelPageStale { account_id, .. } => {
                    let now_ts = Local::now().timestamp();
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        && self.nav_tab == NavTab::Channels
                        && self.channels_page_state != PageLoadState::Loading
                        && now_ts - self.last_channel_reload_ts >= 10
                    {
                        self.begin_tab_load(NavTab::Channels);
                    }
                }
                AppEvent::ChatsLoaded {
                    account_id, chats, ..
                } => {
                    if self.selected_account_id.is_none()
                        || self.selected_account_id.as_deref() == Some(account_id.as_str())
                    {
                        let account_changed =
                            self.chats_account_id.as_deref() != Some(account_id.as_str());
                        self.selected_account_id = Some(account_id.clone());
                        if account_changed {
                            // Akun lain: daftar lama tidak boleh bocor;
                            // halaman aktif dimuat ulang untuk akun baru.
                            self.chats = chats;
                            self.chats_account_id = Some(account_id);
                            self.statuses.clear();
                            self.communities.clear();
                            self.calls_ui.history.clear();
                            self.archived_page_state = PageLoadState::Idle;
                            self.channels_page_state = PageLoadState::Idle;
                            self.status_page_state = PageLoadState::Idle;
                            self.communities_page_state = PageLoadState::Idle;
                            self.calls_page_state = PageLoadState::Idle;
                            if matches!(
                                self.nav_tab,
                                NavTab::Archived
                                    | NavTab::Channels
                                    | NavTab::Status
                                    | NavTab::Communities
                                    | NavTab::Calls
                            ) {
                                let tab = self.nav_tab;
                                self.begin_tab_load(tab);
                            }
                        } else {
                            // Jendela utama 200 digabung, bukan mengganti,
                            // agar arsip/channel hasil fetch halaman tidak
                            // hilang setiap refresh daftar utama.
                            merge_chats(&mut self.chats, chats);
                        }
                        self.hydrate_chat_flags();
                        self.last_sync_ts = Some(Local::now().timestamp());
                    }
                }
                AppEvent::MessagesLoaded {
                    account_id,
                    chat_id,
                    messages,
                    ..
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        let is_selected =
                            self.selected_chat_id.as_deref() == Some(chat_id.as_str());
                        let is_pending_open =
                            self.pending_open_chat_id.as_deref() == Some(chat_id.as_str());
                        // Event latar (backfill/kirim media chat lain) tidak
                        // boleh membajak chat aktif; cukup masuk cache agar
                        // klik berikutnya instan.
                        if !is_selected && !is_pending_open {
                            self.messages_cache
                                .insert(chat_id.clone(), messages.clone());
                        }
                        if is_selected || is_pending_open {
                            if is_pending_open {
                                self.pending_open_chat_id = None;
                                if !is_selected {
                                    let focused = ctx.input(|i| i.focused);
                                    self.open_chat(chat_id.clone(), focused);
                                }
                            }
                            let grew = messages.len() > self.messages.len();
                            let added = messages.len().saturating_sub(self.messages.len());
                            if self.messages_chat_id.as_deref() == Some(chat_id.as_str())
                                && self.messages.len() > messages.len()
                            {
                                let mut merged = self.messages.clone();
                                merge_older_messages(&mut merged, messages);
                                self.set_messages(&chat_id, merged);
                            } else {
                                if messages.len() >= 50 {
                                    self.messages_has_more = true;
                                }
                                self.set_messages(&chat_id, messages);
                            }
                            if self.awaiting_initial_messages {
                                self.awaiting_initial_messages = false;
                                self.scroll_to_bottom_frames = 4;
                                self.pending_new_message_count = 0;
                            } else if self.conversation_near_bottom {
                                self.scroll_to_bottom_frames = 4;
                            } else if grew {
                                self.pending_new_message_count += added;
                            }
                            if self.auto_download_media {
                                self.request_missing_media(&account_id);
                            }
                        }
                    }
                }
                AppEvent::MessagesLoadFailed {
                    account_id,
                    chat_id,
                    error,
                } => {
                    // Kegagalan muat tidak meninggalkan pesan basi:
                    // kanvas tetap kosong/skeleton + galat jujur.
                    // Bila cache sudah tampil, pertahankan + beri tahu.
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        && self.selected_chat_id.as_deref() == Some(chat_id.as_str())
                    {
                        self.awaiting_initial_messages = false;
                        if self.messages.is_empty() {
                            self.messages_load_error = Some(error.clone());
                            self.banner_error = Some(format!("Gagal memuat pesan: {error}"));
                        } else {
                            self.banner_info = Some(format!(
                                "Gagal menyegarkan pesan; menampilkan salinan tersimpan. ({error})"
                            ));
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
                            chat.last_message_from_me =
                                Some(message.direction == MessageDirection::Outbound);
                            chat.last_message_ack = Some(message.ack);
                            if self.selected_chat_id.as_deref() != Some(chat_id.as_str())
                                && message.direction == MessageDirection::Inbound
                            {
                                chat.unread_count += 1;
                                // Unread baru: banner boleh tampil lagi
                                // pada pembukaan berikutnya.
                                self.unread_banner_seen_chats.remove(&chat_id);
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
                                    last_message_from_me: Some(
                                        message.direction == MessageDirection::Outbound,
                                    ),
                                    last_message_ack: Some(message.ack),
                                    picture_ref: None,
                                    is_archived: false,
                                    is_pinned: false,
                                    is_channel: chat_id.ends_with("@newsletter"),
                                    ..Default::default()
                                },
                            );
                        }
                        self.chats.sort_by(|a, b| {
                            b.last_message_ts
                                .unwrap_or(0)
                                .cmp(&a.last_message_ts.unwrap_or(0))
                        });

                        if self.selected_chat_id.as_deref() != Some(chat_id.as_str()) {
                            // Jaga cache chat lain tetap segar (hanya bila
                            // sudah ada entri penuh; jangan buat cache
                            // parsial berisi satu pesan).
                            if let Some(cached) = self.messages_cache.get_mut(&chat_id) {
                                if let Some(existing) = cached
                                    .iter_mut()
                                    .find(|m| m.message_id == message.message_id)
                                {
                                    *existing = message.clone();
                                } else {
                                    cached.push(message.clone());
                                }
                            }
                        }
                        if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                            let media_kind = crate::ui::media_viewer::MediaKind::from_msg_type(
                                &message.msg_type,
                                &message.body,
                                message.mime_type.as_deref(),
                            );
                            let is_media = media_kind.is_visual();
                            let mid = message.message_id.clone();
                            if let Some(existing) = self
                                .messages
                                .iter_mut()
                                .find(|m| m.message_id == message.message_id)
                            {
                                *existing = message;
                            } else {
                                self.messages.push(message);
                                if self.conversation_near_bottom || self.awaiting_initial_messages {
                                    self.scroll_to_bottom_frames = 4;
                                } else {
                                    self.pending_new_message_count += 1;
                                }
                            }
                            self.cache_current_messages();
                            if is_media
                                && self.auto_download_media
                                && self.begin_media_preview(&mid, false)
                            {
                                self.send_cmd(AppCommand::FetchMedia {
                                    account_id,
                                    message_id: mid,
                                    open_after: false,
                                    thumb_only: media_kind.thumb_only_for_preview(),
                                });
                            }
                        }
                    }
                }
                AppEvent::MediaImageLoaded {
                    message_id,
                    image,
                    local_path,
                    thumb_only,
                } => {
                    let tex = ctx.load_texture(
                        format!("media_{message_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.media_textures.insert(message_id.clone(), tex);
                    self.media_requested.remove(&message_id);
                    self.media_preview_states
                        .entry(message_id.clone())
                        .or_default()
                        .mark_ready();
                    if !thumb_only {
                        if let Some(path) = local_path {
                            self.media_full_paths.insert(message_id.clone(), path);
                        }
                    }
                    // Paginasi batch thumbnail berikutnya (dulu berhenti di
                    // 12 media terbaru; sisanya tidak pernah dimuat).
                    if self.auto_download_media {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            self.request_missing_media(&acc_id);
                        }
                    }
                }
                AppEvent::MediaFailed {
                    message_id,
                    open_after,
                    error,
                    ..
                } => {
                    self.media_requested.remove(&message_id);
                    self.media_opening.remove(&message_id);
                    if open_after {
                        // Thumbnail tetap tampil; kegagalan berkas penuh
                        // ditampilkan di bubble + banner, bisa dicoba lagi.
                        self.media_open_errors
                            .insert(message_id.clone(), error.clone());
                        self.banner_error = Some(error);
                    } else {
                        self.media_preview_states
                            .entry(message_id.clone())
                            .or_default()
                            .mark_failed(error);
                        if self.auto_download_media {
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                self.request_missing_media(&acc_id);
                            }
                        }
                    }
                }
                AppEvent::MediaFileReady {
                    message_id,
                    local_path,
                } => {
                    self.media_opening.remove(&message_id);
                    self.media_open_errors.remove(&message_id);
                    self.media_full_paths
                        .insert(message_id.clone(), local_path.clone());
                    let mut caption = String::new();
                    let mut title = String::from("Media");
                    let mut kind = crate::ui::media_viewer::MediaKind::Other;
                    let mut duration_s: Option<i64> = None;
                    if let Some(m) = self
                        .messages
                        .iter_mut()
                        .find(|m| m.message_id == message_id)
                    {
                        m.media_ref = Some(local_path.clone());
                        caption = crate::ui::media_viewer::media_caption(&m.msg_type, &m.body);
                        title = m
                            .sender_name
                            .clone()
                            .unwrap_or_else(|| "Media Obrolan".into());
                        kind = crate::ui::media_viewer::MediaKind::from_msg_type(
                            &m.msg_type,
                            &m.body,
                            m.mime_type.as_deref(),
                        );
                        duration_s = m.duration_s;
                    } else if let Some(st) = self.statuses.iter().find(|s| s.id == message_id) {
                        caption = crate::ui::media_viewer::media_caption(&st.msg_type, &st.caption);
                        title = format!("Status • {}", st.name);
                        kind = crate::ui::media_viewer::MediaKind::from_msg_type(
                            &st.msg_type,
                            &st.caption,
                            None,
                        );
                    }
                    let path_buf = PathBuf::from(&local_path);
                    let resolved_kind =
                        crate::ui::media_viewer::MediaKind::from_path(&path_buf, kind);
                    if resolved_kind.is_visual() {
                        self.media_viewer
                            .open_media_kind(ctx, path_buf, title, caption, kind, duration_s);
                    } else if crate::ui::message_bubble::is_dangerous_executable_ext(&local_path) {
                        self.dangerous_file_warning = Some(local_path);
                    } else if matches!(
                        path_buf
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .as_deref(),
                        Some("ogg" | "opus" | "wav" | "mp3")
                    ) && crate::voice::play_voice_note_file(&path_buf).is_ok()
                    {
                        // Voice note OGG/Opus didecode + diputar di
                        // aplikasi (MCI), bukan aplikasi eksternal.
                        self.banner_info = Some("Memutar voice note…".into());
                    } else if let Err(e) = open::that(&local_path) {
                        self.banner_error = Some(format!(
                            "Gagal membuka file eksternal: {e}. Berkas tersimpan di {local_path}"
                        ));
                    }
                }
                AppEvent::AvatarLoaded { chat_id, image } => {
                    let tex =
                        crate::ui::avatar::load_circular_avatar_texture(ctx, &chat_id, &image);
                    self.avatar_textures.insert(chat_id, tex);
                }
                AppEvent::StickersLoaded {
                    items,
                    packs,
                    counts,
                    total,
                    append,
                    done,
                    error,
                } => {
                    let entries: Vec<StickerEntry> = items
                        .into_iter()
                        .map(|loaded| {
                            let texture = loaded.image.map(|img| {
                                ctx.load_texture(
                                    format!("stk_{}", loaded.meta.sha256),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                )
                            });
                            StickerEntry {
                                meta: loaded.meta,
                                texture,
                            }
                        })
                        .collect();
                    if append {
                        for entry in entries {
                            if let Some(existing) = self
                                .stickers
                                .iter_mut()
                                .find(|e| e.meta.sha256 == entry.meta.sha256)
                            {
                                *existing = entry;
                            } else {
                                self.stickers.push(entry);
                            }
                        }
                    } else {
                        self.stickers = entries;
                        if !packs.is_empty() || total == 0 {
                            self.sticker_packs = packs;
                        }
                    }
                    self.sticker_counts = counts;
                    self.sticker_loading = !done;
                    if let Some(note) = error {
                        self.sticker_status = Some(note);
                    } else if done {
                        let failed = self.stickers.iter().filter(|e| e.texture.is_none()).count();
                        self.sticker_status = Some(if total == 0 {
                            "Belum ada stiker tersinkron untuk akun ini.".to_string()
                        } else if failed > 0 {
                            format!(
                                "{total} stiker tersinkron, {failed} belum terunduh/terdekode (lihat placeholder; klik Segarkan untuk mencoba lagi)."
                            )
                        } else {
                            format!("{total} stiker tersinkron.")
                        });
                    }
                }
                AppEvent::StickersFailed(message) => {
                    self.sticker_loading = false;
                    self.sticker_status = Some(message);
                }
                AppEvent::StickersSyncUpdated { account_id } => {
                    if self.show_sticker_drawer
                        && self.selected_account_id.as_deref() == Some(account_id.as_str())
                    {
                        self.sticker_loading = true;
                        self.send_cmd(AppCommand::LoadStickers {
                            account_id,
                            refresh: false,
                            retry_failed: false,
                        });
                    }
                }
                AppEvent::SessionStatusUpdated { account_id, status } => {
                    if let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                        acc.status = status;
                    }
                }
                AppEvent::WsStatusChanged { instance_id, state } => {
                    let now_secs = ctx.input(|i| i.time);
                    let next_health = match &state {
                        WsConnectionState::Connected => EngineHealth::Healthy,
                        WsConnectionState::Reconnecting {
                            attempt,
                            backoff_secs,
                        } => EngineHealth::Reconnecting {
                            attempt: *attempt,
                            next_in_s: *backoff_secs as u32,
                        },
                        WsConnectionState::Disconnected => EngineHealth::Offline,
                    };
                    self.set_engine_health(next_health, now_secs);
                    self.ws_states.insert(instance_id, state);
                }
                AppEvent::SendResult { chat_id, outcome } => {
                    let pending = self.pending_sends.remove(&chat_id);
                    self.sending_in_flight = !self.pending_sends.is_empty();
                    let is_selected = self.selected_chat_id.as_deref() == Some(chat_id.as_str());
                    match outcome {
                        Ok(SendOutcome::Sent { .. }) => {
                            // Hanya kosongkan composer/draft chat asal kirim.
                            if let Some(sent) = &pending {
                                if self
                                    .drafts
                                    .get(&chat_id)
                                    .map(|d| d.trim() == sent.text.trim())
                                    .unwrap_or(false)
                                {
                                    self.drafts.remove(&chat_id);
                                }
                                if is_selected && self.composer_text.trim() == sent.text.trim() {
                                    self.composer_text.clear();
                                }
                            } else if is_selected {
                                self.composer_text.clear();
                            }
                            self.saved_reply_targets.remove(&chat_id);
                            self.ambiguous_send_warning = false;
                            self.banner_error = None;
                            if let Some((dm_chat, dm_name, is_heart)) =
                                self.pending_status_dm.take()
                            {
                                if dm_chat == chat_id {
                                    self.banner_info = Some(if is_heart {
                                        format!(
                                            "Pesan \u{2764}\u{fe0f} terkirim ke {dm_name} (bukan reaksi status)."
                                        )
                                    } else {
                                        format!("Balasan status terkirim ke {dm_name}.")
                                    });
                                } else {
                                    self.pending_status_dm = Some((dm_chat, dm_name, is_heart));
                                }
                            }
                        }
                        Ok(SendOutcome::AmbiguousTimeout) => {
                            if self
                                .pending_status_dm
                                .as_ref()
                                .map(|(c, _, _)| c == &chat_id)
                                .unwrap_or(false)
                            {
                                self.pending_status_dm = None;
                            }
                            self.ambiguous_send_warning = true;
                            if let Some(sent) = pending {
                                if let Some(rt) = sent.reply_target {
                                    if is_selected && self.reply_target.is_none() {
                                        self.reply_target = Some(rt);
                                    } else {
                                        self.saved_reply_targets.insert(chat_id, rt);
                                    }
                                }
                            }
                        }
                        Ok(SendOutcome::ReadOnly403) => {
                            if let Some(acc) = self.current_account_mut() {
                                acc.read_only = true;
                            }
                            self.banner_info = Some(
                                "Mode baca-saja (403): API key tidak memiliki scope 'send' (FR-022)."
                                    .into(),
                            );
                            if let Some(sent) = pending {
                                if let Some(rt) = sent.reply_target {
                                    if is_selected && self.reply_target.is_none() {
                                        self.reply_target = Some(rt);
                                    } else {
                                        self.saved_reply_targets.insert(chat_id, rt);
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            if self
                                .pending_status_dm
                                .as_ref()
                                .map(|(c, _, _)| c == &chat_id)
                                .unwrap_or(false)
                            {
                                self.pending_status_dm = None;
                            }
                            self.banner_error = Some(e);
                            // Teks composer/draft tidak dibuang; target balas
                            // dipulihkan untuk chat asal.
                            if let Some(sent) = pending {
                                if let Some(rt) = sent.reply_target {
                                    if is_selected && self.reply_target.is_none() {
                                        self.reply_target = Some(rt);
                                    } else {
                                        self.saved_reply_targets.insert(chat_id, rt);
                                    }
                                }
                            }
                        }
                    }
                }
                AppEvent::SearchResults { results, total } => {
                    self.search_results = results;
                    self.search_total = Some(total);
                }
                AppEvent::AccountWiped {
                    account_id,
                    guidance,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.selected_account_id = None;
                        self.selected_chat_id = None;
                        self.chats.clear();
                        self.messages_cache.clear();
                        self.clear_active_messages();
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
                    self.messages_cache.clear();
                    self.clear_active_messages();
                    self.banner_info = Some(guidance);
                    self.confirm_wipe_all = false;
                }
                AppEvent::SecurityEventsLoaded(evs) => {
                    self.security_events = evs;
                }
                AppEvent::GroupInfoLoaded(meta) => {
                    if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == meta.chat_id) {
                        if !meta.description.is_empty() {
                            chat.description = Some(meta.description.clone());
                        }
                        if meta.community_jid.is_some() {
                            chat.community_jid = meta.community_jid.clone();
                        }
                        if meta.participant_count > 0 {
                            chat.participant_count = meta.participant_count as i64;
                        }
                    }
                    self.group_info_inflight.remove(&meta.chat_id);
                    self.group_info_failed.remove(&meta.chat_id);
                    self.group_metadata.insert(meta.chat_id.clone(), meta);
                }
                AppEvent::GroupInfoFailed { chat_id } => {
                    self.group_info_inflight.remove(&chat_id);
                    self.group_info_failed.insert(chat_id);
                }
                AppEvent::MessageAck {
                    chat_id,
                    message_id,
                    ack,
                    ..
                } => {
                    let mut acked_ts: Option<i64> = None;
                    if self.selected_chat_id.as_deref() == Some(chat_id.as_str())
                        || chat_id.is_empty()
                    {
                        if let Some(m) = self
                            .messages
                            .iter_mut()
                            .find(|m| m.message_id == message_id)
                        {
                            m.ack = m.ack.max(ack);
                            acked_ts = Some(m.timestamp);
                        }
                    }
                    // Centang preview ikut ack nyata bila pesan ini
                    // memang pesan terakhir chat tersebut.
                    if !chat_id.is_empty() {
                        if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                            let is_last = acked_ts
                                .map(|ts| ts >= chat.last_message_ts.unwrap_or(0))
                                .unwrap_or(chat.last_message_from_me == Some(true));
                            if is_last {
                                chat.last_message_from_me = Some(true);
                                chat.last_message_ack =
                                    Some(chat.last_message_ack.unwrap_or(0).max(ack));
                            }
                        }
                    }
                }
                AppEvent::CommunitiesLoaded(list) => {
                    self.communities_loading = false;
                    self.communities_error = None;
                    // Aliri relasi ke daftar chat: subgrup/pengumuman yang
                    // belum punya percakapan atau di luar jendela chat tetap
                    // teridentifikasi sebagai anggota komunitasnya, dengan
                    // nama dari GroupInfo (bukan JID mentah).
                    for comm in &list {
                        let mut members: Vec<(String, String, bool)> = Vec::new();
                        if let Some(ann) = &comm.announcement_jid {
                            if comm.announcement_joined {
                                members.push((
                                    ann.clone(),
                                    comm.announcement_name.clone().unwrap_or_default(),
                                    true,
                                ));
                            }
                        }
                        for d in &comm.joined_subgroup_details {
                            members.push((d.chat_id.clone(), d.name.clone(), false));
                        }
                        if comm.joined_subgroup_details.is_empty() {
                            for jid in &comm.joined_subgroups {
                                members.push((jid.clone(), String::new(), false));
                            }
                        }
                        for (chat_id, name, is_ann) in members {
                            if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id)
                            {
                                chat.community_jid = Some(comm.jid.clone());
                                if !comm.name.trim().is_empty() {
                                    chat.community_name = Some(comm.name.clone());
                                }
                                chat.is_announcement = is_ann;
                                if !name.trim().is_empty()
                                    && (chat.name.trim().is_empty() || chat.name == chat.chat_id)
                                {
                                    chat.name = name;
                                }
                            } else if !name.trim().is_empty() {
                                self.chats.push(Chat {
                                    account_id: self
                                        .selected_account_id
                                        .clone()
                                        .unwrap_or_default(),
                                    chat_id,
                                    name,
                                    community_jid: Some(comm.jid.clone()),
                                    community_name: if comm.name.trim().is_empty() {
                                        None
                                    } else {
                                        Some(comm.name.clone())
                                    },
                                    is_announcement: is_ann,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                    self.communities = list;
                    self.communities_page_state = PageLoadState::Loaded;
                }
                AppEvent::CommunitiesFailed { error } => {
                    self.communities_loading = false;
                    self.communities_page_state = PageLoadState::Failed(error.clone());
                    self.communities_error = Some(error);
                }
                AppEvent::LabelsLoaded {
                    labels,
                    chat_labels,
                } => {
                    self.labels = labels;
                    self.chat_labels = chat_labels
                        .into_iter()
                        .map(|(cid, names)| (cid, names.into_iter().collect()))
                        .collect();
                }
                AppEvent::MediaHubLoaded {
                    scope_chat_id,
                    tab,
                    items,
                    append,
                } => {
                    // Respons tab/scope lama tidak boleh menimpa
                    // tab/scope yang sedang aktif.
                    if tab != crate::ui::media_hub::tab_to_kind(self.media_hub_tab)
                        || scope_chat_id != self.media_hub_scope_chat_id
                    {
                        continue;
                    }
                    if append {
                        self.media_hub_items.extend(items);
                    } else {
                        self.media_hub_items = items;
                    }
                }
                AppEvent::SettingLoaded { key, value } => {
                    if key == "local_pin_hash" {
                        self.local_pin_hash = value;
                        if self.app_lock_enabled && self.local_pin_hash.is_some() {
                            self.app_locked = true;
                        }
                    } else if key == "keep_archived" {
                        if let Some(v) = value {
                            self.keep_archived = v != "0" && v != "false";
                        }
                    } else if key == "chat_theme" {
                        if let Some(idx) = value.as_deref().and_then(chat_theme_idx_from_setting) {
                            self.chat_theme_idx = idx;
                        }
                    } else if key == "ws_auth_mode" {
                        self.ws_auth_mode = match value.as_deref() {
                            Some("query") => WsAuthMode::QueryParam,
                            _ => WsAuthMode::Header,
                        };
                    } else if matches!(
                        key.as_str(),
                        "show_assistant_rail_icon"
                            | "auto_download_media"
                            | "stay_logged_in"
                            | "desktop_notifications"
                            | "hide_notif_preview"
                            | "calls_audio"
                            | "calls_video"
                            | "calls_group"
                            | "assistant_enabled"
                            | "assistant_provider_enabled"
                            | "assistant_mcp_server"
                    ) {
                        if let Some(v) = value.as_deref() {
                            let on = v == "1" || v == "true";
                            self.apply_bool_setting(&key, on);
                        }
                    } else if key == "motion_preference" {
                        if let Some(p) = value
                            .as_deref()
                            .and_then(crate::ui::responsive::MotionPreference::from_setting)
                        {
                            self.motion_preference = p;
                            crate::ui::responsive::set_motion_preference(p);
                        }
                    } else if key == "ui_zoom" {
                        if let Some(z) = value.as_deref().and_then(|v| v.parse::<f32>().ok()) {
                            self.ui_zoom = crate::ui::responsive::clamp_zoom(z);
                        }
                    } else if key == "app_lock_enabled" {
                        let enabled = matches!(value.as_deref(), Some("1") | Some("true"));
                        self.app_lock_enabled = enabled;
                        if enabled && self.local_pin_hash.is_some() {
                            self.app_locked = true;
                        }
                    }
                }
                AppEvent::AssistantProviderTested(msg) => {
                    self.assistant_ui.provider_test_status = Some(msg);
                }
                AppEvent::AssistantProviderLoaded {
                    config,
                    has_saved_key,
                } => {
                    self.assistant_ui.provider_has_saved_key = has_saved_key;
                    match config {
                        Some(cfg) => {
                            // Konfigurasi tersimpan adalah sumber kebenaran
                            // untuk label sumber dan kelayakan provider.
                            self.assistant_ui.provider_consent_accepted =
                                cfg.consented_at.is_some();
                            self.assistant_ui.provider_cfg = cfg;
                            self.assistant_ui.provider_config_saved = true;
                        }
                        None => {
                            self.assistant_ui.provider_config_saved = false;
                        }
                    }
                }
                AppEvent::AssistantSummaryReady {
                    session_id,
                    outcome,
                } => {
                    self.handle_assistant_summary_outcome(session_id, outcome);
                }
                AppEvent::AssistantAuditLoaded(rows) => {
                    self.assistant_ui.audit_log = rows;
                }
                AppEvent::CallsLoaded(rows) => {
                    self.calls_ui.history = rows;
                    self.calls_page_state = PageLoadState::Loaded;
                }
                AppEvent::CallsLoadFailed(msg) => {
                    self.calls_page_state = PageLoadState::Failed(msg.clone());
                    self.banner_error = Some(msg);
                }
                AppEvent::PresenceUpdated {
                    chat_id, presences, ..
                } => {
                    let entry = self.presences.entry(chat_id).or_default();
                    for p in presences {
                        if let Some(existing) =
                            entry.iter_mut().find(|e| e.participant == p.participant)
                        {
                            *existing = p;
                        } else {
                            entry.push(p);
                        }
                    }
                }
                AppEvent::MessageReaction {
                    chat_id,
                    message_id,
                    emoji,
                    ..
                } => {
                    if let Some(m) = self
                        .messages
                        .iter_mut()
                        .find(|m| m.message_id == message_id)
                    {
                        m.reaction = emoji.clone();
                    }
                    if let Some(cached) = self.messages_cache.get_mut(&chat_id) {
                        if let Some(m) = cached.iter_mut().find(|m| m.message_id == message_id) {
                            m.reaction = emoji;
                        }
                    }
                }
                AppEvent::CapabilitiesLoaded { capabilities, .. } => {
                    self.engine_capabilities = capabilities;
                }
                AppEvent::NotificationStatus(status) => {
                    if let Some(err) = &status {
                        self.banner_error = Some(format!(
                            "Notifikasi desktop gagal: {err} Periksa Pengaturan > Notifications."
                        ));
                    }
                    self.notif_status = status;
                }
                AppEvent::BlockedContactsLoaded { contacts, .. } => {
                    self.blocked_contacts = contacts;
                    if let Some(dlg) = &mut self.create_dialog {
                        dlg.busy = false;
                    }
                }
                AppEvent::ContactBlockChanged { chat_id, blocked } => {
                    if blocked {
                        if !self.blocked_contacts.iter().any(|c| c.jid == chat_id) {
                            self.blocked_contacts.push(wahadesk_core::BlockedContact {
                                jid: chat_id,
                                blocked: true,
                                ..Default::default()
                            });
                        }
                    } else {
                        self.blocked_contacts.retain(|c| c.jid != chat_id);
                    }
                }
                AppEvent::GroupCreated { account_id, meta, kind } => {
                    let warning = meta.warning.clone();
                    let failed = meta.failed_participants.clone();
                    let chat_id = meta.chat_id.clone();
                    let name = meta.name.clone();
                    if !self.chats.iter().any(|c| c.chat_id == chat_id) {
                        self.chats.push(Chat {
                            account_id: account_id.clone(),
                            chat_id: chat_id.clone(),
                            name: name.clone(),
                            unread_count: 0,
                            last_message_ts: None,
                            last_message_preview: None,
                            picture_ref: None,
                            is_archived: false,
                            is_pinned: false,
                            is_channel: false,
                            is_favorite: false,
                            muted_until: None,
                            is_locked: false,
                            community_jid: meta.community_jid.clone(),
                            community_name: meta.community_name.clone(),
                            is_announcement: meta.is_announcement,
                            description: Some(meta.description.clone()),
                            participant_count: meta.participant_count as i64,
                            phone: None,
                            lid: None,
                            last_message_from_me: None,
                            last_message_ack: None,
                        });
                    }
                    self.group_metadata.insert(chat_id.clone(), meta);
                    self.create_dialog = None;
                    self.selected_chat_id = Some(chat_id);
                    self.banner_info = Some(match kind.as_str() {
                        "community" => format!("Komunitas {name} dibuat."),
                        "join" => format!("Anda bergabung ke grup {name}."),
                        _ => format!("Grup {name} dibuat."),
                    });
                    if let Some(w) = warning {
                        self.banner_info = Some(w);
                    }
                    if !failed.is_empty() {
                        self.banner_info = Some(format!(
                            "Sebagian anggota gagal ditambahkan: {}",
                            failed.join(", ")
                        ));
                    }
                    if kind == "community" {
                        self.send_cmd(AppCommand::LoadCommunities { account_id });
                    }
                }
                AppEvent::ChannelCreated { account_id, channel } => {
                    if !self.chats.iter().any(|c| c.chat_id == channel.chat_id) {
                        self.chats.push(Chat {
                            account_id,
                            chat_id: channel.chat_id.clone(),
                            name: channel.name.clone(),
                            unread_count: 0,
                            last_message_ts: None,
                            last_message_preview: None,
                            picture_ref: None,
                            is_archived: false,
                            is_pinned: false,
                            is_channel: true,
                            is_favorite: false,
                            muted_until: None,
                            is_locked: false,
                            community_jid: None,
                            community_name: None,
                            is_announcement: false,
                            description: Some(channel.description.clone()),
                            participant_count: channel.subscriber_count,
                            phone: None,
                            lid: None,
                            last_message_from_me: None,
                            last_message_ack: None,
                        });
                    }
                    self.create_dialog = None;
                    self.selected_chat_id = Some(channel.chat_id.clone());
                    self.banner_info = Some(format!("Saluran {} dibuat.", channel.name));
                }
                AppEvent::GroupInvitePreview { meta } => {
                    if let Some(dlg) = &mut self.create_dialog {
                        dlg.busy = false;
                        dlg.error = None;
                        dlg.preview = Some(meta);
                    }
                }
                AppEvent::CreateFailed { error } => {
                    if let Some(dlg) = &mut self.create_dialog {
                        dlg.busy = false;
                        dlg.error = Some(error);
                    } else {
                        self.banner_error = Some(error);
                    }
                }
                AppEvent::GroupInviteLinkLoaded { group_jid, link } => {
                    self.group_invite_link = Some((group_jid, link));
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

    /// Mulai permintaan pratinjau bila state mengizinkan. Auto-fetch tidak
    /// mengulang kegagalan; coba-lagi manual boleh.
    pub(crate) fn begin_media_preview(&mut self, message_id: &str, manual: bool) -> bool {
        if self.media_textures.contains_key(message_id) {
            self.media_preview_states
                .entry(message_id.to_string())
                .or_default()
                .mark_ready();
            return false;
        }
        let state = self
            .media_preview_states
            .entry(message_id.to_string())
            .or_default();
        if state.begin(manual) {
            self.media_requested.insert(message_id.to_string());
            true
        } else {
            false
        }
    }

    pub(crate) fn media_preview_state(
        &self,
        message_id: &str,
    ) -> crate::ui::media_viewer::MediaPreviewState {
        if self.media_textures.contains_key(message_id) {
            return crate::ui::media_viewer::MediaPreviewState::Ready;
        }
        self.media_preview_states
            .get(message_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn request_missing_media(&mut self, account_id: &str) {
        // Batch 12 thumbnail terbaru; batch berikutnya diminta saat batch
        // ini selesai/gagal (lihat MediaImageLoaded/MediaFailed), jadi
        // media lama ikut termuat tanpa membanjiri engine sekaligus.
        let mut requested_this_batch = 0usize;
        let mut cmds: Vec<AppCommand> = Vec::new();
        let candidates: Vec<(String, crate::ui::media_viewer::MediaKind)> = self
            .messages
            .iter()
            .rev()
            .filter_map(|m| {
                let kind = crate::ui::media_viewer::MediaKind::from_msg_type(
                    &m.msg_type,
                    &m.body,
                    m.mime_type.as_deref(),
                );
                kind.is_visual().then(|| (m.message_id.clone(), kind))
            })
            .collect();
        for (message_id, kind) in candidates {
            if requested_this_batch >= 12 {
                break;
            }
            if self.begin_media_preview(&message_id, false) {
                requested_this_batch += 1;
                cmds.push(AppCommand::FetchMedia {
                    account_id: account_id.to_string(),
                    message_id,
                    open_after: false,
                    // Foto/video/GIF: JPEGThumbnail tertanam dulu, bukan
                    // berkas penuh. Stiker: berkas WebP kecilnya langsung.
                    thumb_only: kind.thumb_only_for_preview(),
                });
            }
        }
        for cmd in cmds {
            self.send_cmd(cmd);
        }
    }

    /// Subtitle presence dari data nyata saja. `None` = tidak ada data,
    /// pemanggil memakai subtitle faktual (nomor/anggota grup).
    /// Mengembalikan (teks, sedang_mengetik).
    pub(crate) fn presence_subtitle(
        &self,
        chat_id: &str,
        is_group: bool,
        now_ts: i64,
    ) -> Option<(String, bool)> {
        let list = self.presences.get(chat_id)?;
        // Mengetik/merekam segar menang; basi (>12 dtk) hilang sendiri.
        for p in list {
            if p.is_typing_fresh(now_ts) {
                let verb = if p.kind == PresenceKind::Recording {
                    "merekam audio"
                } else {
                    "mengetik"
                };
                if is_group {
                    let name = self
                        .group_metadata
                        .get(chat_id)
                        .and_then(|meta| {
                            meta.members.iter().find(|m| {
                                m.jid == p.participant
                                    || (!m.phone.is_empty() && p.participant.starts_with(&m.phone))
                            })
                        })
                        .map(|m| {
                            if m.name.trim().is_empty() {
                                m.phone.clone()
                            } else {
                                m.name.clone()
                            }
                        })
                        .filter(|n| !n.trim().is_empty());
                    return Some(match name {
                        Some(n) => (format!("{n} {verb}\u{2026}"), true),
                        None => (format!("{verb}\u{2026}"), true),
                    });
                }
                return Some((format!("{verb}\u{2026}"), true));
            }
        }
        if is_group {
            return None;
        }
        // Chat langsung: online, atau terakhir dilihat bila dilaporkan.
        for p in list {
            if p.kind == PresenceKind::Online {
                return Some(("online".to_string(), false));
            }
        }
        for p in list {
            if let Some(ts) = p.last_seen_ts.filter(|t| *t > 0) {
                if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
                    let today = Local::now().date_naive();
                    let label = if dt.date_naive() == today {
                        format!("terakhir dilihat hari ini pukul {}", dt.format("%H.%M"))
                    } else if dt.date_naive() == today.pred_opt().unwrap_or(today) {
                        format!("terakhir dilihat kemarin pukul {}", dt.format("%H.%M"))
                    } else {
                        format!("terakhir dilihat {}", dt.format("%d/%m/%Y pukul %H.%M"))
                    };
                    return Some((label, false));
                }
            }
        }
        None
    }

    pub(crate) fn current_account(&self) -> Option<&Account> {
        let id = self.selected_account_id.as_deref()?;
        self.accounts.iter().find(|a| a.id == id)
    }

    pub(crate) fn current_account_mut(&mut self) -> Option<&mut Account> {
        let id = self.selected_account_id.clone()?;
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    pub(crate) fn current_chat(&self) -> Option<&Chat> {
        let id = self.selected_chat_id.as_deref()?;
        self.chats.iter().find(|c| c.chat_id == id)
    }

    pub(crate) fn trigger_send(&mut self) {
        let Some(chat_id) = self.selected_chat_id.clone() else {
            return;
        };
        if self.is_sending_in_chat(&chat_id) || self.composer_text.trim().is_empty() {
            return;
        }
        if self.chat_is_read_only(&chat_id) {
            self.banner_info = Some("Obrolan ini baca-saja; pesan tidak dapat dikirim.".into());
            return;
        }
        let Some(account_id) = self.selected_account_id.clone() else {
            return;
        };
        self.ambiguous_send_warning = false;
        let reply_to = self.reply_target.take();
        let text = self.composer_text.trim().to_string();
        self.pending_sends.insert(
            chat_id.clone(),
            PendingSend {
                text: text.clone(),
                reply_target: reply_to.clone(),
            },
        );
        self.sending_in_flight = true;
        self.scroll_to_bottom_frames = 4;
        self.conversation_near_bottom = true;
        self.pending_new_message_count = 0;
        self.send_cmd(AppCommand::SendMessage {
            account_id,
            chat_id,
            text,
            reply_to,
        });
    }

    /// Aksi "Kirim pesan" ke seseorang (anggota grup/kontak/info): buka DM
    /// orang yang benar, buat chat bila belum ada. Alamat wajib JID pengguna
    /// (PN/LID); nama tampilan tidak pernah dijadikan alamat.
    pub(crate) fn open_or_start_dm(&mut self, jid: &str, display_name: &str) -> bool {
        let Some(cid) = canonical_user_jid(jid) else {
            self.banner_info =
                Some("Tidak bisa membuka chat: identitas kontak belum tersedia.".into());
            return false;
        };
        self.nav_tab = NavTab::Chats;
        self.right_drawer = RightDrawerMode::None;
        if self.chats.iter().any(|c| c.chat_id == cid) {
            if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                self.open_chat(cid, false);
            }
            self.focus_composer = true;
            return true;
        }
        let Some(account_id) = self.selected_account_id.clone() else {
            return false;
        };
        let name = display_name.trim();
        let chat_name = if name.is_empty() || name.contains('@') {
            cid.clone()
        } else {
            name.to_string()
        };
        self.chats.insert(
            0,
            Chat {
                account_id: account_id.clone(),
                chat_id: cid.clone(),
                name: chat_name.clone(),
                unread_count: 0,
                last_message_ts: Some(Local::now().timestamp()),
                ..Default::default()
            },
        );
        self.open_chat(cid.clone(), false);
        self.send_cmd(AppCommand::StartNewChat {
            account_id,
            phone_or_jid: cid,
            display_name: Some(chat_name),
        });
        self.focus_composer = true;
        true
    }

    /// F6-07: Executes every real ChatMenuAction (tested directly in Gerbang F6 unit tests).
    /// Aksi bekerja pada `chat_options_target` (menu chevron/klik-kanan di
    /// daftar) atau chat terpilih (menu header); membuka menu tidak membuka
    /// chat. Chat terkunci yang belum dibuka PIN-nya tidak bisa dibuka
    /// kuncinya/diintip lewat menu ini.
    pub(crate) fn apply_chat_menu_action(&mut self, action: crate::ui::overlays::ChatMenuAction) {
        use crate::ui::overlays::ChatMenuAction;
        let target_id = self
            .chat_options_target
            .clone()
            .or_else(|| self.selected_chat_id.clone());
        let locked_behind = target_id
            .as_deref()
            .map(|id| self.chat_locked_behind_pin(id))
            .unwrap_or(false);
        // Aksi yang membuka isi/info chat terlarang sebelum PIN dibuka.
        let exposes_content = matches!(
            action,
            ChatMenuAction::OpenGroupInfo
                | ChatMenuAction::OpenSearch
                | ChatMenuAction::OpenMediaHub
                | ChatMenuAction::EnterSelectMessages
                | ChatMenuAction::OpenChangePin
                | ChatMenuAction::AskAssistantAboutChat
                | ChatMenuAction::RequestClearChat
                | ChatMenuAction::RequestLeaveGroup
        );
        if locked_behind && exposes_content {
            self.banner_info =
                Some("Obrolan terkunci. Buka obrolan dan masukkan PIN terlebih dahulu.".into());
            return;
        }
        match action {
            ChatMenuAction::SendMessage => {
                // Klik kanan/chevron: buka chat sasaran menu (bukan chat yang
                // kebetulan terpilih) dan fokus ke composer. Chat terkunci
                // terbuka ke gerbang PIN, isi tetap terlindungi.
                if let Some(cid) = target_id {
                    self.nav_tab = NavTab::Chats;
                    self.right_drawer = RightDrawerMode::None;
                    if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                        self.open_chat(cid, false);
                    }
                    self.focus_composer = true;
                }
            }
            ChatMenuAction::OpenGroupInfo => {
                if let Some(cid) = target_id {
                    if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                        self.open_chat(cid, false);
                    }
                }
                self.right_drawer = RightDrawerMode::GroupInfo;
            }
            ChatMenuAction::OpenSearch => {
                if let Some(cid) = target_id {
                    if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                        self.open_chat(cid, false);
                    }
                }
                self.right_drawer = RightDrawerMode::SearchMessages;
                self.focus_drawer_search = true;
            }
            ChatMenuAction::OpenMediaHub => {
                self.open_media_hub(target_id, MediaHubTab::Media);
            }
            ChatMenuAction::EnterSelectMessages => {
                if let Some(cid) = target_id {
                    if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                        self.open_chat(cid, false);
                    }
                }
                self.selection_mode = true;
                self.selected_message_ids.clear();
            }
            ChatMenuAction::MuteFor(muted_until) => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.muted_until = muted_until;
                    }
                    if muted_until.is_some() {
                        self.muted_chats.insert(cid.clone());
                    } else {
                        self.muted_chats.remove(&cid);
                    }
                    // Banner dari hasil sync worker (atau demo), bukan optimistis.
                    self.send_cmd(AppCommand::SetChatMuted {
                        account_id: acc_id,
                        chat_id: cid,
                        muted_until,
                    });
                }
            }
            ChatMenuAction::ToggleLockChat => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    let currently_locked = self
                        .chats
                        .iter()
                        .find(|c| c.chat_id == cid)
                        .map(|c| c.is_locked)
                        .unwrap_or(false);
                    if currently_locked && locked_behind {
                        // Membuka kunci wajib lewat gerbang PIN di
                        // percakapan, bukan dari menu daftar.
                        self.open_chat(cid, false);
                        self.banner_info =
                            Some("Masukkan PIN untuk membuka kunci obrolan ini.".into());
                    } else if !currently_locked && self.local_pin_hash.is_none() {
                        self.pin_dialog.pending_lock_chat_id = Some(cid);
                        self.pin_dialog.open = true;
                    } else {
                        let next_locked = !currently_locked;
                        if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                            c.is_locked = next_locked;
                        }
                        if next_locked {
                            self.unlocked_chats.remove(&cid);
                        }
                        self.send_cmd(AppCommand::SetChatLocked {
                            account_id: acc_id,
                            chat_id: cid,
                            locked: next_locked,
                        });
                        let scope_note = if self.engine_capabilities.appstate_sync {
                            ""
                        } else {
                            " (hanya di komputer ini)"
                        };
                        self.banner_info = Some(if next_locked {
                            format!("Obrolan dikunci{scope_note}.")
                        } else {
                            "Kunci obrolan dinonaktifkan.".into()
                        });
                    }
                }
            }
            ChatMenuAction::OpenChangePin => {
                self.pin_dialog.open = true;
            }
            ChatMenuAction::CycleChatTheme => {
                self.chat_theme_idx = (self.chat_theme_idx + 1) % CHAT_THEME_NAMES.len();
                let theme_name = CHAT_THEME_NAMES[self.chat_theme_idx];
                self.send_cmd(AppCommand::SaveSetting {
                    key: "chat_theme".into(),
                    value: theme_name.into(),
                });
                self.banner_info = Some(format!("Tema obrolan diubah ke {theme_name}."));
            }
            ChatMenuAction::ToggleFavorite => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    // Keputusan dari data chat (DB) ATAU set lokal, agar
                    // toggle pertama setelah restart tidak salah arah.
                    let currently_fav = self.favorite_chats.contains(&cid)
                        || self.chats.iter().any(|c| c.chat_id == cid && c.is_favorite);
                    let next_fav = !currently_fav;
                    if next_fav {
                        self.favorite_chats.insert(cid.clone());
                    } else {
                        self.favorite_chats.remove(&cid);
                    }
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.is_favorite = next_fav;
                    }
                    self.send_cmd(AppCommand::SetChatFavorite {
                        account_id: acc_id,
                        chat_id: cid,
                        favorite: next_fav,
                    });
                }
            }
            ChatMenuAction::ToggleArchive => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    let next_archived = !self
                        .chats
                        .iter()
                        .find(|c| c.chat_id == cid)
                        .map(|c| c.is_archived)
                        .unwrap_or(false);
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.is_archived = next_archived;
                    }
                    // Banner dari hasil sync worker (atau demo).
                    self.send_cmd(AppCommand::SetChatArchived {
                        account_id: acc_id,
                        chat_id: cid,
                        archived: next_archived,
                    });
                }
            }
            ChatMenuAction::TogglePinned => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    let next_pinned = !self
                        .chats
                        .iter()
                        .find(|c| c.chat_id == cid)
                        .map(|c| c.is_pinned)
                        .unwrap_or(false);
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                        c.is_pinned = next_pinned;
                    }
                    // Banner dari hasil sync worker (atau demo).
                    self.send_cmd(AppCommand::SetChatPinned {
                        account_id: acc_id,
                        chat_id: cid,
                        pinned: next_pinned,
                    });
                }
            }
            ChatMenuAction::ToggleChatLabel(label_id) => {
                if let (Some(acc_id), Some(cid)) = (self.selected_account_id.clone(), target_id) {
                    self.send_cmd(AppCommand::ToggleChatLabel {
                        account_id: acc_id,
                        chat_id: cid,
                        label_id,
                    });
                }
            }
            ChatMenuAction::AskAssistantAboutChat => {
                self.request_chat_summary(target_id.clone());
            }
            ChatMenuAction::CloseChat => {
                // Hanya menutup bila sasaran memang chat yang sedang terbuka.
                if target_id.is_some() && target_id == self.selected_chat_id {
                    let cid = target_id.clone().unwrap_or_default();
                    if self.composer_text.trim().is_empty() {
                        self.drafts.remove(&cid);
                    } else {
                        self.drafts.insert(cid.clone(), self.composer_text.clone());
                    }
                    if let Some(rt) = self.reply_target.take() {
                        self.saved_reply_targets.insert(cid, rt);
                    }
                    self.cache_current_messages();
                    self.selected_chat_id = None;
                    self.clear_active_messages();
                    self.chat_initial_unread = 0;
                    self.right_drawer = RightDrawerMode::None;
                    self.selection_mode = false;
                    self.selected_message_ids.clear();
                    self.show_attach_menu = false;
                    self.show_emoji_picker = false;
                    self.show_sticker_drawer = false;
                    self.highlighted_message_id = None;
                    self.scroll_to_message_id = None;
                    self.pending_new_message_count = 0;
                }
            }
            ChatMenuAction::RequestClearChat => {
                self.confirm_clear_chat_id = target_id;
            }
            ChatMenuAction::RequestLeaveGroup => {
                // Saluran @newsletter tidak bisa "keluar dari grup".
                if let Some(cid) = target_id {
                    if cid.ends_with("@g.us") {
                        self.confirm_leave_group_id = Some(cid);
                    }
                }
            }
            ChatMenuAction::None => {}
        }
    }

    fn render_status_tab(&mut self, ctx: &egui::Context) {
        let my_name = self
            .current_account()
            .and_then(|a| a.display_name.clone())
            .unwrap_or_else(|| "Anda".to_string());

        egui::SidePanel::left("figcraft_status_sidebar")
            .resizable(false)
            .exact_width(crate::ui::responsive::sidebar_width(ctx))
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
                match crate::ui::status_view::render_status_sidebar(
                    ui,
                    &self.statuses,
                    &self.avatar_textures,
                    &my_name,
                    self.my_last_status_time.as_deref(),
                    &self.status_page_state.clone(),
                ) {
                    crate::ui::status_view::StatusSidebarAction::OpenStatus(idx) => {
                        self.active_status_idx = Some(idx);
                        self.status_viewer_ui.elapsed_s = 0.0;
                        self.status_viewer_ui.paused = false;
                        self.status_viewer_ui.muted = false;
                        self.status_viewer_ui.last_idx = None;
                        self.status_reply_draft.clear();
                        let mut fetch_cmd = None;
                        let status_target = self.statuses.get(idx).and_then(|st| {
                            matches!(st.msg_type.as_str(), "image" | "video" | "gif")
                                .then(|| st.id.clone())
                        });
                        if let (Some(acc_id), Some(status_id)) =
                            (self.selected_account_id.clone(), status_target)
                        {
                            // Thumbnail untuk tekstur status; membuka status
                            // adalah coba-lagi manual bila sebelumnya gagal.
                            if self.begin_media_preview(&status_id, true) {
                                fetch_cmd = Some(AppCommand::FetchMedia {
                                    account_id: acc_id,
                                    message_id: status_id,
                                    open_after: false,
                                    thumb_only: true,
                                });
                            }
                        }
                        if let Some(cmd) = fetch_cmd {
                            self.send_cmd(cmd);
                        }
                    }
                    crate::ui::status_view::StatusSidebarAction::OpenTextComposer => {
                        self.status_viewer_ui.text_composer_open = true;
                    }
                    crate::ui::status_view::StatusSidebarAction::OpenMediaComposer => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Foto & Video", &["png", "jpg", "jpeg", "webp", "mp4"])
                            .pick_file()
                        {
                            self.status_viewer_ui.media_composer_path = Some(path);
                        }
                    }
                    crate::ui::status_view::StatusSidebarAction::Refresh => {
                        self.begin_tab_load(NavTab::Status);
                    }
                    crate::ui::status_view::StatusSidebarAction::None => {}
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(
                ctx,
                |ui| match crate::ui::status_view::render_status_empty_panel(ui) {
                    crate::ui::status_view::StatusEmptyAction::OpenTextComposer => {
                        self.status_viewer_ui.text_composer_open = true;
                    }
                    crate::ui::status_view::StatusEmptyAction::OpenMediaComposer => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Foto & Video", &["png", "jpg", "jpeg", "webp", "mp4"])
                            .pick_file()
                        {
                            self.status_viewer_ui.media_composer_path = Some(path);
                        }
                    }
                    crate::ui::status_view::StatusEmptyAction::None => {}
                },
            );

        // F6-02: Status Teks composer modal (pick background color + post)
        if self.status_viewer_ui.text_composer_open {
            let mut post_payload = None;
            egui::Window::new("Buat Status Teks")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(400.0);
                    let (bg_hex, bg_col) = crate::ui::status_view::STATUS_BG_PRESETS[self
                        .status_viewer_ui
                        .text_bg_idx
                        % crate::ui::status_view::STATUS_BG_PRESETS.len()];
                    egui::Frame::new()
                        .fill(bg_col)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(16))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.status_viewer_ui.text_draft)
                                    .frame(false)
                                    .desired_rows(4)
                                    .desired_width(360.0)
                                    .hint_text("Ketik pembaruan status Anda..."),
                            );
                        });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(theme::rich_regular(
                            "Warna latar:",
                            12.0,
                            theme::TEXT_SECONDARY,
                        ));
                        for (i, (_, c)) in
                            crate::ui::status_view::STATUS_BG_PRESETS.iter().enumerate()
                        {
                            let (r, resp) = ui
                                .allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                            ui.painter().circle_filled(r.center(), 9.0, *c);
                            if self.status_viewer_ui.text_bg_idx == i {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    11.0,
                                    egui::Stroke::new(2.0_f32, theme::TEXT_BRIGHT),
                                );
                            }
                            if resp.clicked() {
                                self.status_viewer_ui.text_bg_idx = i;
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            self.status_viewer_ui.text_composer_open = false;
                            self.status_viewer_ui.text_draft.clear();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_send = !self.status_viewer_ui.text_draft.trim().is_empty();
                            if ui
                                .add_enabled(can_send, egui::Button::new("Bagikan Status"))
                                .clicked()
                            {
                                post_payload = Some(wahadesk_core::StatusPostPayload::Text {
                                    text: self.status_viewer_ui.text_draft.trim().to_string(),
                                    background_hex: bg_hex.to_string(),
                                });
                            }
                        });
                    });
                });
            if let Some(payload) = post_payload {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::PostStatus {
                        account_id: acc_id,
                        payload,
                    });
                    self.status_viewer_ui.text_draft.clear();
                    self.status_viewer_ui.text_composer_open = false;
                } else {
                    self.banner_error =
                        Some("Tidak ada akun terpilih; draf status teks tetap disimpan.".into());
                }
            }
        }

        // F6-02: Foto/Video Status composer modal (preview path + caption + post)
        if let Some(path) = self.status_viewer_ui.media_composer_path.clone() {
            let mut send_media = false;
            let mut cancel_media = false;
            egui::Window::new("Bagikan Status Foto / Video")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(400.0);
                    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("media");
                    ui.label(theme::rich_semibold(
                        format!("Berkas: {fname}"),
                        13.5,
                        theme::TEXT_BRIGHT,
                    ));
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.status_viewer_ui.media_caption)
                            .hint_text("Tambahkan keterangan (opsional)...")
                            .desired_width(360.0),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            cancel_media = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Bagikan").clicked() {
                                send_media = true;
                            }
                        });
                    });
                });
            if cancel_media {
                self.status_viewer_ui.media_composer_path = None;
                self.status_viewer_ui.media_caption.clear();
            } else if send_media {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    let caption = std::mem::take(&mut self.status_viewer_ui.media_caption);
                    self.status_viewer_ui.media_composer_path = None;
                    self.send_cmd(AppCommand::PostStatusMediaFile {
                        account_id: acc_id,
                        path,
                        caption,
                    });
                } else {
                    self.banner_error = Some(
                        "Tidak ada akun terpilih; berkas dan keterangan status tetap disimpan."
                            .into(),
                    );
                }
            }
        }
    }

    pub(crate) fn handle_assistant_settings_action(
        &mut self,
        ctx: &egui::Context,
        action: crate::ui::assistant::settings::AssistantSettingsAction,
    ) {
        use crate::ui::assistant::settings::AssistantSettingsAction;
        match action {
            AssistantSettingsAction::ToggleAssistantEnabled(on) => {
                self.feature_flags.assistant = on;
                self.save_bool_setting("assistant_enabled", on);
                self.assistant_ui.policy.assistant_enabled = on;
                if on {
                    self.assistant_ui.policy.kill_switch_active = false;
                }
                self.banner_info = Some(if on {
                    if self.assistant_ui.provider_usable() {
                        "Asisten eksperimental diaktifkan (ringkasan lewat provider AI terkonfigurasi, dengan konfirmasi privasi sekali per sesi).".into()
                    } else {
                        "Asisten lokal eksperimental diaktifkan (ringkasan lokal; provider AI nonaktif/belum terkonfigurasi).".into()
                    }
                } else {
                    "Asisten AI dinonaktifkan.".into()
                });
            }
            AssistantSettingsAction::ToggleProviderEnabled(on) => {
                self.assistant_ui.provider_enabled = on;
                self.save_bool_setting("assistant_provider_enabled", on);
                self.banner_info = Some(if on {
                    "Provider AI diaktifkan untuk ringkasan chat.".into()
                } else {
                    "Provider AI dinonaktifkan; ringkasan kembali lokal.".into()
                });
            }
            AssistantSettingsAction::ClearProviderApiKey => {
                self.assistant_ui.provider_api_key_draft.clear();
                self.send_cmd(AppCommand::ClearAssistantProviderApiKey {
                    secret_ref: self.assistant_ui.provider_cfg.secret_ref.clone(),
                });
            }
            AssistantSettingsAction::SaveProviderConfig => {
                let key_opt = if self.assistant_ui.provider_api_key_draft.trim().is_empty() {
                    None
                } else {
                    Some(std::mem::take(
                        &mut self.assistant_ui.provider_api_key_draft,
                    ))
                };
                self.assistant_ui.provider_cfg.consented_at = Some(Local::now().timestamp());
                self.send_cmd(AppCommand::SaveAssistantProvider {
                    config: self.assistant_ui.provider_cfg.clone(),
                    api_key_opt: key_opt,
                });
            }
            AssistantSettingsAction::TestProviderConnection => {
                let key_opt = if self.assistant_ui.provider_api_key_draft.trim().is_empty() {
                    None
                } else {
                    Some(self.assistant_ui.provider_api_key_draft.clone())
                };
                self.assistant_ui.provider_test_status =
                    Some("Menguji GET /models, streaming, dan tool calling (tanpa isi chat)...".into());
                self.send_cmd(AppCommand::TestAssistantProvider {
                    config: self.assistant_ui.provider_cfg.clone(),
                    api_key_opt: key_opt,
                });
            }
            AssistantSettingsAction::SetToolMode { tool_name, mode } => {
                self.assistant_ui.policy.set_tool_mode(&tool_name, mode);
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::SetAssistantToolPolicy {
                        account_id: acc_id,
                        tool_name,
                        mode: mode.as_str().to_string(),
                    });
                }
            }
            AssistantSettingsAction::ToggleMcpServer(on) => {
                self.feature_flags.assistant_mcp_server = on;
                self.save_bool_setting("assistant_mcp_server", on);
                if on {
                    let cfg = wahadesk_assistant_mcp::LocalMcpServerConfig::generate_random(18770);
                    let preview: String = cfg.bearer_token.chars().take(8).collect();
                    self.assistant_ui.mcp_running_addr = Some(format!("127.0.0.1:{}", cfg.port));
                    self.assistant_ui.mcp_token_preview = Some(format!("{preview}…"));
                    self.banner_info =
                        Some("Konfigurasi MCP dibuat, tetapi server MCP belum berjalan.".into());
                } else {
                    self.assistant_ui.mcp_running_addr = None;
                    self.assistant_ui.mcp_token_preview = None;
                    self.banner_info =
                        Some("Konfigurasi MCP dimatikan (server memang belum berjalan).".into());
                }
            }
            AssistantSettingsAction::ExportAuditLog => {
                let exported: String = self
                    .assistant_ui
                    .audit_log
                    .iter()
                    .map(|a| {
                        format!(
                            "{} | {} | {} | {} | {}",
                            a.created_at, a.tool_name, a.decision, a.outcome, a.args_summary
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                ctx.copy_text(exported);
                self.banner_info = Some("Log audit lokal disalin ke clipboard.".into());
            }
            AssistantSettingsAction::ClearAuditLog => {
                self.assistant_ui.audit_log.clear();
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::ClearAssistantAudit { account_id: acc_id });
                }
            }
            AssistantSettingsAction::DisableAndClearHistory => {
                self.feature_flags.assistant = false;
                self.feature_flags.assistant_mcp_server = false;
                self.save_bool_setting("assistant_enabled", false);
                self.save_bool_setting("assistant_mcp_server", false);
                self.assistant_ui.mcp_running_addr = None;
                self.assistant_ui.mcp_token_preview = None;
                self.assistant_ui.policy.trigger_kill_switch();
                self.assistant_ui.sessions = vec![crate::ui::assistant::UiAssistantSession {
                    id: "sess-1".into(),
                    title: "Sesi Baru".into(),
                    messages: Vec::new(),
                }];
                self.assistant_ui.active_session_idx = 0;
                self.assistant_ui.pending_approvals.clear();
                self.assistant_ui.pending_summary = None;
                self.assistant_ui.queued_summary = None;
                self.assistant_ui.provider_session_consented = false;
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::ClearAssistantHistory { account_id: acc_id });
                }
                self.banner_info =
                    Some("Asisten AI dimatikan dan seluruh riwayatnya telah dihapus.".into());
            }
            AssistantSettingsAction::None => {}
        }
    }

    /// Tombol "Ringkas" di percakapan / menu chat: antrekan ringkasan
    /// chat sasaran lalu buka tab Asisten (konfirmasi privasi tetap
    /// berlaku sebelum isi chat dikirim ke provider).
    pub(crate) fn request_chat_summary(&mut self, chat_id: Option<String>) {
        if !self.feature_flags.assistant {
            self.banner_info = Some(
                "Aktifkan Asisten AI di Setelan terlebih dahulu untuk memakai ringkasan."
                    .into(),
            );
            return;
        }
        self.assistant_ui.queued_summary = Some(crate::ui::assistant::PendingSummary {
            prompt: "Ringkas obrolan ini: keputusan, pertanyaan terbuka, tugas, dan tenggat."
                .into(),
            scope: crate::ui::assistant::SummaryScope::ActiveChat,
            chat_id: chat_id.or_else(|| self.selected_chat_id.clone()),
        });
        self.nav_tab = NavTab::Assistant;
        self.send_cmd(AppCommand::LoadAssistantProvider);
    }

    fn start_summary_request(&mut self, pending: crate::ui::assistant::PendingSummary) {
        if self.assistant_ui.summary_in_flight.is_some() {
            self.banner_info =
                Some("Ringkasan provider sebelumnya masih berjalan; tunggu sebentar.".into());
            return;
        }
        if self.assistant_ui.provider_usable() && !self.assistant_ui.provider_session_consented {
            // Konfirmasi privasi sekali per sesi sebelum isi chat pertama
            // kali dikirim ke provider.
            self.assistant_ui.pending_summary = Some(pending);
            return;
        }
        let use_provider = self.assistant_ui.provider_usable();
        self.dispatch_summary(pending, use_provider);
    }

    fn dispatch_summary(
        &mut self,
        pending: crate::ui::assistant::PendingSummary,
        use_provider: bool,
    ) {
        self.assistant_ui.last_summary = Some(pending.clone());
        let session_id = {
            let idx = self.assistant_ui.active_session_idx;
            let Some(sess) = self.assistant_ui.sessions.get_mut(idx) else {
                return;
            };
            if sess.messages.is_empty() {
                sess.title = crate::ui::helpers::truncate_preview(&pending.prompt, 26);
            }
            sess.messages.push(crate::ui::assistant::UiAssistantMessage {
                is_user: true,
                text: pending.prompt.clone(),
                tool_cards: Vec::new(),
                source_label: None,
            });
            sess.id.clone()
        };
        if use_provider {
            if let Some(acc_id) = self.selected_account_id.clone() {
                self.assistant_ui.summary_in_flight = Some(session_id.clone());
                self.assistant_ui.streaming_in_flight = true;
                self.send_cmd(AppCommand::SummarizeChatWithProvider {
                    account_id: acc_id,
                    session_id,
                    prompt: pending.prompt.clone(),
                    scope: pending.scope,
                    chat_id: pending
                        .chat_id
                        .clone()
                        .or_else(|| self.selected_chat_id.clone()),
                    redact: self.assistant_ui.policy.redaction_enabled,
                });
                return;
            }
            self.push_local_summary(
                &pending,
                Some("Tidak ada akun terpilih untuk membaca cache chat; berikut ringkasan lokal dari data yang termuat:"),
            );
            return;
        }
        self.push_local_summary(&pending, None);
    }

    fn local_summary_text(&self, pending: &crate::ui::assistant::PendingSummary) -> String {
        use crate::ui::assistant::SummaryScope;
        match pending.scope {
            SummaryScope::Unread => crate::ui::assistant::local_unread_summary(&self.chats),
            SummaryScope::ActiveChat => {
                let target = pending
                    .chat_id
                    .clone()
                    .or_else(|| self.selected_chat_id.clone());
                let chat_name = target
                    .as_deref()
                    .and_then(|cid| self.chats.iter().find(|c| c.chat_id == cid))
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "chat aktif".to_string());
                if target.is_some() && target == self.selected_chat_id {
                    crate::ui::assistant::local_active_chat_summary(&chat_name, &self.messages)
                } else {
                    format!(
                        "Pesan chat \"{chat_name}\" belum termuat di panel percakapan, jadi ringkasan lokal tidak bisa dibuat dari sini. Buka chat itu lalu coba lagi, atau aktifkan provider AI agar ringkasan dibaca dari cache lokal."
                    )
                }
            }
        }
    }

    fn push_local_summary(
        &mut self,
        pending: &crate::ui::assistant::PendingSummary,
        prefix_note: Option<&str>,
    ) {
        let local = self.local_summary_text(pending);
        let text = match prefix_note {
            Some(note) => format!("{note}\n\n{local}"),
            None => local,
        };
        self.assistant_ui.policy.mark_tainted(true);
        let idx = self.assistant_ui.active_session_idx;
        if let Some(sess) = self.assistant_ui.sessions.get_mut(idx) {
            sess.messages.push(crate::ui::assistant::UiAssistantMessage {
                is_user: false,
                text,
                tool_cards: vec![crate::ui::assistant::UiAssistantToolCard {
                    tool_name: "ringkasan_lokal".into(),
                    summary: "Dibuat lokal tanpa provider AI (chat terkunci dikecualikan, tidak menandai terbaca)".into(),
                    is_error: false,
                }],
                source_label: Some("Ringkasan lokal (tanpa provider AI)".into()),
            });
        }
    }

    fn handle_assistant_summary_outcome(
        &mut self,
        session_id: String,
        outcome: crate::worker::AssistantSummaryOutcome,
    ) {
        if self.assistant_ui.summary_in_flight.as_deref() == Some(session_id.as_str()) {
            self.assistant_ui.summary_in_flight = None;
            self.assistant_ui.streaming_in_flight = false;
        }
        use crate::worker::AssistantSummaryOutcome;
        let pending = self.assistant_ui.last_summary.clone();
        // Arahkan balasan ke sesi asal permintaan, bukan sesi yang sedang
        // dibuka bila pengguna berpindah sesi saat menunggu.
        if let Some(pos) = self
            .assistant_ui
            .sessions
            .iter()
            .position(|s| s.id == session_id)
        {
            self.assistant_ui.active_session_idx = pos;
        }
        match outcome {
            AssistantSummaryOutcome::Provider {
                text,
                source_label,
                included_messages,
                truncated,
            } => {
                self.assistant_ui.policy.mark_tainted(true);
                let mut text = text;
                if truncated {
                    text.push_str(
                        "\n\n(Catatan: konteks dibatasi, sebagian pesan tidak ikut diringkas.)",
                    );
                }
                let idx = self.assistant_ui.active_session_idx;
                if let Some(sess) = self.assistant_ui.sessions.get_mut(idx) {
                    sess.messages.push(crate::ui::assistant::UiAssistantMessage {
                        is_user: false,
                        text,
                        tool_cards: vec![crate::ui::assistant::UiAssistantToolCard {
                            tool_name: "ringkasan_provider".into(),
                            summary: format!(
                                "{included_messages} pesan diringkas (chat terkunci/sekali lihat dikecualikan, tidak menandai terbaca)"
                            ),
                            is_error: false,
                        }],
                        source_label: Some(source_label),
                    });
                }
            }
            AssistantSummaryOutcome::NotConfigured(msg) => {
                if let Some(pending) = pending {
                    self.push_local_summary(
                        &pending,
                        Some(&format!(
                            "Provider AI belum siap ({msg}) Berikut ringkasan lokal:"
                        )),
                    );
                } else {
                    self.banner_error = Some(msg);
                }
            }
            AssistantSummaryOutcome::Failed(msg) => {
                // Galat provider ditampilkan apa adanya, lalu ringkasan
                // lokal menyusul dengan label yang jelas.
                if let Some(pending) = pending {
                    self.push_local_summary(
                        &pending,
                        Some(&format!("{msg}\n\nSebagai gantinya, berikut ringkasan lokal:")),
                    );
                } else {
                    self.banner_error = Some(msg);
                }
            }
        }
    }

    fn render_assistant_tab(&mut self, ctx: &egui::Context) {
        let now_secs = ctx.input(|i| i.time);
        let focused = ctx.input(|i| i.focused);
        if let Some(queued) = self.assistant_ui.queued_summary.take() {
            self.start_summary_request(queued);
        }
        match crate::ui::assistant::panel::render_assistant_view(ctx, &mut self.assistant_ui) {
            crate::ui::assistant::panel::AssistantPanelAction::SendPrompt { prompt, scope } => {
                self.start_summary_request(crate::ui::assistant::PendingSummary {
                    prompt,
                    scope,
                    chat_id: self.selected_chat_id.clone(),
                });
            }
            crate::ui::assistant::panel::AssistantPanelAction::ConfirmProviderSummary => {
                self.assistant_ui.provider_session_consented = true;
                if let Some(pending) = self.assistant_ui.pending_summary.take() {
                    self.dispatch_summary(pending, true);
                }
            }
            crate::ui::assistant::panel::AssistantPanelAction::UseLocalSummary => {
                if let Some(pending) = self.assistant_ui.pending_summary.take() {
                    self.dispatch_summary(pending, false);
                }
            }
            crate::ui::assistant::panel::AssistantPanelAction::CancelPendingSummary => {
                self.assistant_ui.pending_summary = None;
            }
            crate::ui::assistant::panel::AssistantPanelAction::CancelStream => {
                self.assistant_ui.streaming_in_flight = false;
            }
            crate::ui::assistant::panel::AssistantPanelAction::NewSession => {
                let idx = self.assistant_ui.sessions.len() + 1;
                self.assistant_ui
                    .sessions
                    .push(crate::ui::assistant::UiAssistantSession {
                        id: format!("sess-{idx}"),
                        title: format!("Sesi #{idx}"),
                        messages: Vec::new(),
                    });
                self.assistant_ui.active_session_idx = self.assistant_ui.sessions.len() - 1;
                self.assistant_ui.policy.session_tainted = false;
                self.assistant_ui.policy.session_read_chat_content = false;
            }
            crate::ui::assistant::panel::AssistantPanelAction::SelectSession(i) => {
                self.assistant_ui.active_session_idx = i;
            }
            crate::ui::assistant::panel::AssistantPanelAction::ApproveTool { id, edited_body } => {
                if let Some(pos) = self
                    .assistant_ui
                    .pending_approvals
                    .iter()
                    .position(|r| r.id == id)
                {
                    let req = self.assistant_ui.pending_approvals.remove(pos);
                    let final_body = edited_body.unwrap_or(req.full_body);
                    if req.tool_name == "send_message" {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            self.send_cmd(AppCommand::SendMessage {
                                account_id: acc_id,
                                chat_id: req.chat_id,
                                text: final_body,
                                reply_to: None,
                            });
                            self.banner_info =
                                Some("Pesan yang disetujui manusia sedang dikirim.".into());
                        }
                    }
                }
            }
            crate::ui::assistant::panel::AssistantPanelAction::RejectTool { id } => {
                self.assistant_ui.pending_approvals.retain(|r| r.id != id);
                self.banner_info = Some("Tindakan asisten dibatalkan oleh pengguna.".into());
            }
            crate::ui::assistant::panel::AssistantPanelAction::JumpToMessage {
                chat_id,
                message_id,
            } => {
                self.nav_tab = NavTab::Chats;
                if self.selected_chat_id.as_deref() != Some(chat_id.as_str()) {
                    self.open_chat(chat_id, focused);
                }
                self.scroll_to_message_id = Some(message_id.clone());
                self.highlighted_message_id = Some((message_id, now_secs));
            }
            crate::ui::assistant::panel::AssistantPanelAction::TriggerKillSwitch => {
                self.feature_flags.assistant = false;
                self.save_bool_setting("assistant_enabled", false);
                self.assistant_ui.policy.trigger_kill_switch();
                self.assistant_ui.streaming_in_flight = false;
                self.assistant_ui.pending_approvals.clear();
                self.assistant_ui.pending_summary = None;
                self.assistant_ui.queued_summary = None;
                self.assistant_ui.provider_session_consented = false;
                self.nav_tab = NavTab::Chats;
                self.banner_info =
                    Some("Kill Switch diaktifkan: Asisten dihentikan segera.".into());
            }
            crate::ui::assistant::panel::AssistantPanelAction::OpenSettings => {
                self.nav_tab = NavTab::Settings;
                self.settings_section = SettingsSection::Assistant;
            }
            crate::ui::assistant::panel::AssistantPanelAction::None => {}
        }
    }

    pub(crate) fn sync_calls_policy(&mut self) {
        let demo = self.is_demo();
        self.calls_ui.machine.policy = wahadesk_calls::CallFeaturePolicy {
            calls_audio: demo || self.feature_flags.calls_audio,
            calls_video: demo || self.feature_flags.calls_video,
            calls_group: demo || self.feature_flags.calls_group,
            remote_waha: !demo && self.engine_capabilities.remote_waha,
        };
    }

    pub(crate) fn start_outgoing_call(
        &mut self,
        peer_jid: String,
        peer_name: String,
        is_video: bool,
        is_group: bool,
    ) {
        if !self.calls_supported() {
            self.banner_error = Some("Panggilan belum didukung engine saat ini.".into());
            return;
        }
        self.sync_calls_policy();
        match self
            .calls_ui
            .machine
            .start_outgoing(peer_jid, peer_name, is_video, is_group, None)
        {
            Ok(_sess) => {
                // In offline demo mode advance cleanly to Active so users can inspect L24/L25
                if matches!(self.runtime, AppRuntime::Demo(_)) {
                    let _ = self.calls_ui.machine.on_signaling_sent();
                    let _ = self.calls_ui.machine.on_remote_ringing();
                    let _ = self.calls_ui.machine.on_remote_accepted();
                }
            }
            Err(e) => {
                self.banner_error = Some(e.to_string());
            }
        }
    }

    fn persist_completed_call(&mut self, summary: wahadesk_calls::CompletedCallSummary) {
        let acc_id = self
            .selected_account_id
            .clone()
            .unwrap_or_else(|| "default".into());
        let record = wahadesk_storage::CallRecord {
            id: format!("callrec-{}", uuid::Uuid::new_v4()),
            account_id: acc_id,
            call_id: summary.call_id,
            peer_jid: summary.peer_jid,
            peer_name: summary.peer_name,
            direction: summary.direction.as_str().to_string(),
            is_video: summary.is_video,
            is_group: summary.is_group,
            started_at: summary.started_at,
            duration_s: summary.duration_s,
            outcome: summary.outcome.as_str().to_string(),
        };
        self.send_cmd(AppCommand::SaveCallRecord { record });
    }

    fn render_calls_tab(&mut self, ctx: &egui::Context) {
        let is_demo = matches!(self.runtime, AppRuntime::Demo(_));
        match crate::ui::calls::history::render_calls_history_view(
            ctx,
            &mut self.calls_ui,
            is_demo || self.feature_flags.calls_video,
            is_demo,
        ) {
            crate::ui::calls::history::CallHistoryAction::StartCall {
                peer_jid,
                peer_name,
                is_video,
                is_group,
            } => {
                self.start_outgoing_call(peer_jid, peer_name, is_video, is_group);
            }
            crate::ui::calls::history::CallHistoryAction::SimulateIncomingDemo => {
                self.sync_calls_policy();
                let _ = self.calls_ui.machine.receive_incoming(
                    format!("demo-in-{}", uuid::Uuid::new_v4()),
                    "6280000000006@s.whatsapp.net",
                    "Joko Contoh",
                    true,
                    false,
                    wahadesk_calls::ChatPrivacyFlags::default(),
                );
            }
            crate::ui::calls::history::CallHistoryAction::DevicesChanged => {
                self.banner_info = Some("Preferensi perangkat audio & kamera diperbarui.".into());
            }
            crate::ui::calls::history::CallHistoryAction::None => {}
        }
    }

    fn render_call_overlays(&mut self, ctx: &egui::Context) {
        // Panggilan live tanpa signaling nyata tidak boleh macet
        // selamanya di fase menyambungkan.
        if !self.is_demo() {
            let timed_out = self
                .calls_ui
                .machine
                .active_session
                .as_ref()
                .map(|s| {
                    matches!(
                        s.phase,
                        wahadesk_calls::CallPhase::Connecting
                            | wahadesk_calls::CallPhase::Calling
                            | wahadesk_calls::CallPhase::Ringing
                    ) && chrono::Utc::now().timestamp() - s.started_at > 30
                })
                .unwrap_or(false);
            if timed_out {
                if let Ok(summary) = self.calls_ui.machine.hangup() {
                    self.persist_completed_call(summary);
                }
                self.banner_error = Some(
                    "Panggilan gagal tersambung (timeout 30 detik); engine belum mendukung panggilan."
                        .into(),
                );
            }
        }
        if let Some(sess) = self.calls_ui.machine.active_session.clone() {
            match crate::ui::calls::incoming::render_incoming_call_dialog(
                ctx,
                &sess,
                self.is_demo() || self.feature_flags.calls_video,
            ) {
                crate::ui::calls::incoming::IncomingCallAction::AcceptAudio => {
                    if let Err(e) = self.calls_ui.machine.accept_incoming(false, None) {
                        self.banner_error = Some(e.to_string());
                    }
                }
                crate::ui::calls::incoming::IncomingCallAction::AcceptVideo => {
                    if let Err(e) = self.calls_ui.machine.accept_incoming(true, None) {
                        self.banner_error = Some(e.to_string());
                    }
                }
                crate::ui::calls::incoming::IncomingCallAction::Reject => {
                    if let Ok(summary) = self.calls_ui.machine.reject_incoming() {
                        self.persist_completed_call(summary);
                    }
                }
                crate::ui::calls::incoming::IncomingCallAction::None => {}
            }
        }

        let call_video_enabled = self.is_demo() || self.feature_flags.calls_video;
        match crate::ui::calls::call_window::render_active_call_ui(
            ctx,
            &mut self.calls_ui,
            call_video_enabled,
        ) {
            crate::ui::calls::call_window::CallWindowAction::ToggleMute => {
                let _ = self.calls_ui.machine.toggle_mute();
            }
            crate::ui::calls::call_window::CallWindowAction::ToggleVideo(en) => {
                if let Err(e) = self.calls_ui.machine.set_video_enabled(en, None) {
                    self.banner_error = Some(e.to_string());
                }
            }
            crate::ui::calls::call_window::CallWindowAction::RotateCamera => {
                self.calls_ui.machine.video.rotate_90();
            }
            crate::ui::calls::call_window::CallWindowAction::ToggleMinimize(min) => {
                if let Some(s) = self.calls_ui.machine.active_session.as_mut() {
                    s.minimized_to_strip = min;
                }
            }
            crate::ui::calls::call_window::CallWindowAction::Hangup => {
                if let Ok(summary) = self.calls_ui.machine.hangup() {
                    self.persist_completed_call(summary);
                }
            }
            crate::ui::calls::call_window::CallWindowAction::DevicesChanged => {
                self.banner_info = Some("Perangkat panggilan diperbarui.".into());
            }
            crate::ui::calls::call_window::CallWindowAction::None => {}
        }
    }

    fn render_chats_view(&mut self, ctx: &egui::Context) {
        let today = Local::now().date_naive();
        let window_focused = ctx.input(|i| i.focused);

        // Mode satu panel (<900): daftar ATAU percakapan, tidak keduanya
        // terjepit. Percakapan mendapat bilah kembali; Esc juga kembali
        // (handle_global_shortcuts). Di >=900 perilaku lama persis.
        let single_panel = crate::ui::responsive::current_layout(ctx).single_panel;
        let show_conversation =
            !single_panel || (self.compact_show_conversation && self.selected_chat_id.is_some());
        if single_panel && show_conversation {
            let mut back = false;
            egui::TopBottomPanel::top("compact_back_bar")
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::symmetric(12, 6)),
                )
                .show(ctx, |ui| {
                    let resp = ui.button("Kembali ke daftar chat");
                    crate::ui::responsive::a11y(
                        &resp,
                        egui::WidgetType::Button,
                        "Kembali ke daftar chat",
                        None,
                    );
                    crate::ui::responsive::focus_ring(ui, &resp, 8.0, 0.0);
                    back = resp.clicked();
                });
            if back {
                self.compact_show_conversation = false;
            }
            self.render_conversation_panel(ctx, today);
            return;
        }

        // F5-07 (Layar 07): Diarsipkan replaces entire Column 2
        if self.nav_tab == NavTab::Archived {
            match crate::ui::archived_view::render_archived_sidebar(
                ctx,
                &self.chats,
                self.selected_chat_id.as_deref(),
                &self.avatar_textures,
                self.keep_archived,
                today,
                &self.archived_page_state.clone(),
            ) {
                crate::ui::archived_view::ArchivedViewAction::BackToChats => {
                    self.nav_tab = NavTab::Chats;
                }
                crate::ui::archived_view::ArchivedViewAction::SelectChat(cid) => {
                    self.open_chat(cid, window_focused);
                }
                crate::ui::archived_view::ArchivedViewAction::UnarchiveChat(cid) => {
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        self.send_cmd(AppCommand::SetChatArchived {
                            account_id: acc_id,
                            chat_id: cid,
                            archived: false,
                        });
                    }
                }
                crate::ui::archived_view::ArchivedViewAction::Refresh => {
                    self.begin_tab_load(NavTab::Archived);
                }
                crate::ui::archived_view::ArchivedViewAction::None => {}
            }
        } else if self.nav_tab == NavTab::Communities {
            // F5-05 (Layar 06): Komunitas full Column 2 list + detail drawer
            let is_comm_admin = self
                .selected_community_jid
                .as_deref()
                .and_then(|cjid| {
                    self.group_metadata
                        .values()
                        .find(|g| g.community_jid.as_deref() == Some(cjid))
                        .map(|g| g.can_add_group)
                })
                .unwrap_or(false);
            match crate::ui::communities_view::render_communities_sidebar(
                ctx,
                &self.communities,
                self.communities_loading,
                self.communities_error.as_deref(),
                &self.chats,
                self.selected_community_jid.as_deref(),
                self.selected_chat_id.as_deref(),
                &self.avatar_textures,
                is_comm_admin,
                false,
            ) {
                crate::ui::communities_view::CommunitiesAction::BackToChats => {
                    self.nav_tab = NavTab::Chats;
                }
                crate::ui::communities_view::CommunitiesAction::SelectCommunity(opt) => {
                    self.selected_community_jid = opt;
                }
                crate::ui::communities_view::CommunitiesAction::OpenChat(cid) => {
                    self.open_chat(cid, window_focused);
                }
                crate::ui::communities_view::CommunitiesAction::Refresh => {
                    self.begin_tab_load(NavTab::Communities);
                }
                crate::ui::communities_view::CommunitiesAction::CreateCommunity => {
                    self.open_create_dialog(crate::ui::groups_admin::CreateKind::Community);
                }
                crate::ui::communities_view::CommunitiesAction::CreateGroupInCommunity(cjid) => {
                    self.open_create_dialog(crate::ui::groups_admin::CreateKind::Group);
                    if let Some(dialog) = self.create_dialog.as_mut() {
                        dialog.community_jid = Some(cjid);
                    }
                }
                crate::ui::communities_view::CommunitiesAction::None => {}
            }
        } else {
            self.render_chat_list_sidebar(ctx, today);
        }

        if show_conversation {
            self.render_conversation_panel(ctx, today);
        } else {
            // Satu panel + daftar tampil: panel tengah kosong tidak
            // dirender; daftar memenuhi sisa jendela (chat_sidebar_w).
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |_ui| {});
        }
    }
}

impl eframe::App for WahaDeskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.handle_exit_cleanup();
    }
}

impl WahaDeskApp {
    pub(crate) fn try_unlock_app_with_pin(&mut self, pin: &str) -> bool {
        let Some(ref hash) = self.local_pin_hash else {
            self.app_locked = false;
            return true;
        };
        if crate::pin_lock::verify_pin_argon2id(pin, hash) {
            self.app_locked = false;
            self.app_lock_pin_input.clear();
            self.app_lock_error = None;
            true
        } else {
            self.app_lock_error = Some("PIN salah. Coba lagi.".into());
            false
        }
    }

    /// F11-02: Cycles visible non-archived chats via Alt+Up / Alt+Down keyboard shortcut.
    pub(crate) fn cycle_chat_selection(&mut self, delta: isize, window_focused: bool) {
        // Ikuti urutan yang terlihat/terfilter di sidebar (tab, filter,
        // label, pencarian), bukan seluruh chat non-arsip.
        let visible_ids = self.visible_chat_ids();
        if visible_ids.is_empty() {
            return;
        }
        let next_idx = match self
            .selected_chat_id
            .as_deref()
            .and_then(|cur| visible_ids.iter().position(|id| id == cur))
        {
            Some(i) => (i as isize + delta).rem_euclid(visible_ids.len() as isize) as usize,
            None => {
                if delta < 0 {
                    visible_ids.len() - 1
                } else {
                    0
                }
            }
        };
        let next_id = visible_ids[next_idx].clone();
        self.open_chat(next_id, window_focused);
    }

    /// F11-02: Global keyboard accessibility & shortcuts (Ctrl+F, Alt+Up/Down, Ctrl+L, Esc).
    pub(crate) fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        let (esc, ctrl_f, ctrl_l, alt_up, alt_down, window_focused, zoom_in, zoom_out, zoom_reset) =
            ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::F),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::L),
                    i.modifiers.alt && i.key_pressed(egui::Key::ArrowUp),
                    i.modifiers.alt && i.key_pressed(egui::Key::ArrowDown),
                    i.focused,
                    i.modifiers.ctrl
                        && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::Minus),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::Num0),
                )
            });

        if esc {
            if self.media_viewer.open {
                self.media_viewer.close();
            } else if self.calendar.open {
                self.calendar.open = false;
            } else if self.pin_dialog.open {
                self.pin_dialog.open = false;
            } else if self.assistant_ui.writing_help_open {
                self.assistant_ui.writing_help_open = false;
            } else if self.media_hub_open {
                self.media_hub_open = false;
            } else if crate::ui::conversation::message_menu_open(ctx) {
                crate::ui::conversation::close_message_menu(ctx);
            } else if self.chat_options_open {
                self.chat_options_open = false;
                // Fokus kembali ke baris chat asal menu (id stabil).
                if let Some(cid) = self
                    .chat_options_target
                    .clone()
                    .or_else(|| self.selected_chat_id.clone())
                {
                    ctx.memory_mut(|m| {
                        m.request_focus(egui::Id::new(("wahadesk_chat_row", cid.as_str())))
                    });
                }
            } else if self.label_filter_open {
                self.label_filter_open = false;
            } else if self.sidebar_menu_open {
                self.sidebar_menu_open = false;
            } else if self.profile_popover_open {
                self.profile_popover_open = false;
            } else if self.selection_mode {
                self.selection_mode = false;
                self.selected_message_ids.clear();
            } else if self.right_drawer != RightDrawerMode::None {
                self.right_drawer = RightDrawerMode::None;
            } else if self.compact_show_conversation
                && crate::ui::responsive::current_layout(ctx).single_panel
            {
                // Mode satu panel: Esc kembali ke daftar chat.
                self.compact_show_conversation = false;
            } else {
                self.show_sticker_drawer = false;
                self.show_attach_menu = false;
                self.show_emoji_picker = false;
                self.confirm_wipe_all = false;
                self.dangerous_file_warning = None;
                self.ban_info_modal_open = false;
            }
        }

        if ctrl_f
            && self
                .selected_chat_id
                .as_deref()
                .map(|id| !self.chat_locked_behind_pin(id))
                .unwrap_or(false)
        {
            self.nav_tab = NavTab::Chats;
            self.right_drawer = RightDrawerMode::SearchMessages;
            self.focus_drawer_search = true;
        }

        if ctrl_l && self.local_pin_hash.is_some() {
            self.app_lock_enabled = true;
            self.app_locked = true;
            self.app_lock_pin_input.clear();
            self.app_lock_error = None;
        }

        if alt_up {
            self.cycle_chat_selection(-1, window_focused);
        } else if alt_down {
            self.cycle_chat_selection(1, window_focused);
        }

        // Zoom UI Ctrl +/-/0, persisten sebagai setelan.
        let new_zoom = if zoom_in {
            Some(crate::ui::responsive::step_zoom(self.ui_zoom, 1))
        } else if zoom_out {
            Some(crate::ui::responsive::step_zoom(self.ui_zoom, -1))
        } else if zoom_reset {
            Some(1.0)
        } else {
            None
        };
        if let Some(z) = new_zoom {
            if (z - self.ui_zoom).abs() > f32::EPSILON {
                self.ui_zoom = z;
                self.send_cmd(AppCommand::SaveSetting {
                    key: "ui_zoom".into(),
                    value: z.to_string(),
                });
            }
        }
    }

    /// Salin keadaan UI yang relevan ke keadaan bersama notifikasi
    /// agar worker bisa memutuskan toast saat jendela tidak fokus /
    /// diminimize (frame egui berhenti, worker tetap jalan).
    pub(crate) fn sync_notify_shared(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let mut shared = self
            .notify_shared
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        shared.enabled = self.desktop_notifications;
        shared.hide_preview = self.hide_notif_preview;
        shared.window_focused = focused;
        shared.app_locked = self.app_locked && self.local_pin_hash.is_some();
        shared.selected_account_id = self.selected_account_id.clone();
        shared.selected_chat_id = self.selected_chat_id.clone();
        if shared.muted_chats != self.muted_chats {
            shared.muted_chats = self.muted_chats.clone();
        }
        if shared.unlocked_chats != self.unlocked_chats {
            shared.unlocked_chats = self.unlocked_chats.clone();
        }
    }

    /// Klik toast: fokuskan jendela dan buka chat terkait.
    pub(crate) fn drain_notify_clicks(&mut self, ctx: &egui::Context) {
        let clicks: Vec<crate::notify::NotifyClick> = match &self.runtime {
            AppRuntime::Live(worker) => {
                let mut out = Vec::new();
                while let Ok(click) = worker.notify_click_rx.try_recv() {
                    out.push(click);
                }
                out
            }
            AppRuntime::Demo(_) => Vec::new(),
        };
        for click in clicks {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let crate::notify::NotifyClick::OpenChat {
                account_id,
                chat_id,
            } = click
            {
                self.nav_tab = NavTab::Chats;
                if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                    self.open_chat(chat_id, true);
                } else {
                    // Ganti akun lalu buka chat saat pesannya termuat.
                    self.pending_open_chat_id = Some(chat_id.clone());
                    self.send_cmd(AppCommand::SelectAccount {
                        account_id: account_id.clone(),
                    });
                    self.send_cmd(AppCommand::SelectChat {
                        account_id,
                        chat_id,
                        send_read_receipt: true,
                    });
                }
            }
        }
    }

    pub(crate) fn render_ui(&mut self, ctx: &egui::Context) {
        self.sync_notify_shared(ctx);
        self.drain_notify_clicks(ctx);
        // Zoom UI persisten (Ctrl +/-/0 atau Setelan); no-op bila sama.
        if (ctx.zoom_factor() - self.ui_zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(self.ui_zoom);
        }
        self.drain_events(ctx);

        // F11-03: Full-window Argon2id App Lock Screen — blocks ALL content until unlocked.
        if self.app_locked && self.local_pin_hash.is_some() {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    ui.centered_and_justified(|ui| {
                        egui::Frame::new()
                            .fill(theme::BG_MEDIA_CARD)
                            .corner_radius(egui::CornerRadius::same(16))
                            .inner_margin(egui::Margin::same(28))
                            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_DRAWER))
                            .show(ui, |ui| {
                                ui.set_width(360.0);
                                ui.vertical_centered(|ui| {
                                    crate::ui::icons::inline_icon(
                                        ui,
                                        crate::ui::icons::Icon::Lock,
                                        32.0,
                                        theme::ACCENT_GREEN,
                                    );
                                    ui.add_space(10.0);
                                    ui.label(theme::rich_bold(
                                        "WahaDesk Terkunci",
                                        20.0,
                                        theme::TEXT_BRIGHT,
                                    ));
                                    ui.add_space(4.0);
                                    ui.label(theme::rich_regular(
                                        "Masukkan PIN Argon2id Anda untuk membuka aplikasi.",
                                        13.0,
                                        theme::TEXT_SECONDARY,
                                    ));
                                    ui.add_space(14.0);
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.app_lock_pin_input)
                                            .password(true)
                                            .hint_text("Masukkan PIN (4–8 digit)")
                                            .desired_width(240.0),
                                    );
                                    let submitted = resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if let Some(ref err) = self.app_lock_error {
                                        ui.add_space(6.0);
                                        ui.label(theme::rich_regular(
                                            err,
                                            12.0,
                                            theme::ACCENT_DANGER,
                                        ));
                                    }
                                    ui.add_space(14.0);
                                    let unlock_clicked = ui
                                        .add(
                                            egui::Button::new(theme::rich_semibold(
                                                "Buka Kunci",
                                                13.5,
                                                egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                            ))
                                            .fill(theme::ACCENT_GREEN)
                                            .corner_radius(egui::CornerRadius::same(18))
                                            .min_size(egui::vec2(160.0, 38.0)),
                                        )
                                        .clicked();
                                    if submitted || unlock_clicked {
                                        let pin = self.app_lock_pin_input.clone();
                                        self.try_unlock_app_with_pin(&pin);
                                    }
                                });
                            });
                    });
                });
            return;
        }

        // Pemicu fetch halaman terpusat (issue 3): setiap perubahan
        // tab dari jalur mana pun memuat data halaman itu.
        if self.last_nav_tab != Some(self.nav_tab) {
            self.last_nav_tab = Some(self.nav_tab);
            let tab = self.nav_tab;
            self.begin_tab_load(tab);
        }

        self.handle_global_shortcuts(ctx);

        if self.show_design_sheet {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    crate::ui::icons::render_design_system_sheet(ui);
                });
            return;
        }

        // Screen 05: WhatsApp Web — Loading (Sinkronisasi) during initial bootstrap (F3-06)
        if self.bootstrapping {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    crate::ui::login_loading::render_loading_screen(
                        ui,
                        self.sync_progress,
                        "Memuat data lokal dan menyambungkan engine...",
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
            let stay_before = self.stay_logged_in;
            if !self.is_demo() {
                ctx.request_repaint_after(std::time::Duration::from_secs(5));
                let now = ctx.input(|i| i.time);
                if self.qr_last_refresh_at > 0.0 && now - self.qr_last_refresh_at >= 25.0 {
                    if let Some(acc) = self
                        .accounts
                        .iter()
                        .find(|a| a.session_name == sess_title)
                        .cloned()
                    {
                        self.qr_last_refresh_at = now;
                        self.send_cmd(AppCommand::FetchQr {
                            instance_id: acc.instance_id,
                            session_name: acc.session_name,
                        });
                    }
                }
            }
            let mut login_action = crate::ui::login_loading::LoginAction::None;
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::LOGIN_BG)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    login_action = crate::ui::login_loading::render_login_screen(
                        ui,
                        &sess_title,
                        self.qr_texture.as_ref(),
                        &mut self.stay_logged_in,
                        has_connected,
                        &mut self.pairing,
                    );
                });
            if self.stay_logged_in != stay_before {
                self.save_bool_setting("stay_logged_in", self.stay_logged_in);
            }
            match login_action {
                crate::ui::login_loading::LoginAction::RefreshQr => {
                    let acc = self
                        .accounts
                        .iter()
                        .find(|a| a.session_name == sess_title)
                        .cloned()
                        .or_else(|| self.current_account().cloned());
                    if let Some(acc) = acc {
                        self.qr_last_refresh_at = ctx.input(|i| i.time);
                        self.send_cmd(AppCommand::FetchQr {
                            instance_id: acc.instance_id,
                            session_name: acc.session_name,
                        });
                    } else {
                        self.banner_error = Some("Sesi QR yang tampil tidak ditemukan.".into());
                    }
                }
                crate::ui::login_loading::LoginAction::OpenRemoteSettings => {
                    self.nav_tab = NavTab::Settings;
                    self.settings_section = SettingsSection::AccountsAndDevices;
                }
                crate::ui::login_loading::LoginAction::OpenHelp => {
                    ctx.open_url(egui::OpenUrl::new_tab(
                        "https://faq.whatsapp.com/1317564962315842",
                    ));
                }
                crate::ui::login_loading::LoginAction::CancelToChats => {
                    self.explicit_qr_mode = false;
                    self.qr_texture = None;
                    self.qr_session = None;
                }
                crate::ui::login_loading::LoginAction::RequestPairingCode(phone) => {
                    match wahadesk_waha_client::normalize_pairing_phone(&phone) {
                        Err(e) => {
                            self.pairing.error = Some(e);
                            self.pairing.loading = false;
                        }
                        Ok(_) => {
                            let acc = self
                                .accounts
                                .iter()
                                .find(|a| a.session_name == sess_title)
                                .cloned()
                                .or_else(|| self.current_account().cloned());
                            if let Some(acc) = acc {
                                self.pairing.loading = true;
                                self.pairing.error = None;
                                self.pairing.notice = None;
                                self.send_cmd(AppCommand::RequestPairingCode {
                                    instance_id: acc.instance_id,
                                    session_name: acc.session_name,
                                    phone,
                                });
                            } else if self.is_demo() {
                                self.pairing.loading = true;
                                self.send_cmd(AppCommand::RequestPairingCode {
                                    instance_id: "demo".into(),
                                    session_name: sess_title.clone(),
                                    phone,
                                });
                            } else {
                                self.pairing.error =
                                    Some("Sesi login yang tampil tidak ditemukan.".into());
                            }
                        }
                    }
                }
                crate::ui::login_loading::LoginAction::None => {}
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
            .filter(|c| c.is_channel && !c.is_archived && c.unread_count > 0)
            .count();
        let archived_count = self.chats.iter().filter(|c| c.is_archived).count();
        let account_name = self
            .current_account()
            .and_then(|a| a.display_name.as_deref().or(Some(a.session_name.as_str())))
            .unwrap_or("Anda")
            .to_string();
        let account_photo = self
            .current_account()
            .and_then(|a| a.me_id.as_deref())
            .and_then(|jid| self.avatar_textures.get(jid));
        // Tab panggilan selalu terlihat; nonaktif jujur bila engine
        // belum mendukung (kecuali simulasi demo).
        let show_calls_tab = true;
        let calls_enabled = self.calls_supported();

        match crate::ui::nav_rail::render_nav_rail(
            ctx,
            &crate::ui::nav_rail::NavRailParams {
                active_tab: self.nav_tab,
                total_unread,
                unviewed_status_count: unviewed_statuses,
                channels_count,
                archived_count,
                account_name: &account_name,
                account_photo,
                engine_health: &self.engine_health,
                show_assistant_icon: self.show_assistant_rail_icon,
                assistant_enabled: self.feature_flags.assistant,
                show_calls_tab,
                calls_enabled,
                profile_popover_open: self.profile_popover_open,
                is_demo: matches!(self.runtime, AppRuntime::Demo(_)),
            },
        ) {
            crate::ui::nav_rail::NavRailAction::SelectTab(tab) => {
                let same_tab = self.nav_tab == tab;
                self.nav_tab = tab;
                self.profile_popover_open = false;
                if matches!(tab, NavTab::Settings | NavTab::Status | NavTab::Calls) {
                    self.right_drawer = RightDrawerMode::None;
                }
                if same_tab {
                    // Klik ulang tab aktif = muat ulang halaman.
                    self.begin_tab_load(tab);
                }
                // Ganti tab: detektor di render_ui memanggil
                // begin_tab_load frame berikutnya.
            }
            crate::ui::nav_rail::NavRailAction::OpenMediaHub => {
                let tab = self.media_hub_tab;
                self.open_media_hub(None, tab);
            }
            crate::ui::nav_rail::NavRailAction::ClickAssistant => {
                if self.feature_flags.assistant {
                    self.nav_tab = NavTab::Assistant;
                } else {
                    self.assistant_activation_open = true;
                }
            }
            crate::ui::nav_rail::NavRailAction::DisabledFeature(msg) => {
                self.banner_info = Some(msg.to_string());
            }
            crate::ui::nav_rail::NavRailAction::ToggleProfilePopover(pos) => {
                self.profile_popover_anchor = pos;
                self.profile_popover_open = !self.profile_popover_open;
                if self.profile_popover_open {
                    self.profile_popover_opened_at = ctx.input(|i| i.time);
                }
            }
            crate::ui::nav_rail::NavRailAction::None => {}
        }

        // Col 4: Right Drawer (412px, #161717) — Info Grup (Screen 04) or Cari Pesan + Kalender (Screens 10 & 11)
        // WhatsApp-style drawer slide: 200 ms ease-out, content kept while closing.
        if self.right_drawer != RightDrawerMode::None {
            self.drawer_last_mode = self.right_drawer;
        }
        // Drawer info/cari tidak boleh mengintip chat terkunci.
        if self
            .selected_chat_id
            .as_deref()
            .map(|id| self.chat_locked_behind_pin(id))
            .unwrap_or(false)
        {
            self.right_drawer = RightDrawerMode::None;
            self.calendar.open = false;
        }
        let drawer_open = !matches!(self.nav_tab, NavTab::Settings | NavTab::Status)
            && self.right_drawer != RightDrawerMode::None;
        let drawer_t = crate::ui::anim::anim_bool_asym(
            ctx,
            egui::Id::new("right_drawer_slide"),
            drawer_open,
            crate::ui::anim::DUR_DRAWER,
            crate::ui::anim::DUR_DRAWER_EXIT,
        );
        if drawer_t > 0.01 {
            let drawer_mode = if drawer_open {
                self.right_drawer
            } else {
                self.drawer_last_mode
            };
            let active_chat = self.current_chat().cloned();
            let active_meta = active_chat
                .as_ref()
                .and_then(|c| self.group_metadata.get(&c.chat_id))
                .cloned();
            if self.right_drawer != RightDrawerMode::GroupInfo {
                // Drawer ditutup: kegagalan lama tidak menghalangi retry
                // saat drawer dibuka ulang.
                self.group_info_failed.clear();
            }
            if drawer_open && drawer_mode == RightDrawerMode::GroupInfo {
                if let (Some(acc_id), Some(ch)) =
                    (self.selected_account_id.clone(), active_chat.as_ref())
                {
                    if ch.chat_id.ends_with("@g.us")
                        && active_meta.is_none()
                        && !self.group_info_failed.contains(&ch.chat_id)
                        && self.group_info_inflight.insert(ch.chat_id.clone())
                    {
                        if matches!(self.runtime, AppRuntime::Demo(_)) {
                            self.group_info_inflight.remove(&ch.chat_id);
                        } else {
                            self.send_cmd(AppCommand::FetchGroupInfo {
                                account_id: acc_id,
                                group_jid: ch.chat_id.clone(),
                            });
                        }
                    }
                }
            }
            let my_jid = self
                .current_account()
                .and_then(|a| a.me_id.as_deref())
                .map(|s| s.to_string());
            let layout = crate::ui::responsive::current_layout(ctx);
            let drawer_contacts = self.contacts_for_picker();
            let drawer_caps = self.engine_capabilities.clone();
            let drawer_blocked = self
                .selected_chat_id
                .as_deref()
                .map(|id| self.is_contact_blocked(id))
                .unwrap_or(false);
            let drawer_invite: Option<String> = self
                .group_invite_link
                .as_ref()
                .filter(|(gid, _)| self.selected_chat_id.as_deref() == Some(gid.as_str()))
                .map(|(_, link)| link.clone());
            match crate::ui::right_drawer::render_right_drawer(
                ctx,
                drawer_mode,
                layout.drawer_w * drawer_t,
                layout.drawer_w,
                layout.drawer_overlay,
                active_chat.as_ref(),
                active_meta.as_ref(),
                my_jid.as_deref(),
                &self.messages,
                &self.media_textures,
                &self.avatar_textures,
                &mut self.group_info_ui,
                &mut self.group_admin_ui,
                &drawer_contacts,
                drawer_invite.as_deref(),
                drawer_blocked,
                &drawer_caps,
                &mut self.drawer_search_query,
                &mut self.calendar,
                &mut self.focus_drawer_search,
            ) {
                crate::ui::right_drawer::RightDrawerAction::Close => {
                    self.right_drawer = RightDrawerMode::None;
                }
                crate::ui::right_drawer::RightDrawerAction::OpenSearch => {
                    self.right_drawer = RightDrawerMode::SearchMessages;
                    self.focus_drawer_search = true;
                }
                crate::ui::right_drawer::RightDrawerAction::OpenMediaHub(tab) => {
                    if self
                        .selected_chat_id
                        .as_deref()
                        .map(|id| self.chat_locked_behind_pin(id))
                        .unwrap_or(false)
                    {
                        self.banner_info =
                            Some("Obrolan terkunci. Masukkan PIN terlebih dahulu.".into());
                    } else {
                        let scope = self.selected_chat_id.clone();
                        self.open_media_hub(scope, tab);
                    }
                }
                crate::ui::right_drawer::RightDrawerAction::OpenCommunity(cjid) => {
                    self.selected_community_jid = Some(cjid);
                    self.nav_tab = NavTab::Communities;
                }
                crate::ui::right_drawer::RightDrawerAction::OpenDirectChat { jid, name } => {
                    self.open_or_start_dm(&jid, &name);
                }
                crate::ui::right_drawer::RightDrawerAction::FocusComposer => {
                    self.right_drawer = RightDrawerMode::None;
                    self.nav_tab = NavTab::Chats;
                    self.focus_composer = true;
                }
                crate::ui::right_drawer::RightDrawerAction::JumpToMessage(mid) => {
                    let now_secs = ctx.input(|i| i.time);
                    self.scroll_to_message_id = Some(mid.clone());
                    self.highlighted_message_id = Some((mid, now_secs));
                }
                crate::ui::right_drawer::RightDrawerAction::GroupAdmin(acts) => {
                    self.handle_group_admin_actions(acts);
                }
                crate::ui::right_drawer::RightDrawerAction::BlockContact {
                    jid,
                    name,
                    blocked,
                } => {
                    self.confirm_block_contact = Some((jid, name, blocked));
                }
                crate::ui::right_drawer::RightDrawerAction::None => {}
            }
        }

        // Col 2 (412px) + Col 3 (964px / 552px)
        match self.nav_tab {
            NavTab::Settings => self.render_settings_view(ctx),
            NavTab::Status => self.render_status_tab(ctx),
            NavTab::Assistant => self.render_assistant_tab(ctx),
            NavTab::Calls => self.render_calls_tab(ctx),
            NavTab::Chats | NavTab::Channels | NavTab::Communities | NavTab::Archived => {
                self.render_chats_view(ctx);
            }
        }

        // Transisi tab ala WhatsApp: crossfade 150 ms (DUR_TAB) di atas
        // kolom konten saat tab rail berubah (rail tetap solid). Veil
        // tidak pernah opak penuh dan bergeser 4 px, jadi konten baru
        // langsung terlihat dan interaktif sejak frame pertama; veil
        // hanya painter, tidak menangkap klik.
        {
            let now = ctx.input(|i| i.time);
            let tab_key = egui::Id::new("nav_tab_fade");
            let (prev_tab, changed_at) = ctx.data_mut(|d| {
                let entry = d.get_temp_mut_or_insert_with::<(NavTab, f64)>(tab_key, || {
                    (self.nav_tab, now - 1.0)
                });
                if entry.0 != self.nav_tab {
                    *entry = (self.nav_tab, now);
                }
                *entry
            });
            let _ = prev_tab;
            let t = crate::ui::anim::entrance(ctx, changed_at, crate::ui::anim::DUR_TAB);
            if t < 1.0 {
                let screen = ctx.screen_rect();
                let content = egui::Rect::from_min_max(
                    egui::pos2(screen.left() + crate::theme::NAV_RAIL_W, screen.top()),
                    screen.max,
                );
                let alpha = ((1.0 - t) * 115.0) as u8;
                let content = content.translate(egui::vec2((1.0 - t) * 4.0, 0.0));
                ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("nav_tab_fade_overlay"),
                ))
                .rect_filled(
                    content,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(0x16, 0x17, 0x17, alpha),
                );
            }
        }

        // F10-05: L23 Incoming Call Dialog + L24/L25 Active Call Window & Floating Mini Strip
        self.render_call_overlays(ctx);

        // U6: Composer Writing Help modal (fills composer ONLY, NEVER auto-sends!)
        match crate::ui::assistant::writing_help::render_writing_help_modal(
            ctx,
            &mut self.assistant_ui.writing_help_open,
            &self.composer_text,
            &self.assistant_ui.writing_help_result,
        ) {
            crate::ui::assistant::writing_help::WritingHelpAction::RunMode(mode) => {
                self.assistant_ui.writing_help_result = Some(
                    crate::ui::assistant::writing_help::apply_local_writing_help(
                        &self.composer_text,
                        mode,
                    ),
                );
            }
            crate::ui::assistant::writing_help::WritingHelpAction::InsertIntoComposer(txt) => {
                self.composer_text = txt;
                self.assistant_ui.writing_help_result = None;
            }
            crate::ui::assistant::writing_help::WritingHelpAction::Close
            | crate::ui::assistant::writing_help::WritingHelpAction::None => {}
        }

        // F3-08: Assistant Activation Modal when clicked while assistant is disabled
        if self.assistant_activation_open {
            egui::Window::new("Asisten WahaDesk")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(theme::rich_semibold(
                        "Asisten AI WahaDesk saat ini nonaktif",
                        15.0,
                        theme::TEXT_BRIGHT,
                    ));
                    ui.add_space(6.0);
                    ui.label(theme::rich_regular(
                        "Kompatibel OpenAI & Anthropic (atau model lokal Ollama/LM Studio). Seluruh alat tulis nonaktif secara default, dan chat terkunci selalu dikecualikan.",
                        13.0,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Buka Setelan Asisten").clicked() {
                            self.assistant_activation_open = false;
                            self.nav_tab = NavTab::Settings;
                            self.settings_section = SettingsSection::Assistant;
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                self.send_cmd(AppCommand::LoadAssistantAudit { account_id: acc_id });
                            }
                        }
                        if ui.button("Sembunyikan Ikon di Rail").clicked() {
                            self.show_assistant_rail_icon = false;
                            self.assistant_activation_open = false;
                        }
                        if ui.button("Tutup").clicked() {
                            self.assistant_activation_open = false;
                        }
                    });
                });
        }

        // F3-07 & D1: Profile, Multi-Account & Connection Status Popover from Rail Avatar
        // Masuk DUR_POPOVER, keluar DUR_POPOVER_EXIT (fade + geser 4 px);
        // selama fase keluar aksi klik diabaikan.
        let profile_alpha = crate::ui::anim::popover_alpha(
            ctx,
            "wahadesk_profile_popover_entrance",
            self.profile_popover_open,
            crate::ui::anim::DUR_POPOVER,
            crate::ui::anim::DUR_POPOVER_EXIT,
        );
        if let Some(profile_alpha) = profile_alpha {
            let profile_closing = !self.profile_popover_open;
            let mut close_pop = false;
            let mut switch_acc: Option<String> = None;
            let mut open_accounts = false;
            egui::Area::new(egui::Id::new("rail_profile_status_popover"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(
                    72.0,
                    (self.profile_popover_anchor.y - 230.0).max(20.0) + (1.0 - profile_alpha) * 4.0,
                ))
                .show(ctx, |ui| {
                    ui.set_opacity(profile_alpha);
                    if profile_closing {
                        ui.disable();
                    }
                    let resp = egui::Frame::new()
                        .fill(theme::BG_POPOVER)
                        .corner_radius(egui::CornerRadius::same(12))
                        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(270.0);
                            ui.label(theme::rich_semibold(
                                &account_name,
                                14.5,
                                theme::TEXT_BRIGHT,
                            ));
                            let health_lbl = match &self.engine_health {
                                EngineHealth::Healthy => "Terhubung (Sehat)".to_string(),
                                EngineHealth::Connecting => "Menyambungkan...".to_string(),
                                EngineHealth::Reconnecting { attempt, next_in_s } => {
                                    format!("Mencoba ulang #{attempt} ({next_in_s} dtk)")
                                }
                                EngineHealth::Syncing { progress_pct } => match progress_pct {
                                    Some(p) => format!("Menyinkronkan ({p}%)"),
                                    None => "Menyinkronkan pesan...".to_string(),
                                },
                                EngineHealth::Offline => "Offline (Tidak ada internet)".to_string(),
                                EngineHealth::LoggedOut => "Perangkat keluar".to_string(),
                                EngineHealth::TemporaryBan { .. } => {
                                    "Akun dibatasi sementara".to_string()
                                }
                                EngineHealth::EngineCrashed => "Mesin berhenti".to_string(),
                            };
                            ui.label(theme::rich_regular(
                                format!("Status: {health_lbl}"),
                                12.0,
                                theme::TEXT_SECONDARY,
                            ));
                            if let Some(sync_ts) = self.last_sync_ts {
                                if let Some(dt) = Local.timestamp_opt(sync_ts, 0).single() {
                                    ui.label(theme::rich_regular(
                                        format!("Sinkron terakhir: {}", dt.format("%H:%M:%S")),
                                        11.5,
                                        theme::TEXT_DIM,
                                    ));
                                }
                            }
                            ui.add_space(8.0);
                            if self.accounts.len() > 1 {
                                ui.label(theme::rich_medium(
                                    "Ganti Akun",
                                    11.5,
                                    theme::TEXT_SECONDARY,
                                ));
                                for acc in &self.accounts {
                                    let active = self.selected_account_id.as_deref()
                                        == Some(acc.id.as_str());
                                    let lbl =
                                        acc.display_name.as_deref().unwrap_or(&acc.session_name);
                                    if ui.selectable_label(active, lbl).clicked() {
                                        switch_acc = Some(acc.id.clone());
                                        close_pop = true;
                                    }
                                }
                                ui.add_space(6.0);
                            }
                            ui.horizontal(|ui| {
                                if ui.small_button("Kelola Akun").clicked() {
                                    open_accounts = true;
                                    close_pop = true;
                                }
                                if ui.small_button("Salin Diagnostik").clicked() {
                                    let diag = format!(
                                        "WahaDesk v0.2.0 | health={:?} | remote={} | accounts={}",
                                        self.engine_health,
                                        self.engine_capabilities.remote_waha,
                                        self.accounts.len()
                                    );
                                    ctx.copy_text(diag);
                                    self.banner_info =
                                        Some("Log diagnostik tersensor disalin.".into());
                                    close_pop = true;
                                }
                            });
                        });
                    if ui.input(|i| i.key_pressed(egui::Key::Escape))
                        || popover_outside_click_closes(
                            self.profile_popover_opened_at,
                            ui.input(|i| i.time),
                            ui.input(|i| i.pointer.any_click()),
                            resp.response.rect.contains(
                                ui.input(|i| i.pointer.interact_pos().unwrap_or_default()),
                            ),
                        )
                    {
                        close_pop = true;
                    }
                });
            if let Some(aid) = switch_acc.filter(|_| !profile_closing) {
                self.selected_account_id = Some(aid.clone());
                self.selected_chat_id = None;
                // Cache per chat_id tidak boleh bocor antar-akun.
                self.messages_cache.clear();
                self.clear_active_messages();
                self.selected_label = None;
                self.label_filter_open = false;
                self.search_query.clear();
                self.search_results.clear();
                // send_cmd SelectAccount memuat ulang label akun baru.
                self.send_cmd(AppCommand::SelectAccount { account_id: aid });
            }
            if open_accounts && !profile_closing {
                self.nav_tab = NavTab::Settings;
                self.settings_section = SettingsSection::AccountsAndDevices;
            }
            if close_pop {
                self.profile_popover_open = false;
            }
        }

        // Screen 12: Menu Opsi Chat Popover (248px, #232626) — ZERO dummy Notify actions (F6-07)
        // Sasaran menu bisa chat di daftar yang belum dibuka (chevron/
        // klik-kanan); status menu dibaca dari chat sasaran itu.
        let menu_target_id = self
            .chat_options_target
            .clone()
            .or_else(|| self.selected_chat_id.clone());
        let menu_target_chat = menu_target_id
            .as_deref()
            .and_then(|id| self.chats.iter().find(|c| c.chat_id == id));
        let is_group_chat = menu_target_id
            .as_deref()
            .map(|id| id.ends_with("@g.us"))
            .unwrap_or(false);
        let is_channel_chat = menu_target_chat.map(|c| c.is_channel).unwrap_or(false)
            || menu_target_id
                .as_deref()
                .map(|id| id.ends_with("@newsletter"))
                .unwrap_or(false);
        let is_fav_chat = menu_target_chat.map(|c| c.is_favorite).unwrap_or(false)
            || menu_target_id
                .as_deref()
                .map(|id| self.favorite_chats.contains(id))
                .unwrap_or(false);
        let is_muted_chat = menu_target_chat
            .map(|c| {
                is_muted_at(c.muted_until, Local::now().timestamp())
                    || (c.muted_until.is_none() && self.muted_chats.contains(&c.chat_id))
            })
            .unwrap_or(false);
        let is_locked_chat = menu_target_chat.map(|c| c.is_locked).unwrap_or(false);
        let is_archived_chat = menu_target_chat.map(|c| c.is_archived).unwrap_or(false);
        let is_pinned_chat = menu_target_chat.map(|c| c.is_pinned).unwrap_or(false);
        let assigned_lbls = menu_target_id
            .as_deref()
            .and_then(|id| self.chat_labels.get(id))
            .cloned();
        let menu_act = crate::ui::overlays::render_chat_options_popover(
            ctx,
            &mut self.chat_options_open,
            &mut self.chat_menu_sub,
            self.chat_options_anchor,
            self.chat_options_opened_at,
            is_group_chat,
            is_channel_chat,
            is_fav_chat,
            is_archived_chat,
            is_pinned_chat,
            is_muted_chat,
            is_locked_chat,
            self.feature_flags.assistant,
            &self.labels,
            assigned_lbls.as_ref(),
            // WAHA Remote: pin/mute hanya lokal -> label menu jujur.
            self.engine_capabilities.remote_waha,
        );
        self.apply_chat_menu_action(menu_act);

        // Screen 13: Filter Daftar & Label Dropdown (224px, #232626) with live counts & "+ Daftar baru" (F6-08)
        match crate::ui::overlays::render_label_filter_dropdown(
            ctx,
            &mut self.label_filter_open,
            self.label_filter_anchor,
            self.label_filter_opened_at,
            self.selected_label.as_deref(),
            &self.labels,
            &self.chat_labels,
        ) {
            crate::ui::overlays::LabelDropdownAction::SelectLabel(opt) => {
                self.selected_label = opt;
            }
            crate::ui::overlays::LabelDropdownAction::OpenCreateLabel => {
                self.create_label_dlg.open = true;
            }
            crate::ui::overlays::LabelDropdownAction::None => {}
        }

        // F6-08: "+ Daftar baru" persistent modal
        if let Some((lbl_name, lbl_color)) =
            crate::ui::overlays::render_create_label_dialog(ctx, &mut self.create_label_dlg)
        {
            if let Some(acc_id) = self.selected_account_id.clone() {
                self.send_cmd(AppCommand::CreateLabel {
                    account_id: acc_id,
                    name: lbl_name,
                    color_hex: lbl_color,
                });
            }
        }

        // F6-09 (L27): Create / Change Argon2id PIN Dialog
        if let crate::pin_lock::PinDialogAction::Saved {
            new_hash,
            pending_lock_chat_id,
        } = crate::pin_lock::render_pin_setup_dialog(
            ctx,
            &mut self.pin_dialog,
            self.local_pin_hash.as_deref(),
        ) {
            self.local_pin_hash = Some(new_hash.clone());
            self.send_cmd(AppCommand::SaveSetting {
                key: "local_pin_hash".into(),
                value: new_hash,
            });
            if let (Some(acc_id), Some(cid)) =
                (self.selected_account_id.clone(), pending_lock_chat_id)
            {
                if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == cid) {
                    c.is_locked = true;
                }
                self.unlocked_chats.remove(&cid);
                self.send_cmd(AppCommand::SetChatLocked {
                    account_id: acc_id,
                    chat_id: cid,
                    locked: true,
                });
                self.banner_info = Some("PIN disimpan dan obrolan dikunci.".into());
            } else {
                self.banner_info = Some("PIN kunci obrolan berhasil diperbarui.".into());
            }
        }

        // F6-07: Confirm Clear Chat modal (clearly states local-only vs phone!)
        if let Some(cid) = self.confirm_clear_chat_id.clone() {
            egui::Window::new("Bersihkan Obrolan?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(theme::rich_regular(
                        "Tindakan ini hanya menghapus salinan pesan lokal di komputer ini. Pesan di ponsel Anda tidak ikut terhapus.",
                        13.0,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            self.confirm_clear_chat_id = None;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Ya, Bersihkan Lokal").clicked() {
                                if let Some(acc_id) = self.selected_account_id.clone() {
                                    self.send_cmd(AppCommand::ClearChatMessages {
                                        account_id: acc_id,
                                        chat_id: cid,
                                    });
                                }
                                self.confirm_clear_chat_id = None;
                            }
                        });
                    });
                });
        }

        // F6-07: Confirm Leave Group modal
        self.render_groups_admin_overlays(ctx);
        if let Some(gid) = self.confirm_leave_group_id.clone() {
            egui::Window::new("Keluar dari Grup?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(theme::rich_regular(
                        "Anda akan keluar dari grup ini di WhatsApp. Anda tidak akan menerima pesan baru dari grup ini lagi.",
                        13.0,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            self.confirm_leave_group_id = None;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let leave_btn = egui::Button::new(theme::rich_semibold(
                                "Keluar dari Grup",
                                13.0,
                                egui::Color32::WHITE,
                            ))
                            .fill(theme::ACCENT_DANGER);
                            if ui.add(leave_btn).clicked() {
                                if let Some(acc_id) = self.selected_account_id.clone() {
                                    self.send_cmd(AppCommand::LeaveGroup {
                                        account_id: acc_id,
                                        group_jid: gid,
                                    });
                                }
                                self.confirm_leave_group_id = None;
                            }
                        });
                    });
                });
        }

        // Konfirmasi Keluar (logout + hapus cache akun) dari menu sidebar.
        if let Some(acc_id) = self.confirm_logout_account_id.clone() {
            egui::Window::new("Keluar dari Akun?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(theme::rich_regular(
                        "Anda akan keluar dari akun ini dan cache lokal akun ini (pesan & media tersimpan) akan dihapus dari komputer ini. Tindakan ini tidak bisa dibatalkan.",
                        13.0,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            self.confirm_logout_account_id = None;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let logout_btn = egui::Button::new(theme::rich_semibold(
                                "Ya, Keluar",
                                13.0,
                                egui::Color32::WHITE,
                            ))
                            .fill(theme::ACCENT_DANGER);
                            if ui.add(logout_btn).clicked() {
                                self.send_cmd(AppCommand::LogoutAccount {
                                    account_id: acc_id,
                                });
                                self.confirm_logout_account_id = None;
                            }
                        });
                    });
                });
        }

        // Screen 9: Status Viewer Fullscreen Overlay (#0B0C0C) — F6-03
        match crate::ui::status_view::render_status_viewer_overlay(
            ctx,
            &mut self.statuses,
            &mut self.active_status_idx,
            &self.media_textures,
            &self.avatar_textures,
            &mut self.status_reply_draft,
            &mut self.status_viewer_ui,
        ) {
            crate::ui::status_view::StatusViewerAction::OpenMedia { status_id } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::FetchMedia {
                        account_id: acc_id,
                        message_id: status_id,
                        open_after: true,
                        thumb_only: false,
                    });
                }
            }
            crate::ui::status_view::StatusViewerAction::SendReply {
                sender_jid,
                sender_name,
                text,
            } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    if !sender_jid.is_empty() {
                        let is_demo = matches!(self.runtime, AppRuntime::Demo(_));
                        self.pending_status_dm =
                            Some((sender_jid.clone(), sender_name.clone(), false));
                        self.send_cmd(AppCommand::SendMessage {
                            account_id: acc_id,
                            chat_id: sender_jid,
                            text,
                            reply_to: None,
                        });
                        if is_demo {
                            self.pending_status_dm = None;
                            self.banner_info = Some(format!(
                                "Balasan status terkirim ke {sender_name} (mode demo)."
                            ));
                        }
                    }
                }
            }
            crate::ui::status_view::StatusViewerAction::SendHeartReaction {
                sender_jid,
                sender_name,
            } => {
                // Jujur: ini DM berisi hati, BUKAN reaksi status
                // (WAHA tidak menyediakan reaksi status di sini).
                if let Some(acc_id) = self.selected_account_id.clone() {
                    if !sender_jid.is_empty() {
                        let is_demo = matches!(self.runtime, AppRuntime::Demo(_));
                        self.pending_status_dm =
                            Some((sender_jid.clone(), sender_name.clone(), true));
                        self.send_cmd(AppCommand::SendMessage {
                            account_id: acc_id,
                            chat_id: sender_jid,
                            text: "❤️".to_string(),
                            reply_to: None,
                        });
                        if is_demo {
                            self.pending_status_dm = None;
                            self.banner_info = Some(format!(
                                "Pesan hati terkirim ke {sender_name} (mode demo, bukan reaksi status)."
                            ));
                        }
                    }
                }
            }
            crate::ui::status_view::StatusViewerAction::None => {}
        }

        // Media Hub berlingkup chat terkunci yang belum dibuka PIN-nya
        // ditutup paksa (hub global tetap mengecualikan chat terkunci).
        if self.media_hub_open
            && self
                .media_hub_scope_chat_id
                .as_deref()
                .map(|id| self.chat_locked_behind_pin(id))
                .unwrap_or(false)
        {
            self.media_hub_open = false;
            self.banner_info = Some("Obrolan terkunci. Masukkan PIN terlebih dahulu.".into());
        }

        // Screens 14, 15, 16: Media Hub Modal (F7-01..F7-06)
        let hub_scope_title = match self.media_hub_scope_chat_id.as_deref() {
            Some(cid) => self
                .chats
                .iter()
                .find(|c| c.chat_id == cid)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| cid.to_string()),
            None => "Semua obrolan".to_string(),
        };
        let hub_scope_opt = self.media_hub_scope_chat_id.clone();
        match crate::ui::media_hub::render_media_hub_modal(
            ctx,
            &mut self.media_hub_open,
            &mut self.media_hub_tab,
            hub_scope_opt.as_deref(),
            &hub_scope_title,
            &self.media_hub_items,
            &self.media_textures,
            &mut self.media_hub_ui,
        ) {
            crate::ui::media_hub::MediaHubAction::Reload {
                tab,
                query,
                sort,
                cursor_ts,
            } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::LoadMediaHub {
                        account_id: acc_id,
                        chat_id: hub_scope_opt,
                        tab,
                        query,
                        sort,
                        cursor_ts,
                    });
                } else {
                    self.banner_error =
                        Some("Tidak ada akun terpilih; Media Hub tidak dapat dimuat.".into());
                }
            }
            crate::ui::media_hub::MediaHubAction::OpenLocalFile(path) => {
                let pb = PathBuf::from(&path);
                let kind = crate::ui::media_viewer::MediaKind::from_path(
                    &pb,
                    crate::ui::media_viewer::MediaKind::Other,
                );
                if kind.is_visual() {
                    let name = pb
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Media")
                        .to_string();
                    self.media_viewer
                        .open_media_kind(ctx, pb, name, String::new(), kind, None);
                } else if crate::ui::message_bubble::is_dangerous_executable_ext(&path) {
                    self.dangerous_file_warning = Some(path);
                } else if let Err(e) = open::that(&path) {
                    self.banner_error = Some(format!(
                        "Gagal membuka file eksternal: {e}. Berkas tersimpan di {path}"
                    ));
                }
            }
            crate::ui::media_hub::MediaHubAction::SaveAsFile {
                source_path,
                suggested_name,
            } => {
                if let Some(dst) = rfd::FileDialog::new()
                    .set_file_name(&suggested_name)
                    .save_file()
                {
                    if let Err(e) = std::fs::copy(&source_path, &dst) {
                        self.banner_error = Some(format!("Gagal menyimpan berkas: {e}"));
                    } else {
                        self.banner_info = Some(format!("Berkas disimpan ke {}", dst.display()));
                    }
                }
            }
            crate::ui::media_hub::MediaHubAction::ShowInFolder(path) => {
                if let Some(parent) = PathBuf::from(&path).parent() {
                    let _ = open::that(parent);
                }
            }
            crate::ui::media_hub::MediaHubAction::OpenUrl(url) => {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            crate::ui::media_hub::MediaHubAction::CopyText(txt) => {
                ctx.copy_text(txt);
                self.banner_info = Some("Disalin ke clipboard.".into());
            }
            crate::ui::media_hub::MediaHubAction::JumpToMessage {
                chat_id,
                message_id,
            } => {
                if self.chat_locked_behind_pin(&chat_id) {
                    self.banner_info =
                        Some("Obrolan terkunci. Masukkan PIN terlebih dahulu.".into());
                } else {
                    let now_secs = ctx.input(|i| i.time);
                    let focused = ctx.input(|i| i.focused);
                    self.media_hub_open = false;
                    if self.selected_chat_id.as_deref() != Some(chat_id.as_str()) {
                        self.open_chat(chat_id, focused);
                    }
                    self.scroll_to_message_id = Some(message_id.clone());
                    self.highlighted_message_id = Some((message_id, now_secs));
                }
            }
            crate::ui::media_hub::MediaHubAction::ExportSelected(picked) => {
                let summary: String = picked
                    .iter()
                    .map(|p| {
                        format!(
                            "[{}] {} ({})",
                            p.chat_name,
                            p.file_name.as_deref().unwrap_or(&p.body),
                            p.msg_type
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                ctx.copy_text(summary);
                self.banner_info = Some(format!(
                    "{} item disalin sebagai daftar ke clipboard (bukan ekspor berkas).",
                    picked.len()
                ));
            }
            crate::ui::media_hub::MediaHubAction::DangerousFileBlocked(fname) => {
                self.dangerous_file_warning = Some(fname);
            }
            crate::ui::media_hub::MediaHubAction::FetchMediaIfMissing { message_id } => {
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::FetchMedia {
                        account_id: acc_id,
                        message_id,
                        open_after: true,
                        thumb_only: false,
                    });
                }
            }
            crate::ui::media_hub::MediaHubAction::None => {}
        }

        // In-App Photo Lightbox & Native Video Player (zero external media player popup)
        self.media_viewer.render(ctx);

        if let Some(warn_file) = self.dangerous_file_warning.clone() {
            egui::Window::new("Peringatan File Eksekusi")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(theme::rich_semibold(
                        "File ini berpotensi berbahaya dan diblokir dari buka otomatis.",
                        14.0,
                        theme::ACCENT_DANGER,
                    ));
                    ui.add_space(6.0);
                    ui.label(theme::rich_regular(
                        format!("Berkas: {warn_file}"),
                        12.5,
                        theme::TEXT_PRIMARY,
                    ));
                    ui.label(theme::rich_regular(
                        "WahaDesk tidak pernah menjalankan file .exe, .bat, .ps1, .js, atau skrip sejenis secara otomatis. Periksa sumbernya terlebih dahulu sebelum membukanya secara manual di File Explorer.",
                        12.0,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(10.0);
                    if ui.button("Mengerti, Tutup").clicked() {
                        self.dangerous_file_warning = None;
                    }
                });
        }

        if self.ban_info_modal_open {
            egui::Window::new("Pembatasan Akun Sementara")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(theme::rich_semibold(
                        "Akun WhatsApp dibatasi sementara",
                        14.5,
                        theme::ACCENT_DANGER,
                    ));
                    ui.add_space(6.0);
                    ui.label(theme::rich_regular(
                        "WahaDesk adalah klien tidak resmi. Hindari pengiriman pesan massal atau cepat berulang. Tunggu hingga masa pembatasan berakhir, lalu tautkan ulang perangkat bila diminta.",
                        12.5,
                        theme::TEXT_SECONDARY,
                    ));
                    ui.add_space(10.0);
                    if ui.button("Tutup").clicked() {
                        self.ban_info_modal_open = false;
                    }
                });
        }

        if self.confirm_wipe_all {
            egui::Window::new("Konfirmasi Putuskan & Hapus Semua Data (FR-017)")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Tindakan ini akan menghapus seluruh cache pesan lokal, media, sesi WhatsApp lokal, dan API key di OS Keyring.");
                    ui.horizontal(|ui| {
                        if ui.button("Ya, Hapus Semua Data Lokal").clicked() {
                            for inst in self.instances.clone() {
                                self.send_cmd(AppCommand::WipeInstance {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoScreen;

    #[test]
    fn demo_app_initializes_and_handles_send_without_worker() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        assert!(!app.bootstrapping);
        assert!(app.selected_chat_id.is_some());
        let before = app.messages.len();

        app.composer_text = "Tes kirim di mode demo".to_string();
        app.trigger_send();

        assert!(!app.sending_in_flight);
        assert!(app.composer_text.is_empty());
        assert_eq!(app.messages.len(), before + 1);
        assert_eq!(
            app.messages.last().map(|m| m.body.as_str()),
            Some("Tes kirim di mode demo")
        );
    }

    #[test]
    fn demo_app_switches_screens_cleanly() {
        let ctx = egui::Context::default();
        let login_app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Login));
        assert!(login_app.explicit_qr_mode);
        assert!(login_app.qr_texture.is_some());

        let loading_app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Loading));
        assert!(loading_app.bootstrapping);

        let hub_app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::MediaHubDokumen));
        assert!(hub_app.media_hub_open);
        assert_eq!(hub_app.media_hub_tab, MediaHubTab::Documents);
    }

    #[test]
    fn f3_05_stay_logged_in_false_clears_session_on_exit() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        assert!(app.stay_logged_in);
        assert!(!app.handle_exit_cleanup());
        assert!(!app.chats.is_empty());

        app.stay_logged_in = false;
        assert!(app.handle_exit_cleanup());
        assert!(app.selected_account_id.is_none());
        assert!(app.chats.is_empty());
        assert!(app.messages.is_empty());
    }

    #[test]
    fn demo_all_screens_render_headless_without_panic() {
        let screens = [
            DemoScreen::Login,
            DemoScreen::FilterGrup,
            DemoScreen::Chat,
            DemoScreen::InfoGrup,
            DemoScreen::Loading,
            DemoScreen::Komunitas,
            DemoScreen::Diarsipkan,
            DemoScreen::Status,
            DemoScreen::StatusViewer,
            DemoScreen::CariPesan,
            DemoScreen::Kalender,
            DemoScreen::MenuOpsi,
            DemoScreen::FilterLabel,
            DemoScreen::MediaHubMedia,
            DemoScreen::MediaHubDokumen,
            DemoScreen::MediaHubTautan,
            DemoScreen::Settings,
            DemoScreen::IconSheet,
            DemoScreen::StatusBanner,
            DemoScreen::MediaPreview,
            DemoScreen::Channels,
        ];
        for screen in screens {
            let ctx = egui::Context::default();
            crate::theme::configure_fonts(&ctx);
            crate::theme::apply_figcraft_dark_theme(&ctx);
            let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(screen));
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1440.0, 900.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| {
                app.render_ui(ctx);
            });
            assert!(
                !output.shapes.is_empty(),
                "Demo screen {screen:?} produced zero egui paint shapes"
            );
        }
    }

    #[test]
    fn g5_idle_demo_chat_requests_no_repaint() {
        // Bukti idle: setelah animasi masuk selesai, frame demo chat
        // tidak meminta repaint sama sekali (repaint_delay = MAX),
        // jadi CPU idle ~0. Situs repaint berkala hanya aktif saat
        // mengetik/merekam/status berjalan.
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        crate::theme::apply_figcraft_dark_theme(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        let mut last_delay = std::time::Duration::ZERO;
        for t in [0.0, 0.3, 0.6, 1.0, 2.0, 3.0] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1440.0, 900.0),
                )),
                time: Some(t),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| app.render_ui(ctx));
            last_delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert_eq!(
            last_delay,
            std::time::Duration::MAX,
            "frame idle masih meminta repaint setelah {last_delay:?}"
        );
    }

    #[test]
    fn g5_compact_and_overlay_layouts_render_headless() {
        // 900x580: drawer overlay; 720x520: satu panel daftar lalu
        // percakapan. Semua harus menghasilkan shape tanpa panik.
        for (screen, w, h, compact_conv) in [
            (DemoScreen::InfoGrup, 900.0, 580.0, false),
            (DemoScreen::Chat, 900.0, 580.0, false),
            (DemoScreen::Chat, 720.0, 520.0, false),
            (DemoScreen::Chat, 720.0, 520.0, true),
            (DemoScreen::Settings, 720.0, 520.0, false),
        ] {
            let ctx = egui::Context::default();
            crate::theme::configure_fonts(&ctx);
            crate::theme::apply_figcraft_dark_theme(&ctx);
            let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(screen));
            app.compact_show_conversation = compact_conv;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(w, h),
                )),
                time: Some(1.0),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| app.render_ui(ctx));
            assert!(
                !output.shapes.is_empty(),
                "{screen:?} {w}x{h} compact_conv={compact_conv} tanpa shape"
            );
        }
    }

    #[test]
    fn f4_read_receipt_never_sent_when_window_unfocused_or_locked() {
        assert!(!WahaDeskApp::should_send_read_receipt(false, true, false));
        assert!(!WahaDeskApp::should_send_read_receipt(true, true, true));
        assert!(!WahaDeskApp::should_send_read_receipt(true, false, false));
        assert!(WahaDeskApp::should_send_read_receipt(true, true, false));
    }

    #[test]
    fn f4_per_chat_drafts_persist_across_chat_switches() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let first_chat = app.selected_chat_id.clone().unwrap();
        let second_chat = app
            .chats
            .iter()
            .find(|c| c.chat_id != first_chat && !c.is_archived)
            .unwrap()
            .chat_id
            .clone();

        app.composer_text = "Draf belum terkirim di chat pertama".to_string();
        app.open_chat(second_chat.clone(), true);
        assert_eq!(app.composer_text, "");

        app.composer_text = "Draf di chat kedua".to_string();
        app.open_chat(first_chat, true);
        assert_eq!(app.composer_text, "Draf belum terkirim di chat pertama");

        app.open_chat(second_chat, true);
        assert_eq!(app.composer_text, "Draf di chat kedua");
    }

    #[test]
    fn f4_5000_chats_virtualized_renders_within_frame_budget() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        crate::theme::apply_figcraft_dark_theme(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        app.chats = crate::demo::generate_bulk_demo_chats(5_000);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        // Warmup frame (font/icon atlas)
        let _ = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        // Timed virtualized frame
        let t0 = std::time::Instant::now();
        let out = ctx.run(raw, |ctx| app.render_ui(ctx));
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!out.shapes.is_empty());
        // Debug build generous bound (50ms); release easily < 4ms (< 16.6ms 60fps budget)
        assert!(
            elapsed_ms < 150.0,
            "5,000-chat virtualized render took too long: {elapsed_ms:.2} ms"
        );
    }

    #[test]
    fn f4_all_status_banner_variants_render_in_demo() {
        let variants = [
            EngineHealth::Connecting,
            EngineHealth::Reconnecting {
                attempt: 3,
                next_in_s: 4,
            },
            EngineHealth::Syncing {
                progress_pct: Some(55),
            },
            EngineHealth::Offline,
            EngineHealth::LoggedOut,
            EngineHealth::TemporaryBan { until: None },
            EngineHealth::EngineCrashed,
        ];
        for health in variants {
            let ctx = egui::Context::default();
            crate::theme::configure_fonts(&ctx);
            crate::theme::apply_figcraft_dark_theme(&ctx);
            let mut app =
                WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::StatusBanner));
            app.engine_health = health;
            app.unhealthy_since = Some(-10.0);
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1440.0, 900.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| app.render_ui(ctx));
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn f5_group_info_communities_and_archived_views_use_real_metadata_and_unarchive() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        crate::theme::apply_figcraft_dark_theme(&ctx);

        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::InfoGrup));
        let grup_demo_id = app.selected_chat_id.clone().unwrap();
        let meta = app
            .group_metadata
            .get(&grup_demo_id)
            .expect("group metadata must be populated");
        assert!(meta.members.len() >= 8);
        assert!(meta.members.iter().any(|m| m.is_admin));
        assert!(meta.community_name.is_some());

        // Test 1:1 contact info drawer mode renders cleanly too
        let budi_id = app
            .chats
            .iter()
            .find(|c| c.chat_id.ends_with("@s.whatsapp.net"))
            .unwrap()
            .chat_id
            .clone();
        app.open_chat(budi_id, true);
        app.right_drawer = RightDrawerMode::GroupInfo;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let out_1to1 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_1to1.shapes.is_empty());

        // Test Archived view + unarchive command
        let archived_id = app
            .chats
            .iter()
            .find(|c| c.is_archived)
            .unwrap()
            .chat_id
            .clone();
        app.nav_tab = NavTab::Archived;
        let out_arch = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_arch.shapes.is_empty());
        app.send_cmd(AppCommand::SetChatArchived {
            account_id: crate::demo::DEMO_ACCOUNT_ID.into(),
            chat_id: archived_id.clone(),
            archived: false,
        });
        assert!(
            !app.chats
                .iter()
                .find(|c| c.chat_id == archived_id)
                .unwrap()
                .is_archived
        );

        // Test Communities list & detail views
        app.nav_tab = NavTab::Communities;
        app.selected_community_jid = None;
        let out_comm_list = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_comm_list.shapes.is_empty());
        app.selected_community_jid = app.communities.first().map(|c| c.jid.clone());
        let out_comm_det = ctx.run(raw, |ctx| app.render_ui(ctx));
        assert!(!out_comm_det.shapes.is_empty());
    }

    #[test]
    fn f6_every_chat_menu_action_and_label_creation_works_with_zero_dummy_notify() {
        use crate::ui::overlays::ChatMenuAction;
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let cid = app.selected_chat_id.clone().unwrap();

        app.apply_chat_menu_action(ChatMenuAction::OpenGroupInfo);
        assert_eq!(app.right_drawer, RightDrawerMode::GroupInfo);

        app.apply_chat_menu_action(ChatMenuAction::OpenSearch);
        assert_eq!(app.right_drawer, RightDrawerMode::SearchMessages);

        app.apply_chat_menu_action(ChatMenuAction::OpenMediaHub);
        assert!(app.media_hub_open);
        assert_eq!(app.media_hub_scope_chat_id.as_deref(), Some(cid.as_str()));

        app.apply_chat_menu_action(ChatMenuAction::EnterSelectMessages);
        assert!(app.selection_mode);

        // Mute for forever -> then unmute
        app.apply_chat_menu_action(ChatMenuAction::MuteFor(Some(-1)));
        assert!(app.muted_chats.contains(&cid));
        assert_eq!(
            app.chats
                .iter()
                .find(|c| c.chat_id == cid)
                .unwrap()
                .muted_until,
            Some(-1)
        );
        app.apply_chat_menu_action(ChatMenuAction::MuteFor(None));
        assert!(!app.muted_chats.contains(&cid));

        // Lock without PIN opens L27 PIN creation dialog; with Argon2id PIN locks immediately
        app.apply_chat_menu_action(ChatMenuAction::ToggleLockChat);
        assert!(app.pin_dialog.open);
        app.local_pin_hash = Some(crate::pin_lock::hash_pin_argon2id("7391").unwrap());
        app.pin_dialog.open = false;
        app.apply_chat_menu_action(ChatMenuAction::ToggleLockChat);
        assert!(
            app.chats
                .iter()
                .find(|c| c.chat_id == cid)
                .unwrap()
                .is_locked
        );

        // Theme cycle
        let prev_theme = app.chat_theme_idx;
        app.apply_chat_menu_action(ChatMenuAction::CycleChatTheme);
        assert_ne!(app.chat_theme_idx, prev_theme);

        // Favorite toggle (keputusan dari DB atau set lokal)
        let was_fav = app.favorite_chats.contains(&cid)
            || app.chats.iter().any(|c| c.chat_id == cid && c.is_favorite);
        app.apply_chat_menu_action(ChatMenuAction::ToggleFavorite);
        assert_ne!(app.favorite_chats.contains(&cid), was_fav);

        // Arsip + semat dari menu opsi chat
        let was_archived = app
            .chats
            .iter()
            .find(|c| c.chat_id == cid)
            .unwrap()
            .is_archived;
        app.apply_chat_menu_action(ChatMenuAction::ToggleArchive);
        assert_ne!(
            app.chats
                .iter()
                .find(|c| c.chat_id == cid)
                .unwrap()
                .is_archived,
            was_archived
        );
        app.apply_chat_menu_action(ChatMenuAction::ToggleArchive);
        let was_pinned = app
            .chats
            .iter()
            .find(|c| c.chat_id == cid)
            .unwrap()
            .is_pinned;
        app.apply_chat_menu_action(ChatMenuAction::TogglePinned);
        assert_ne!(
            app.chats
                .iter()
                .find(|c| c.chat_id == cid)
                .unwrap()
                .is_pinned,
            was_pinned
        );
        app.apply_chat_menu_action(ChatMenuAction::TogglePinned);

        // Create new label + assign to chat
        let lbl_before = app.labels.len();
        app.send_cmd(AppCommand::CreateLabel {
            account_id: crate::demo::DEMO_ACCOUNT_ID.into(),
            name: "Klien VIP".into(),
            color_hex: "#21C063".into(),
        });
        assert_eq!(app.labels.len(), lbl_before + 1);
        let new_lbl_id = app.labels.last().unwrap().id.clone();
        app.apply_chat_menu_action(ChatMenuAction::ToggleChatLabel(new_lbl_id));
        assert!(app
            .chat_labels
            .get(&cid)
            .map(|s| s.contains("Klien VIP"))
            .unwrap_or(false));

        // Chat masih terkunci & belum dibuka: aksi isi terlarang.
        app.apply_chat_menu_action(ChatMenuAction::RequestClearChat);
        assert!(app.confirm_clear_chat_id.is_none());
        app.unlocked_chats.insert(cid.clone());

        // Clear chat confirmation & Leave group confirmation
        app.apply_chat_menu_action(ChatMenuAction::RequestClearChat);
        assert_eq!(app.confirm_clear_chat_id.as_deref(), Some(cid.as_str()));
        app.apply_chat_menu_action(ChatMenuAction::RequestLeaveGroup);
        assert_eq!(app.confirm_leave_group_id.as_deref(), Some(cid.as_str()));

        // Close chat
        app.apply_chat_menu_action(ChatMenuAction::CloseChat);
        assert!(app.selected_chat_id.is_none());
    }

    #[test]
    fn menu_target_locked_chat_cannot_unlock_or_peek_without_pin() {
        use crate::ui::overlays::ChatMenuAction;
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let selected_before = app.selected_chat_id.clone();
        // Sasaran menu = chat lain di daftar (chevron/klik-kanan).
        let target = app
            .chats
            .iter()
            .find(|c| Some(c.chat_id.as_str()) != selected_before.as_deref() && !c.is_archived)
            .unwrap()
            .chat_id
            .clone();
        if let Some(c) = app.chats.iter_mut().find(|c| c.chat_id == target) {
            c.is_locked = true;
            c.is_favorite = true;
            c.unread_count = 3;
        }
        app.favorite_chats.clear();
        app.chat_options_target = Some(target.clone());

        // Info/cari/media/clear terlarang sebelum PIN dibuka.
        app.apply_chat_menu_action(ChatMenuAction::OpenSearch);
        assert_eq!(app.right_drawer, RightDrawerMode::None);
        app.apply_chat_menu_action(ChatMenuAction::OpenMediaHub);
        assert!(!app.media_hub_open);
        app.apply_chat_menu_action(ChatMenuAction::RequestClearChat);
        assert!(app.confirm_clear_chat_id.is_none());
        // Menu tidak membuka chat sasaran / menandai terbaca.
        assert_eq!(app.selected_chat_id, selected_before);
        assert_eq!(
            app.chats
                .iter()
                .find(|c| c.chat_id == target)
                .unwrap()
                .unread_count,
            3
        );

        // Favorit: DB true walau set kosong -> toggle mematikan, bukan menyalakan.
        app.apply_chat_menu_action(ChatMenuAction::ToggleFavorite);
        assert!(
            !app.chats
                .iter()
                .find(|c| c.chat_id == target)
                .unwrap()
                .is_favorite
        );
        assert!(!app.favorite_chats.contains(&target));

        // ToggleLock dari menu tidak membuka kunci; membuka gerbang PIN.
        app.apply_chat_menu_action(ChatMenuAction::ToggleLockChat);
        assert!(
            app.chats
                .iter()
                .find(|c| c.chat_id == target)
                .unwrap()
                .is_locked
        );
        assert_eq!(app.selected_chat_id.as_deref(), Some(target.as_str()));
        assert!(!app.unlocked_chats.contains(&target));
    }

    #[test]
    fn send_message_menu_opens_target_chat_not_selected() {
        use crate::ui::overlays::ChatMenuAction;
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let selected_before = app.selected_chat_id.clone().unwrap();
        let target = app
            .chats
            .iter()
            .find(|c| c.chat_id != selected_before && !c.is_archived)
            .unwrap()
            .chat_id
            .clone();
        app.chat_options_target = Some(target.clone());
        app.apply_chat_menu_action(ChatMenuAction::SendMessage);
        assert_eq!(app.selected_chat_id.as_deref(), Some(target.as_str()));
        assert!(app.focus_composer);
        assert!(matches!(app.nav_tab, NavTab::Chats));
    }

    #[test]
    fn open_or_start_dm_creates_chat_for_member_and_rejects_names() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        assert!(app.open_or_start_dm("123456789012345@lid", "Anggota Uji"));
        assert_eq!(app.selected_chat_id.as_deref(), Some("123456789012345@lid"));
        let chat = app
            .chats
            .iter()
            .find(|c| c.chat_id == "123456789012345@lid")
            .unwrap();
        assert_eq!(chat.name, "Anggota Uji");
        assert!(app.focus_composer);
        let count = app.chats.len();
        assert!(app.open_or_start_dm("123456789012345@lid", "Anggota Uji"));
        assert_eq!(app.chats.len(), count);
        assert!(!app.open_or_start_dm("Anggota Uji", "Anggota Uji"));
        assert_eq!(app.selected_chat_id.as_deref(), Some("123456789012345@lid"));
        assert!(!app.open_or_start_dm("120363000000000000@g.us", "Grup"));
    }

    #[test]
    fn hydrate_chat_flags_reads_favorite_and_mute_from_chats() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let cid = app.chats[0].chat_id.clone();
        app.chats[0].is_favorite = true;
        app.chats[0].muted_until = Some(-1);
        app.favorite_chats.clear();
        app.muted_chats.clear();
        app.hydrate_chat_flags();
        assert!(app.favorite_chats.contains(&cid));
        assert!(app.muted_chats.contains(&cid));
    }

    #[test]
    fn f9_assistant_ui_l18_l21_writing_help_and_approval_card_render_cleanly() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        crate::theme::apply_figcraft_dark_theme(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        // D2: Assistant MUST be disabled by default
        assert!(!app.feature_flags.assistant);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };

        // Enable Assistant & render L18/L19/L20 settings subtabs
        app.feature_flags.assistant = true;
        app.assistant_ui.policy.assistant_enabled = true;
        app.nav_tab = NavTab::Settings;
        app.settings_section = SettingsSection::Assistant;
        for st in [
            crate::ui::assistant::AssistantSettingsSubtab::Provider,
            crate::ui::assistant::AssistantSettingsSubtab::Tools,
            crate::ui::assistant::AssistantSettingsSubtab::PrivacyAndAudit,
        ] {
            app.assistant_ui.subtab = st;
            let out = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
            assert!(!out.shapes.is_empty());
        }

        // Render L21 Assistant panel with a pending F9-S03 Approval Card (with hidden char!)
        app.nav_tab = NavTab::Assistant;
        app.assistant_ui.policy.mark_tainted(true);
        let appr = app.assistant_ui.policy.build_approval_request(
            "appr-1",
            "send_message",
            "Joko Contoh",
            "+62 800-0000-0006",
            "628000000006@s.whatsapp.net",
            "Halo\u{200B} Budi",
            Some("Komunitas Demo".into()),
            serde_json::json!({"chat_id":"628000000006@s.whatsapp.net","body":"Halo Budi"}),
        );
        assert!(appr.has_hidden_chars);
        app.assistant_ui.pending_approvals.push(appr);
        let out_l21 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_l21.shapes.is_empty());

        // U6 Writing Help rewrites draft locally and NEVER sends automatically
        let before_msgs = app.messages.len();
        let polished = crate::ui::assistant::writing_help::apply_local_writing_help(
            "halo pak budi",
            crate::ui::assistant::writing_help::WritingHelpMode::Polite,
        );
        assert!(polished.contains("Terima kasih"));
        assert_eq!(app.messages.len(), before_msgs);
    }

    #[test]
    fn f10_calls_ui_l22_l25_and_mini_strip_render_cleanly() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        crate::theme::apply_figcraft_dark_theme(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        // §3.6: Calls MUST default OFF
        assert!(!app.feature_flags.calls_audio);
        assert!(!app.feature_flags.calls_video);
        assert!(!app.feature_flags.calls_group);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };

        // Enable 1:1 audio + video calls and render L22 Call History
        app.feature_flags.calls_audio = true;
        app.feature_flags.calls_video = true;
        app.engine_capabilities.calls_audio_1to1 = true;
        app.engine_capabilities.calls_video_1to1 = true;
        app.sync_calls_policy();
        app.nav_tab = NavTab::Calls;
        let out_l22 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_l22.shapes.is_empty());

        // Render L23 Incoming Call Dialog on a locked chat (must hide caller name & keep mic closed!)
        app.calls_ui
            .machine
            .receive_incoming(
                "in-locked-1",
                "6280000000999@s.whatsapp.net",
                "Nama Rahasia",
                true,
                false,
                wahadesk_calls::ChatPrivacyFlags {
                    is_muted: false,
                    is_archived: false,
                    is_locked: true,
                },
            )
            .unwrap();
        assert!(!app.calls_ui.machine.audio.capture_open);
        let out_l23 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_l23.shapes.is_empty());

        // Accept -> L24 Voice Window, upgrade -> L25 Video Window, minimize -> Floating Mini Strip
        app.calls_ui.machine.accept_incoming(false, None).unwrap();
        assert!(app.calls_ui.machine.audio.capture_open);
        let out_l24 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_l24.shapes.is_empty());

        app.calls_ui.machine.set_video_enabled(true, None).unwrap();
        let out_l25 = ctx.run(raw.clone(), |ctx| app.render_ui(ctx));
        assert!(!out_l25.shapes.is_empty());

        app.nav_tab = NavTab::Chats;
        app.calls_ui
            .machine
            .active_session
            .as_mut()
            .unwrap()
            .minimized_to_strip = true;
        let out_strip = ctx.run(raw, |ctx| app.render_ui(ctx));
        assert!(!out_strip.shapes.is_empty());

        // Hangup saves to call history & releases all hardware handles
        let summary = app.calls_ui.machine.hangup().unwrap();
        let prev_len = app.calls_ui.history.len();
        app.persist_completed_call(summary);
        assert_eq!(app.calls_ui.history.len(), prev_len + 1);
        assert!(!app.calls_ui.machine.audio.capture_open);
        assert!(!app.calls_ui.machine.video.camera_open);
    }

    #[test]
    fn f11_02_keyboard_shortcuts_ctrl_f_alt_arrows_and_esc() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        let initial_chat = app.selected_chat_id.clone();
        assert!(initial_chat.is_some());

        // Alt+Down switches to next visible chat; Alt+Up returns
        app.cycle_chat_selection(1, true);
        let next_chat = app.selected_chat_id.clone();
        assert_ne!(next_chat, initial_chat);
        app.cycle_chat_selection(-1, true);
        assert_eq!(app.selected_chat_id, initial_chat);

        // Ctrl+F opens SearchMessages right drawer; Esc closes it cleanly
        let ctrl_f_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            modifiers: egui::Modifiers {
                ctrl: true,
                ..Default::default()
            },
            events: vec![egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let _ = ctx.run(ctrl_f_input, |ctx| app.render_ui(ctx));
        assert_eq!(app.right_drawer, RightDrawerMode::SearchMessages);

        let esc_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let _ = ctx.run(esc_input, |ctx| app.render_ui(ctx));
        assert_eq!(app.right_drawer, RightDrawerMode::None);
    }

    #[test]
    fn f11_03_app_lock_blocks_ui_until_argon2id_pin_verified() {
        let ctx = egui::Context::default();
        crate::theme::configure_fonts(&ctx);
        let mut app = WahaDeskApp::new_demo(ctx.clone(), DemoConfig::new(DemoScreen::Chat));
        app.local_pin_hash = Some(crate::pin_lock::hash_pin_argon2id("9042").unwrap());
        app.app_lock_enabled = true;
        app.app_locked = true;

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let out_locked = ctx.run(raw, |ctx| app.render_ui(ctx));
        assert!(!out_locked.shapes.is_empty());

        // Wrong PIN keeps app locked
        assert!(!app.try_unlock_app_with_pin("0000"));
        assert!(app.app_locked);
        assert!(app.app_lock_error.is_some());

        // Correct Argon2id PIN unlocks cleanly
        assert!(app.try_unlock_app_with_pin("9042"));
        assert!(!app.app_locked);
        assert!(app.app_lock_error.is_none());
    }

    #[test]
    fn open_chat_resets_per_chat_state_and_unread_banner_shows_once() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let first = app.selected_chat_id.clone().unwrap();
        let second = app
            .chats
            .iter()
            .find(|c| c.chat_id != first && !c.is_archived)
            .unwrap()
            .chat_id
            .clone();
        if let Some(c) = app.chats.iter_mut().find(|c| c.chat_id == second) {
            c.unread_count = 3;
            c.is_locked = false;
        }
        app.composer_text = "draft pertama".into();
        app.drawer_search_query = "cari".into();
        app.calendar.selected_date = Some((2026, 1, 2));
        app.show_attach_menu = true;
        app.show_emoji_picker = true;
        app.show_sticker_drawer = true;
        app.chat_options_open = true;
        app.highlighted_message_id = Some(("m".into(), 0.0));
        app.open_chat(second.clone(), true);
        assert_eq!(app.chat_initial_unread, 3);
        assert!(app.drawer_search_query.is_empty());
        assert_eq!(app.calendar.selected_date, None);
        assert!(!app.show_attach_menu && !app.show_emoji_picker && !app.show_sticker_drawer);
        assert!(!app.chat_options_open);
        assert!(app.highlighted_message_id.is_none());
        // Draft chat pertama tetap tersimpan.
        assert_eq!(
            app.drafts.get(&first).map(|d| d.as_str()),
            Some("draft pertama")
        );
        // Kembali lagi: banner tidak tampil ulang, draft pulih.
        app.open_chat(first.clone(), true);
        assert_eq!(app.composer_text, "draft pertama");
        app.open_chat(second, true);
        assert_eq!(app.chat_initial_unread, 0);
    }

    fn demo_two_chats(app: &WahaDeskApp) -> (String, String) {
        let first = app.selected_chat_id.clone().unwrap();
        let second = app
            .chats
            .iter()
            .find(|c| {
                c.chat_id != first
                    && !c.is_archived
                    && !c.is_channel
                    && !c.chat_id.ends_with("@newsletter")
            })
            .unwrap()
            .chat_id
            .clone();
        (first, second)
    }

    #[test]
    fn open_chat_switches_message_owner_instantly_without_stale_bubbles() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let (first, second) = demo_two_chats(&app);
        // Simulasikan mode Live: tidak ada pengisian sinkron worker.
        app.selected_account_id = None;
        app.messages_cache.clear();
        app.selected_chat_id = Some(first.clone());
        app.messages = vec![Message {
            chat_id: first.clone(),
            body: "bubble chat lama".into(),
            ..Default::default()
        }];
        app.messages_chat_id = Some(first.clone());

        app.open_chat(second.clone(), true);
        // Seketika: pemilik berganti, kanvas kosong (bukan bubble lama).
        assert_eq!(app.messages_chat_id.as_deref(), Some(second.as_str()));
        assert!(app.messages.is_empty());
        assert!(app.awaiting_initial_messages);
        assert!(app.focus_composer_pending);

        // Pesan second termuat, lalu klik kembali: cache first instan.
        app.set_messages(
            &second,
            vec![Message {
                chat_id: second.clone(),
                body: "pesan kedua".into(),
                ..Default::default()
            }],
        );
        app.composer_text = "draf kedua".into();
        app.open_chat(first.clone(), true);
        assert_eq!(app.messages_chat_id.as_deref(), Some(first.as_str()));
        assert_eq!(app.messages.len(), 1);
        assert_eq!(app.messages[0].body, "bubble chat lama");
        // Draf berpindah mengikuti chat.
        app.open_chat(second.clone(), true);
        assert_eq!(app.composer_text, "draf kedua");
        assert_eq!(app.messages[0].body, "pesan kedua");
    }

    #[test]
    fn open_same_chat_is_noop_except_after_load_failure() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let (first, _second) = demo_two_chats(&app);
        app.drawer_search_query = "tetap".into();
        app.selection_mode = true;
        app.composer_text = "draf aktif".into();
        app.chat_initial_unread = 5;
        app.awaiting_initial_messages = false;

        app.open_chat(first.clone(), true);
        assert_eq!(app.drawer_search_query, "tetap");
        assert!(app.selection_mode);
        assert_eq!(app.composer_text, "draf aktif");
        assert_eq!(app.chat_initial_unread, 5);
        assert!(!app.awaiting_initial_messages);

        // Setelah gagal muat, klik ulang = refresh eksplisit.
        // (Tanpa akun: simulasikan Live, tidak ada isi sinkron demo.)
        app.selected_account_id = None;
        app.messages_load_error = Some("jaringan putus".into());
        app.open_chat(first, true);
        assert!(app.messages_load_error.is_none());
        assert!(app.awaiting_initial_messages);
    }

    #[test]
    fn unread_clears_only_when_focused_and_unlocked() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let (first, second) = demo_two_chats(&app);
        let set_second = |app: &mut WahaDeskApp, unread: i64, locked: bool| {
            if let Some(c) = app.chats.iter_mut().find(|c| c.chat_id == second) {
                c.unread_count = unread;
                c.is_locked = locked;
            }
        };
        let unread_of = |app: &WahaDeskApp| {
            app.chats
                .iter()
                .find(|c| c.chat_id == second)
                .map(|c| c.unread_count)
                .unwrap()
        };

        // Jendela tidak fokus: unread bertahan.
        set_second(&mut app, 3, false);
        app.open_chat(second.clone(), false);
        assert_eq!(unread_of(&app), 3);

        // Fokus + tidak terkunci: unread bersih seketika.
        app.open_chat(first.clone(), true);
        app.open_chat(second.clone(), true);
        assert_eq!(unread_of(&app), 0);

        // Terkunci PIN: unread bertahan dan composer tidak difokuskan.
        set_second(&mut app, 2, true);
        app.unlocked_chats.remove(&second);
        app.open_chat(first, true);
        app.open_chat(second.clone(), true);
        assert_eq!(unread_of(&app), 2);
        assert!(!app.focus_composer_pending);
    }

    #[test]
    fn alt_arrows_follow_filtered_visible_order() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        let (first, second) = demo_two_chats(&app);
        for c in app.chats.iter_mut() {
            c.unread_count = 0;
            if c.chat_id == first || c.chat_id == second {
                c.is_archived = false;
                c.is_channel = false;
                c.unread_count = 1;
            }
        }
        app.chat_filter = ChatFilter::Unread;
        app.search_query.clear();
        app.selected_label = None;
        app.selected_chat_id = Some(first.clone());
        assert_eq!(app.visible_chat_ids().len(), 2);

        // window_focused=false agar unread (dan daftar terfilter) stabil.
        app.cycle_chat_selection(1, false);
        assert_eq!(app.selected_chat_id.as_deref(), Some(second.as_str()));
        app.cycle_chat_selection(1, false);
        assert_eq!(app.selected_chat_id.as_deref(), Some(first.as_str()));
        app.cycle_chat_selection(-1, false);
        assert_eq!(app.selected_chat_id.as_deref(), Some(second.as_str()));
    }

    #[test]
    fn focus_composer_pending_skips_read_only_channel() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        app.selected_account_id = None;
        app.open_chat("123@newsletter".to_string(), true);
        assert!(!app.focus_composer_pending);
        assert_eq!(app.messages_chat_id.as_deref(), Some("123@newsletter"));
        assert!(app.messages.is_empty());
    }

    #[test]
    fn chat_theme_setting_parses_name_and_index() {
        assert_eq!(chat_theme_idx_from_setting("Dark FigCraft"), Some(0));
        assert_eq!(chat_theme_idx_from_setting("Midnight Slate"), Some(1));
        assert_eq!(chat_theme_idx_from_setting("2"), Some(2));
        assert_eq!(chat_theme_idx_from_setting("tidak-ada"), None);
        assert_eq!(chat_theme_idx_from_setting("9"), None);
    }

    #[test]
    fn read_only_covers_channel_and_announcement_non_admin() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        assert!(app.chat_is_read_only("123@newsletter"));
        let gid = "123@g.us".to_string();
        app.group_metadata.insert(
            gid.clone(),
            GroupMetadata {
                chat_id: gid.clone(),
                is_announcement: true,
                members: Vec::new(),
                ..Default::default()
            },
        );
        assert!(app.chat_is_read_only(&gid));
        assert!(!app.chat_is_read_only("628@s.whatsapp.net"));
    }
    #[test]
    fn merge_older_messages_dedupes_and_sorts() {
        let mk = |id: &str, ts: i64| Message {
            message_id: id.into(),
            timestamp: ts,
            ..Default::default()
        };
        let mut existing = vec![mk("msg-050", 50), mk("msg-051", 51)];
        let added = merge_older_messages(
            &mut existing,
            vec![mk("msg-049", 49), mk("msg-050", 50), mk("msg-048", 48)],
        );
        assert_eq!(added, 2);
        let ids: Vec<&str> = existing.iter().map(|m| m.message_id.as_str()).collect();
        assert_eq!(ids, vec!["msg-048", "msg-049", "msg-050", "msg-051"]);
    }

    #[test]
    fn merge_chats_keeps_page_chats_outside_main_window() {
        // Issue 3: refresh jendela utama 200 tidak boleh membuang
        // arsip/channel hasil fetch halaman; baris baru menggantikan
        // bendera tersinkron, favorit/kunci lokal dipertahankan.
        let mk = |id: &str, ts: i64| Chat {
            account_id: "acc-1".into(),
            chat_id: id.into(),
            name: id.into(),
            last_message_ts: Some(ts),
            ..Default::default()
        };
        let mut chats = vec![
            Chat {
                is_archived: true,
                is_favorite: true,
                is_locked: true,
                ..mk("arsip@s.whatsapp.net", 1)
            },
            mk("utama@s.whatsapp.net", 100),
        ];
        // Refresh utama hanya membawa chat utama + versi unarchive arsip.
        merge_chats(
            &mut chats,
            vec![
                mk("utama@s.whatsapp.net", 200),
                mk("arsip@s.whatsapp.net", 1),
            ],
        );
        assert_eq!(chats.len(), 2);
        let arsip = chats
            .iter()
            .find(|c| c.chat_id == "arsip@s.whatsapp.net")
            .unwrap();
        assert!(!arsip.is_archived, "unarchive dari fetch harus tercermin");
        assert!(arsip.is_favorite && arsip.is_locked);
        // Fetch halaman menambah channel ts=0 tanpa membuang yang lain.
        merge_chats(
            &mut chats,
            vec![Chat {
                is_channel: true,
                ..mk("120363000000000001@newsletter", 0)
            }],
        );
        assert_eq!(chats.len(), 3);
        assert_eq!(chats[0].chat_id, "utama@s.whatsapp.net");
    }

    #[test]
    fn group_status_items_orders_groups_and_oldest_first() {
        let mk = |id: &str, sender: &str| StatusItem {
            id: id.into(),
            sender_jid: sender.into(),
            name: sender.into(),
            timestamp_label: String::new(),
            caption: String::new(),
            msg_type: "text".into(),
            media_path: None,
            accent: egui::Color32::BLACK,
            viewed: false,
        };
        // Input engine: timestamp menurun global.
        let items = vec![
            mk("a3", "a@s.whatsapp.net"),
            mk("b1", "b@s.whatsapp.net"),
            mk("a2", "a@s.whatsapp.net"),
            mk("a1", "a@s.whatsapp.net"),
        ];
        let grouped = group_status_items(items);
        let ids: Vec<&str> = grouped.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a1", "a2", "a3", "b1"]);
    }

    #[test]
    fn begin_tab_load_demo_marks_pages_loaded() {
        let ctx = egui::Context::default();
        let mut app = WahaDeskApp::new_demo(ctx, DemoConfig::new(DemoScreen::Chat));
        for tab in [
            NavTab::Archived,
            NavTab::Channels,
            NavTab::Status,
            NavTab::Communities,
            NavTab::Calls,
        ] {
            app.begin_tab_load(tab);
            assert_eq!(
                app.page_state_mut(tab).cloned(),
                Some(PageLoadState::Loaded),
                "tab {tab:?}"
            );
        }
    }
}

/// Synthetic demo stickers (issue 5) across Terbaru/Favorit/Paket/Semua.
fn build_demo_stickers(
    ctx: &egui::Context,
) -> (Vec<StickerEntry>, Vec<StickerPackDto>, StickerCountsDto) {
    let colors = [
        egui::Color32::from_rgb(0x21, 0xC0, 0x63),
        egui::Color32::from_rgb(0x53, 0xA6, 0xFD),
        egui::Color32::from_rgb(0xF0, 0xB4, 0x29),
        egui::Color32::from_rgb(0xE8, 0x5D, 0x75),
        egui::Color32::from_rgb(0x9B, 0x7E, 0xDE),
        egui::Color32::from_rgb(0x2E, 0xC4, 0xB6),
        egui::Color32::from_rgb(0xFF, 0x8C, 0x42),
        egui::Color32::from_rgb(0x6C, 0x8C, 0xBF),
        egui::Color32::from_rgb(0xC0, 0x39, 0x2B),
        egui::Color32::from_rgb(0x16, 0xA0, 0x85),
        egui::Color32::from_rgb(0x8E, 0x44, 0xAD),
        egui::Color32::from_rgb(0xD4, 0xAC, 0x0D),
    ];
    let mut entries = Vec::new();
    let mut pack_shas = Vec::new();
    for (i, color) in colors.iter().enumerate() {
        let sha = format!("demo-sticker-{i:02}");
        let in_pack = i >= 4;
        if in_pack {
            pack_shas.push(sha.clone());
        }
        let img = egui::ColorImage::new([96, 96], *color);
        let texture = ctx.load_texture(format!("stk_{sha}"), img, egui::TextureOptions::LINEAR);
        entries.push(StickerEntry {
            meta: StickerDto {
                sha256: sha,
                local_path: String::new(),
                mimetype: "image/webp".to_string(),
                is_favorite: i % 3 == 0,
                is_recent: i < 6,
                last_sent_ts: 1_700_000_000 + i as i64,
                source: "demo".to_string(),
                pack_ids: if in_pack {
                    vec!["demo-pack".to_string()]
                } else {
                    Vec::new()
                },
                is_animated: i == 1,
                is_lottie: i == 2,
                width: 512,
                height: 512,
                state: "ready".to_string(),
                error: None,
                updated_at: 1_700_000_000,
            },
            texture: Some(texture),
        });
    }
    let packs = vec![StickerPackDto {
        pack_id: "demo-pack".to_string(),
        name: "Paket Demo".to_string(),
        publisher: "WahaDesk Demo".to_string(),
        description: "Paket sintetis untuk mode demo.".to_string(),
        state: "ready".to_string(),
        error: None,
        sticker_count: pack_shas.len(),
        ready_count: pack_shas.len(),
        failed_count: 0,
        sticker_sha256s: pack_shas,
        updated_at: 1_700_000_000,
    }];
    let counts = StickerCountsDto {
        total: entries.len(),
        recent: entries.iter().filter(|e| e.meta.is_recent).count(),
        favorite: entries.iter().filter(|e| e.meta.is_favorite).count(),
        packs: packs.len(),
        pack_items: packs[0].sticker_count,
        failed: 0,
        pending: 0,
    };
    (entries, packs, counts)
}

#[cfg(test)]
mod sticker_drawer_tests {
    use super::*;

    #[test]
    fn demo_stickers_cover_recent_favorite_and_pack_categories() {
        let ctx = egui::Context::default();
        let (entries, packs, counts) = build_demo_stickers(&ctx);
        assert_eq!(counts.total, entries.len());
        assert!(counts.recent > 0 && counts.favorite > 0);
        assert_eq!(packs.len(), 1);
        assert_eq!(counts.pack_items, packs[0].sticker_count);
        for sha in &packs[0].sticker_sha256s {
            let entry = entries.iter().find(|e| &e.meta.sha256 == sha);
            assert!(entry.is_some_and(|e| e.texture.is_some() && e.meta.is_ready()));
        }
    }
}

// --- Grup/komunitas/saluran/admin/blokir ---
impl WahaDeskApp {
    pub(crate) fn contacts_for_picker(&self) -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for chat in &self.chats {
            let id = &chat.chat_id;
            if !(id.ends_with("@s.whatsapp.net") || id.ends_with("@lid")) {
                continue;
            }
            if seen.insert(id.clone()) {
                out.push((id.clone(), chat.name.clone()));
            }
        }
        out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        out
    }

    pub(crate) fn open_create_dialog(&mut self, kind: crate::ui::groups_admin::CreateKind) {
        self.create_dialog = Some(crate::ui::groups_admin::CreateDialogState::new(kind));
        self.show_new_chat = false;
        if kind == crate::ui::groups_admin::CreateKind::BlockedList {
            if let Some(acc_id) = self.selected_account_id.clone() {
                self.send_cmd(AppCommand::LoadBlockedContacts { account_id: acc_id });
            }
        }
    }

    pub(crate) fn is_contact_blocked(&self, chat_id: &str) -> bool {
        self.blocked_contacts.iter().any(|c| c.jid == chat_id)
    }

    pub(crate) fn handle_group_admin_actions(
        &mut self,
        acts: Vec<crate::ui::groups_admin::GroupAdminAction>,
    ) {
        use crate::ui::groups_admin::GroupAdminAction;
        let Some(acc_id) = self.selected_account_id.clone() else {
            self.banner_error = Some("Pilih akun dulu.".into());
            return;
        };
        let Some(group_jid) = self.selected_chat_id.clone() else {
            return;
        };
        for act in acts {
            match act {
                GroupAdminAction::Participant { action, jid, name } => {
                    if action == "remove" {
                        self.confirm_participant_action =
                            Some((group_jid.clone(), action, jid, name));
                    } else {
                        self.send_cmd(AppCommand::UpdateGroupParticipants {
                            account_id: acc_id.clone(),
                            group_jid: group_jid.clone(),
                            action,
                            participants: vec![jid],
                        });
                    }
                }
                GroupAdminAction::AddMembers(participants) => {
                    self.send_cmd(AppCommand::UpdateGroupParticipants {
                        account_id: acc_id.clone(),
                        group_jid: group_jid.clone(),
                        action: "add".into(),
                        participants,
                    });
                }
                GroupAdminAction::Settings(settings) => {
                    self.send_cmd(AppCommand::UpdateGroupSettings {
                        account_id: acc_id.clone(),
                        group_jid: group_jid.clone(),
                        settings,
                    });
                }
                GroupAdminAction::FetchInviteLink { reset } => {
                    self.send_cmd(AppCommand::FetchGroupInviteLink {
                        account_id: acc_id.clone(),
                        group_jid: group_jid.clone(),
                        reset,
                    });
                }
            }
        }
    }

    pub(crate) fn render_groups_admin_overlays(&mut self, ctx: &egui::Context) {
        use crate::ui::groups_admin::{CreateDialogAction, CreateKind};
        if let Some(mut dlg) = self.create_dialog.take() {
            let contacts = self.contacts_for_picker();
            let caps = self.engine_capabilities.clone();
            let blocked = self.blocked_contacts.clone();
            let action =
                crate::ui::groups_admin::render_create_dialog(ctx, &mut dlg, &contacts, &blocked, &caps);
            match action {
                CreateDialogAction::Close => {}
                CreateDialogAction::PreviewInvite => {
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        dlg.busy = true;
                        dlg.error = None;
                        let code = dlg.join_code.trim().to_string();
                        self.create_dialog = Some(dlg);
                        self.send_cmd(AppCommand::PreviewGroupInvite { account_id: acc_id, code });
                    } else {
                        dlg.error = Some("Pilih akun dulu.".into());
                        self.create_dialog = Some(dlg);
                    }
                }
                CreateDialogAction::Unblock(jid) => {
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        dlg.busy = true;
                        self.create_dialog = Some(dlg);
                        self.send_cmd(AppCommand::SetContactBlocked {
                            account_id: acc_id,
                            chat_id: jid,
                            blocked: false,
                        });
                    } else {
                        self.create_dialog = Some(dlg);
                    }
                }
                CreateDialogAction::Submit => {
                    let Some(acc_id) = self.selected_account_id.clone() else {
                        dlg.error = Some("Pilih akun dulu.".into());
                        self.create_dialog = Some(dlg);
                        return;
                    };
                    dlg.busy = true;
                    dlg.error = None;
                    let cmd = match dlg.kind {
                        CreateKind::Group => AppCommand::CreateGroup {
                            account_id: acc_id,
                            name: dlg.name.trim().to_string(),
                            participants: dlg.selected.iter().cloned().collect(),
                            description: dlg.description.trim().to_string(),
                            community_jid: dlg.community_jid.clone(),
                        },
                        CreateKind::Community => AppCommand::CreateCommunity {
                            account_id: acc_id,
                            name: dlg.name.trim().to_string(),
                            description: dlg.description.trim().to_string(),
                        },
                        CreateKind::Channel => AppCommand::CreateChannel {
                            account_id: acc_id,
                            name: dlg.name.trim().to_string(),
                            description: dlg.description.trim().to_string(),
                        },
                        CreateKind::JoinLink => AppCommand::JoinGroup {
                            account_id: acc_id,
                            code: dlg.join_code.trim().to_string(),
                        },
                        CreateKind::BlockedList => {
                            self.create_dialog = Some(dlg);
                            return;
                        }
                    };
                    self.create_dialog = Some(dlg);
                    self.send_cmd(cmd);
                }
                CreateDialogAction::None => {
                    self.create_dialog = Some(dlg);
                }
            }
        }
        if let Some((jid, name, block)) = self.confirm_block_contact.clone() {
            let mut open = true;
            let mut confirmed = false;
            let mut cancelled = false;
            egui::Window::new(if block { "Blokir kontak?" } else { "Buka blokir kontak?" })
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(if block {
                        format!("Blokir {name}? Kontak ini tidak dapat lagi mengirim pesan atau menelepon Anda.")
                    } else {
                        format!("Buka blokir {name}? Kontak ini dapat kembali mengirim pesan kepada Anda.")
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            cancelled = true;
                        }
                        if ui.button(if block { "Blokir" } else { "Buka blokir" }).clicked() {
                            confirmed = true;
                        }
                    });
                });
            if confirmed {
                self.confirm_block_contact = None;
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::SetContactBlocked {
                        account_id: acc_id,
                        chat_id: jid,
                        blocked: block,
                    });
                }
            } else if cancelled || !open {
                self.confirm_block_contact = None;
            }
        }
        if let Some((group_jid, action, participant_jid, name)) =
            self.confirm_participant_action.clone()
        {
            let mut open = true;
            let mut confirmed = false;
            let mut cancelled = false;
            egui::Window::new("Keluarkan anggota?")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(format!("Keluarkan {name} dari grup ini?"));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            cancelled = true;
                        }
                        if ui.button("Keluarkan").clicked() {
                            confirmed = true;
                        }
                    });
                });
            if confirmed {
                self.confirm_participant_action = None;
                if let Some(acc_id) = self.selected_account_id.clone() {
                    self.send_cmd(AppCommand::UpdateGroupParticipants {
                        account_id: acc_id,
                        group_jid,
                        action,
                        participants: vec![participant_jid],
                    });
                }
            } else if cancelled || !open {
                self.confirm_participant_action = None;
            }
        }
    }
}
