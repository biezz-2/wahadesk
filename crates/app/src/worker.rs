use crate::embedded_engine::{EmbeddedEngine, EMBEDDED_ACCOUNT_ID, EMBEDDED_INSTANCE_ID};
use chrono::Utc;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;
use uuid::Uuid;
use wahadesk_core::{
    redact_secret, validate_endpoint_url, validate_session_name, Account, Chat,
    ChatAppStateMutation, ChatLabel, ChatPresence, CommunitySummary, ConnectionKind,
    ConnectionTestResult, EngineCapabilities, GroupMetadata, MediaHubItem, MediaHubSort,
    MediaHubTabKind, Message, MessageDirection, OutboundRateLimiter, SecurityEvent, SessionInfo,
    StatusPostPayload, SyncCursor, WahaInstance,
};
use wahadesk_storage::{Storage, DEFAULT_RETENTION_DAYS};
use wahadesk_waha_client::{
    parse_presence_payload, parse_reaction_payload, spawn_ws_listener, DownloadedMedia,
    KeyringStore, MessageDto, SendOutcome, StatusDto, WahaClient, WsAuthMode, WsClientEvent,
    WsConfig, WsEnvelopeDto, MAX_MEDIA_BODY_BYTES,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsConnectionState {
    Disconnected,
    Connected,
    Reconnecting { attempt: u32, backoff_secs: u64 },
}

#[allow(dead_code)]
pub enum AppCommand {
    Bootstrap,
    TestConnection {
        base_url: String,
        kind: ConnectionKind,
        api_key: String,
        custom_ca_pem_path: Option<String>,
    },
    SaveInstance {
        name: String,
        base_url: String,
        kind: ConnectionKind,
        api_key: String,
        custom_ca_pem_path: Option<String>,
    },
    AddEmbeddedAccount {
        session_name: String,
    },
    LogoutAccount {
        account_id: String,
    },
    RefreshSessions {
        instance_id: String,
        include_stopped: bool,
    },
    ConnectWebSocket {
        instance_id: String,
        auth_mode: WsAuthMode,
    },
    DisconnectWebSocket {
        instance_id: String,
    },
    FetchQr {
        instance_id: String,
        session_name: String,
    },
    SelectAccount {
        account_id: String,
    },
    SelectChat {
        account_id: String,
        chat_id: String,
        /// UI sudah menerapkan syarat fokus+terbuka+tidak terkunci
        /// (should_send_read_receipt); worker tidak menandai dibaca
        /// tanpa syarat ini.
        send_read_receipt: bool,
    },
    /// Tandai dibaca + read receipt saja (tanpa reload pesan), mis.
    /// jendela kembali fokus saat chat sudah terbuka.
    MarkChatRead {
        account_id: String,
        chat_id: String,
    },
    StartNewChat {
        account_id: String,
        phone_or_jid: String,
    },
    SendMessage {
        account_id: String,
        chat_id: String,
        text: String,
        reply_to: Option<(String, String, String)>,
    },
    ReactMessage {
        account_id: String,
        chat_id: String,
        message_id: String,
        sender_jid: Option<String>,
        emoji: String,
    },
    SendMediaFile {
        account_id: String,
        chat_id: String,
        path: PathBuf,
        kind_override: Option<String>,
        caption: String,
    },
    StarMessage {
        account_id: String,
        chat_id: String,
        message_id: String,
        starred: bool,
    },
    SendStickerByHash {
        account_id: String,
        chat_id: String,
        sha256: String,
    },
    SendVoiceBytes {
        account_id: String,
        chat_id: String,
        filename: String,
        bytes: Vec<u8>,
    },
    FetchMedia {
        account_id: String,
        message_id: String,
        open_after: bool,
        thumb_only: bool,
    },
    FetchAvatar {
        account_id: String,
        chat_id: String,
    },
    LoadStickers {
        account_id: String,
    },
    LoadStatuses {
        account_id: String,
    },
    SearchLocal {
        account_id: String,
        query: String,
    },
    WipeAccount {
        account_id: String,
    },
    WipeInstance {
        instance_id: String,
    },
    UpdateRetentionDays(i64),
    UpdateMediaDir(String),
    LoadSecurityEvents,
    // F5–F7 commands
    FetchGroupInfo {
        account_id: String,
        group_jid: String,
    },
    LoadCommunities {
        account_id: String,
    },
    SetChatArchived {
        account_id: String,
        chat_id: String,
        archived: bool,
    },
    SetChatFavorite {
        account_id: String,
        chat_id: String,
        favorite: bool,
    },
    SetChatMuted {
        account_id: String,
        chat_id: String,
        muted_until: Option<i64>,
    },
    SetChatPinned {
        account_id: String,
        chat_id: String,
        pinned: bool,
    },
    SetChatLocked {
        account_id: String,
        chat_id: String,
        locked: bool,
    },
    ClearChatMessages {
        account_id: String,
        chat_id: String,
    },
    /// Indikator mengetik dari composer (sudah di-throttle UI).
    SetTyping {
        account_id: String,
        chat_id: String,
        typing: bool,
    },
    /// Sembunyikan pesan hanya di komputer ini (tombstone persisten).
    HideMessagesLocal {
        account_id: String,
        chat_id: String,
        message_ids: Vec<String>,
    },
    /// Hapus untuk semua (hanya pesan sendiri; DELETE resmi WAHA).
    DeleteMessagesForEveryone {
        account_id: String,
        chat_id: String,
        message_ids: Vec<String>,
    },
    LeaveGroup {
        account_id: String,
        group_jid: String,
    },
    LoadLabels {
        account_id: String,
    },
    CreateLabel {
        account_id: String,
        name: String,
        color_hex: String,
    },
    DeleteLabel {
        account_id: String,
        label_id: String,
    },
    ToggleChatLabel {
        account_id: String,
        chat_id: String,
        label_id: String,
    },
    PostStatus {
        account_id: String,
        payload: StatusPostPayload,
    },
    PostStatusMediaFile {
        account_id: String,
        path: PathBuf,
        caption: String,
    },
    LoadMediaHub {
        account_id: String,
        chat_id: Option<String>,
        tab: MediaHubTabKind,
        query: Option<String>,
        sort: MediaHubSort,
        cursor_ts: Option<i64>,
    },
    SaveSetting {
        key: String,
        value: String,
    },
    LoadSetting {
        key: String,
    },
    // F9 Assistant commands
    SaveAssistantProvider {
        config: wahadesk_assistant::ProviderConfig,
        api_key_opt: Option<String>,
    },
    TestAssistantProvider {
        config: wahadesk_assistant::ProviderConfig,
        api_key_opt: Option<String>,
    },
    SetAssistantToolPolicy {
        account_id: String,
        tool_name: String,
        mode: String,
    },
    LoadAssistantAudit {
        account_id: String,
    },
    ClearAssistantAudit {
        account_id: String,
    },
    ClearAssistantHistory {
        account_id: String,
    },
    // F10 Calls commands
    LoadCalls {
        account_id: String,
    },
    SaveCallRecord {
        record: wahadesk_storage::CallRecord,
    },
}

impl std::fmt::Debug for AppCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TestConnection {
                base_url,
                kind,
                api_key,
                custom_ca_pem_path,
            } => f
                .debug_struct("TestConnection")
                .field("base_url", base_url)
                .field("kind", kind)
                .field("api_key", &redact_secret(api_key))
                .field("custom_ca_pem_path", custom_ca_pem_path)
                .finish(),
            Self::SaveInstance {
                name,
                base_url,
                kind,
                api_key,
                custom_ca_pem_path,
            } => f
                .debug_struct("SaveInstance")
                .field("name", name)
                .field("base_url", base_url)
                .field("kind", kind)
                .field("api_key", &redact_secret(api_key))
                .field("custom_ca_pem_path", custom_ca_pem_path)
                .finish(),
            Self::Bootstrap => f.write_str("Bootstrap"),
            Self::AddEmbeddedAccount { session_name } => f
                .debug_struct("AddEmbeddedAccount")
                .field("session_name", session_name)
                .finish(),
            Self::LogoutAccount { account_id } => f
                .debug_struct("LogoutAccount")
                .field("account_id", account_id)
                .finish(),
            Self::SelectAccount { account_id } => f
                .debug_struct("SelectAccount")
                .field("account_id", account_id)
                .finish(),
            Self::SelectChat {
                account_id,
                chat_id,
                send_read_receipt,
            } => f
                .debug_struct("SelectChat")
                .field("account_id", account_id)
                .field("chat_id", chat_id)
                .field("send_read_receipt", send_read_receipt)
                .finish(),
            _ => f.write_str("AppCommand(..)"),
        }
    }
}

#[derive(Debug)]
#[allow(dead_code, clippy::large_enum_variant)]
pub enum AppEvent {
    LoadedState {
        instances: Vec<WahaInstance>,
        accounts: Vec<Account>,
        retention_days: i64,
        media_dir: String,
        auto_select_account: Option<String>,
    },
    ConnectionTested(ConnectionTestResult),
    StatusesLoaded(Vec<StatusDto>),
    InstanceSaved(WahaInstance),
    SessionsRefreshed {
        instance_id: String,
        sessions: Vec<SessionInfo>,
        accounts: Vec<Account>,
    },
    QrLoaded {
        session_name: String,
        qr_raw: String,
    },
    QrCleared,
    ChatsLoaded {
        account_id: String,
        chats: Vec<Chat>,
        from_cache: bool,
    },
    MessagesLoaded {
        account_id: String,
        chat_id: String,
        messages: Vec<Message>,
        from_cache: bool,
    },
    /// Muat pesan gagal; UI menampilkan galat jujur, bukan pesan basi.
    MessagesLoadFailed {
        account_id: String,
        chat_id: String,
        error: String,
    },
    IncomingMessage {
        account_id: String,
        chat_id: String,
        message: Message,
    },
    MediaImageLoaded {
        message_id: String,
        image: egui::ColorImage,
        local_path: Option<String>,
    },
    MediaFileReady {
        message_id: String,
        local_path: String,
    },
    AvatarLoaded {
        chat_id: String,
        image: egui::ColorImage,
    },
    StickersLoaded(Vec<(String, egui::ColorImage)>),
    SessionStatusUpdated {
        account_id: String,
        status: String,
    },
    WsStatusChanged {
        instance_id: String,
        state: WsConnectionState,
    },
    SendResult {
        chat_id: String,
        outcome: Result<SendOutcome, String>,
    },
    SearchResults(Vec<Message>),
    AccountWiped {
        account_id: String,
        guidance: String,
    },
    InstanceWiped {
        instance_id: String,
        guidance: String,
    },
    SecurityEventsLoaded(Vec<SecurityEvent>),
    GroupInfoLoaded(GroupMetadata),
    GroupInfoFailed {
        chat_id: String,
    },
    MessageAck {
        account_id: String,
        chat_id: String,
        message_id: String,
        ack: i64,
    },
    CommunitiesLoaded(Vec<CommunitySummary>),
    LabelsLoaded {
        labels: Vec<ChatLabel>,
        chat_labels: HashMap<String, Vec<String>>,
    },
    MediaHubLoaded {
        scope_chat_id: Option<String>,
        tab: MediaHubTabKind,
        items: Vec<MediaHubItem>,
        append: bool,
    },
    SettingLoaded {
        key: String,
        value: Option<String>,
    },
    AssistantProviderTested(String),
    AssistantAuditLoaded(Vec<wahadesk_storage::AiAuditRecord>),
    CallsLoaded(Vec<wahadesk_storage::CallRecord>),
    StatusNotice(String),
    Error(String),
    PresenceUpdated {
        account_id: String,
        chat_id: String,
        presences: Vec<ChatPresence>,
    },
    MessageReaction {
        account_id: String,
        chat_id: String,
        message_id: String,
        emoji: Option<String>,
    },
    CapabilitiesLoaded {
        account_id: String,
        capabilities: EngineCapabilities,
    },
}

pub struct WorkerHandle {
    pub cmd_tx: tokio_mpsc::UnboundedSender<AppCommand>,
    pub evt_rx: std_mpsc::Receiver<AppEvent>,
}

struct ActiveWs {
    listener_handle: tokio::task::JoinHandle<()>,
    forwarder_handle: tokio::task::JoinHandle<()>,
    was_reconnecting: bool,
}

impl ActiveWs {
    fn abort(self) {
        self.forwarder_handle.abort();
        self.listener_handle.abort();
    }
}

/// Klasifikasi media murni: `kind_override` dari menu lampiran selalu
/// dihormati (dokumen tetap dokumen walau png, audio tetap audio walau
/// m4a/opus, foto webp tidak jadi stiker); tanpa override, ekstensi
/// menentukan jenis (mp4/gif = video/gif, bukan dokumen octet-stream).
pub(crate) fn classify_media(
    ext: &str,
    kind_override: Option<&str>,
) -> (&'static str, &'static str) {
    fn mime_for_ext(ext: &str) -> &'static str {
        match ext {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mov" => "video/quicktime",
            "mkv" => "video/x-matroska",
            "avi" => "video/x-msvideo",
            "3gp" => "video/3gpp",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "ogg" | "opus" => "audio/ogg; codecs=opus",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "amr" => "audio/amr",
            "pdf" => "application/pdf",
            "txt" => "text/plain",
            "doc" => "application/msword",
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "xls" => "application/vnd.ms-excel",
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "ppt" => "application/vnd.ms-powerpoint",
            "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "zip" => "application/zip",
            _ => "application/octet-stream",
        }
    }
    match kind_override {
        Some("document") => ("document", mime_for_ext(ext)),
        Some("audio") => (
            "audio",
            match mime_for_ext(ext) {
                m if m.starts_with("audio/") => m,
                _ => "audio/mpeg",
            },
        ),
        Some("image") => (
            "image",
            match mime_for_ext(ext) {
                m if m.starts_with("image/") => m,
                _ => "image/jpeg",
            },
        ),
        Some("video") => (
            "video",
            match mime_for_ext(ext) {
                m if m.starts_with("video/") => m,
                "image/gif" => "image/gif",
                _ => "video/mp4",
            },
        ),
        Some("gif") => ("gif", "image/gif"),
        Some("sticker") => ("sticker", "image/webp"),
        Some("voice") => (
            "voice",
            match mime_for_ext(ext) {
                m if m.starts_with("audio/") => m,
                _ => "audio/wav",
            },
        ),
        _ => match ext {
            "jpg" | "jpeg" | "png" | "webp" | "bmp" => ("image", mime_for_ext(ext)),
            "gif" => ("gif", "image/gif"),
            "mp4" | "m4v" | "webm" | "mov" | "mkv" | "avi" | "3gp" => ("video", mime_for_ext(ext)),
            "mp3" | "m4a" | "aac" | "flac" | "amr" => ("audio", mime_for_ext(ext)),
            "ogg" | "opus" | "wav" => ("voice", mime_for_ext(ext)),
            _ => ("document", mime_for_ext(ext)),
        },
    }
}

/// Payload `message.ack` dari engine: {"id","chatId","ack"} (varian
/// snake_case WAHA remote juga diterima).
pub(crate) fn parse_ack_payload(payload: &serde_json::Value) -> Option<(String, String, i64)> {
    let message_id = payload
        .get("id")
        .or_else(|| payload.get("messageId"))
        .or_else(|| payload.get("message_id"))
        .and_then(|v| v.as_str())?
        .to_string();
    let chat_id = payload
        .get("chatId")
        .or_else(|| payload.get("chat_id"))
        .or_else(|| payload.get("from"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let ack = payload.get("ack").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })?;
    Some((chat_id, message_id, ack))
}

pub fn spawn_worker(ctx: egui::Context, db_path: PathBuf) -> WorkerHandle {
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<AppCommand>();
    let (evt_tx, evt_rx) = std_mpsc::channel::<AppEvent>();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
            .expect("gagal membuat Tokio runtime");

        rt.block_on(async move {
            let emit = |ev: AppEvent| {
                let _ = evt_tx.send(ev);
                ctx.request_repaint();
            };

            let data_dir = db_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));

            let storage = match Storage::open(&db_path).await {
                Ok(s) => s,
                Err(e) => {
                    emit(AppEvent::Error(format!("Gagal membuka cache SQLite: {e}")));
                    return;
                }
            };

            let keyring = KeyringStore::new();
            let mut rate_limiter = OutboundRateLimiter::default();
            let mut embedded_engine: Option<EmbeddedEngine> = None;
            let mut embedded_api_key: Option<String> = None;

            let (ws_in_tx, mut ws_in_rx) =
                tokio_mpsc::channel::<(String, WsClientEvent)>(1_000);
            let mut active_ws: HashMap<String, ActiveWs> = HashMap::new();
            let mut client_cache: HashMap<String, WahaClient> = HashMap::new();
            let mut active_account_id: Option<String> = None;
            let mut active_chat_id: Option<String> = None;
            // Backfill chat aktif berjalan di latar; ganti chat
            // membatalkannya agar tidak menahan perintah berikutnya.
            let mut backfill_task: Option<tokio::task::JoinHandle<()>> = None;
            let mut managed_media_dir: PathBuf = data_dir.join("media");

            loop {
                tokio::select! {
                    Some((inst_id, ws_ev)) = ws_in_rx.recv() => {
                        match ws_ev {
                            WsClientEvent::Connected => {
                                let needs_backfill = active_ws
                                    .get_mut(&inst_id)
                                    .map(|entry| {
                                        let was = entry.was_reconnecting;
                                        entry.was_reconnecting = false;
                                        was
                                    })
                                    .unwrap_or(false);

                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id.clone(),
                                    state: WsConnectionState::Connected,
                                });

                                if needs_backfill {
                                    if let (Some(acc_id), Some(chat_id)) =
                                        (active_account_id.clone(), active_chat_id.clone())
                                    {
                                        backfill_chat(
                                            &storage,
                                            &keyring,
                                            embedded_api_key.as_deref(),
                                            &acc_id,
                                            &chat_id,
                                            &emit,
                                            false,
                                        )
                                        .await;
                                    }
                                }
                            }
                            WsClientEvent::Reconnecting { attempt, backoff_secs } => {
                                if let Some(entry) = active_ws.get_mut(&inst_id) {
                                    entry.was_reconnecting = true;
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id,
                                    state: WsConnectionState::Reconnecting { attempt, backoff_secs },
                                });
                            }
                            WsClientEvent::Disconnected(reason) => {
                                if let Some(old) = active_ws.remove(&inst_id) {
                                    old.abort();
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id,
                                    state: WsConnectionState::Disconnected,
                                });
                                emit(AppEvent::Error(format!("WebSocket terputus: {reason}")));
                            }
                            WsClientEvent::QueueOverflow { dropped_count } => {
                                tracing::warn!(
                                    instance_id = %inst_id,
                                    dropped_count,
                                    "Memulihkan state setelah antrean WebSocket penuh"
                                );
                                if let (Some(acc_id), Some(chat_id)) =
                                    (active_account_id.clone(), active_chat_id.clone())
                                {
                                    backfill_chat(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc_id,
                                        &chat_id,
                                        &emit,
                                        false,
                                    )
                                    .await;
                                }
                            }
                            WsClientEvent::WahaEvent(env) => {
                                let ev_kind = env.event.clone();
                                let new_status = env
                                    .payload
                                    .get("status")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string());
                                let session_name = env
                                    .session
                                    .clone()
                                    .unwrap_or_else(|| "default".to_string());

                                let active_pair = active_account_id
                                    .as_deref()
                                    .zip(active_chat_id.as_deref());
                                handle_waha_ws_event(&storage, &inst_id, env, active_pair, &emit)
                                    .await;

                                if ev_kind == "session.status" || ev_kind == "history.synced" {
                                    match new_status.as_deref() {
                                        Some("SCAN_QR_CODE") => {
                                            if let Ok(client) = build_client_for_instance(
                                                &storage,
                                                &keyring,
                                                embedded_api_key.as_deref(),
                                                &inst_id,
                                            )
                                            .await
                                            {
                                                if let Ok(qr_raw) = client.get_qr(&session_name).await {
                                                    emit(AppEvent::QrLoaded {
                                                        session_name,
                                                        qr_raw,
                                                    });
                                                }
                                            }
                                        }
                                        Some("WORKING") => {
                                            emit(AppEvent::QrCleared);
                                            let acc_id = format!("{inst_id}:{session_name}");
                                            if let Ok(client) = build_client_for_instance(
                                                &storage,
                                                &keyring,
                                                embedded_api_key.as_deref(),
                                                &inst_id,
                                            )
                                            .await
                                            {
                                                if let Ok(chats) =
                                                    client.list_chats(&acc_id, &session_name, 200, 0).await
                                                {
                                                    for c in &chats {
                                                        let _ = storage.upsert_chat(c).await;
                                                    }
                                                    if let Ok(updated) = storage.list_chats(&acc_id, 200, 0).await {
                                                        emit(AppEvent::ChatsLoaded {
                                                            account_id: acc_id,
                                                            chats: updated,
                                                            from_cache: false,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            AppCommand::Bootstrap => {
                                let retention_days = storage
                                    .get_setting("retention_days")
                                    .await
                                    .ok()
                                    .flatten()
                                    .and_then(|s| s.parse::<i64>().ok())
                                    .unwrap_or(DEFAULT_RETENTION_DAYS);
                                let _ = storage.prune_older_than(retention_days).await;

                                let saved_media_dir = storage
                                    .get_setting("media_dir")
                                    .await
                                    .ok()
                                    .flatten()
                                    .filter(|s| !s.trim().is_empty());
                                let effective_media_dir = saved_media_dir
                                    .clone()
                                    .unwrap_or_else(|| data_dir.join("media").to_string_lossy().to_string());
                                managed_media_dir = PathBuf::from(&effective_media_dir);

                                if embedded_engine.is_none() {
                                    let custom_path = saved_media_dir.as_deref().map(PathBuf::from);
                                    match EmbeddedEngine::start(&data_dir, custom_path.as_deref()) {
                                        Ok(eng) => {
                                            let base_url = eng.base_url.clone();
                                            let api_key = eng.api_key.clone();
                                            embedded_api_key = Some(api_key.clone());
                                            embedded_engine = Some(eng);

                                            let inst = WahaInstance {
                                                id: EMBEDDED_INSTANCE_ID.into(),
                                                name: "WhatsApp Lokal (Tertanam)".into(),
                                                base_url: base_url.clone(),
                                                kind: ConnectionKind::Local,
                                                keyring_entry: "embedded:ephemeral".into(),
                                                custom_ca_pem_path: None,
                                                active: true,
                                                created_at: Utc::now(),
                                            };
                                            let _ = storage.upsert_instance(&inst).await;

                                            if let Ok(client) = WahaClient::new(
                                                &base_url,
                                                ConnectionKind::Local,
                                                api_key.clone(),
                                                None,
                                            ) {
                                                let mut sessions = Vec::new();
                                                for _ in 0..25 {
                                                    if let Ok(s) = client.list_sessions(true).await {
                                                        sessions = s;
                                                        break;
                                                    }
                                                    tokio::time::sleep(Duration::from_millis(200)).await;
                                                }

                                                for s in &sessions {
                                                    let acc_id = format!("{EMBEDDED_INSTANCE_ID}:{}", s.name);
                                                    let acc = Account {
                                                        id: acc_id.clone(),
                                                        instance_id: EMBEDDED_INSTANCE_ID.into(),
                                                        session_name: s.name.clone(),
                                                        me_id: s.me_id.clone(),
                                                        display_name: s
                                                            .me_push_name
                                                            .clone()
                                                            .or_else(|| Some(format!("WhatsApp ({})", s.name))),
                                                        status: s.status.clone(),
                                                        engine_name: s.engine_name.clone(),
                                                        read_only: false,
                                                        updated_at: Utc::now(),
                                                    };
                                                    let _ = storage.upsert_account(&acc).await;

                                                    if let Ok(remote_chats) =
                                                        client.list_chats(&acc_id, &s.name, 200, 0).await
                                                    {
                                                        for c in &remote_chats {
                                                            let _ = storage.upsert_chat(c).await;
                                                        }
                                                    }
                                                }

                                                if let Ok(active) = start_ws_for_instance(
                                                    &storage,
                                                    &keyring,
                                                    embedded_api_key.as_deref(),
                                                    EMBEDDED_INSTANCE_ID,
                                                    WsAuthMode::Header,
                                                    ws_in_tx.clone(),
                                                )
                                                .await
                                                {
                                                    active_ws.insert(EMBEDDED_INSTANCE_ID.into(), active);
                                                }

                                                for _ in 0..10 {
                                                    if let Ok(qr_raw) = client.get_qr("default").await {
                                                        emit(AppEvent::QrLoaded {
                                                            session_name: "default".into(),
                                                            qr_raw,
                                                        });
                                                        break;
                                                    }
                                                    if let Ok(s) = client.list_sessions(true).await {
                                                        if s.iter().any(|x| x.name == "default" && x.status == "WORKING") {
                                                            emit(AppEvent::QrCleared);
                                                            if let Ok(remote_chats) =
                                                                client.list_chats(EMBEDDED_ACCOUNT_ID, "default", 200, 0).await
                                                            {
                                                                for c in &remote_chats {
                                                                    let _ = storage.upsert_chat(c).await;
                                                                }
                                                            }
                                                            break;
                                                        }
                                                    }
                                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            emit(AppEvent::StatusNotice(format!(
                                                "Engine tertanam tidak aktif ({e}). Kamu tetap bisa menggunakan WAHA Remote di Pengaturan."
                                            )));
                                        }
                                    }
                                }

                                let instances = storage.list_instances().await.unwrap_or_default();
                                let accounts = storage.list_accounts().await.unwrap_or_default();
                                let auto_select = accounts
                                    .iter()
                                    .find(|a| a.id == EMBEDDED_ACCOUNT_ID)
                                    .or_else(|| accounts.first())
                                    .map(|a| a.id.clone());

                                if let Some(ref acc_id) = auto_select {
                                    active_account_id = Some(acc_id.clone());
                                    if let Ok(cached_chats) = storage.list_chats(acc_id, 200, 0).await {
                                        emit(AppEvent::ChatsLoaded {
                                            account_id: acc_id.clone(),
                                            chats: cached_chats,
                                            from_cache: true,
                                        });
                                    }
                                }

                                emit(AppEvent::LoadedState {
                                    instances,
                                    accounts,
                                    retention_days,
                                    media_dir: effective_media_dir,
                                    auto_select_account: auto_select,
                                });
                            }
                            AppCommand::AddEmbeddedAccount { session_name } => {
                                let clean = session_name.trim().to_string();
                                if let Err(e) = validate_session_name(&clean) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    EMBEDDED_INSTANCE_ID,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                if let Err(e) = client.create_session(&clean).await {
                                    emit(AppEvent::Error(format!("Gagal membuat akun '{clean}': {e}")));
                                    continue;
                                }

                                let acc_id = format!("{EMBEDDED_INSTANCE_ID}:{clean}");
                                let acc = Account {
                                    id: acc_id.clone(),
                                    instance_id: EMBEDDED_INSTANCE_ID.into(),
                                    session_name: clean.clone(),
                                    me_id: None,
                                    display_name: Some(format!("WhatsApp ({clean})")),
                                    status: "SCAN_QR_CODE".into(),
                                    engine_name: Some("EMBEDDED-WHATSMEOW".into()),
                                    read_only: false,
                                    updated_at: Utc::now(),
                                };
                                let _ = storage.upsert_account(&acc).await;
                                active_account_id = Some(acc_id.clone());
                                active_chat_id = None;

                                let instances = storage.list_instances().await.unwrap_or_default();
                                let accounts = storage.list_accounts().await.unwrap_or_default();
                                emit(AppEvent::LoadedState {
                                    instances,
                                    accounts,
                                    retention_days: DEFAULT_RETENTION_DAYS,
                                    media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                    auto_select_account: Some(acc_id),
                                });

                                // Wait briefly for QR code of the newly created session
                                for _ in 0..15 {
                                    if let Ok(qr_raw) = client.get_qr(&clean).await {
                                        emit(AppEvent::QrLoaded {
                                            session_name: clean.clone(),
                                            qr_raw,
                                        });
                                        break;
                                    }
                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                }
                            }
                            AppCommand::LogoutAccount { account_id } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        let _ = client.logout_session(&acc.session_name).await;
                                    }
                                    let _ = storage.delete_account_and_data(&account_id).await;
                                    emit(AppEvent::AccountWiped {
                                        account_id,
                                        guidance: "Akun telah logout dan cache lokalnya dihapus.".into(),
                                    });
                                    let instances = storage.list_instances().await.unwrap_or_default();
                                    let accounts = storage.list_accounts().await.unwrap_or_default();
                                    emit(AppEvent::LoadedState {
                                        instances,
                                        accounts,
                                        retention_days: DEFAULT_RETENTION_DAYS,
                                        media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                        auto_select_account: None,
                                    });
                                }
                            }
                            AppCommand::TestConnection {
                                base_url,
                                kind,
                                api_key,
                                custom_ca_pem_path,
                            } => {
                                let ca_path = custom_ca_pem_path
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .map(PathBuf::from);
                                match WahaClient::new(&base_url, kind, api_key, ca_path.as_deref()) {
                                    Ok(client) => {
                                        let res = client.test_connection().await;
                                        if !matches!(res, ConnectionTestResult::Ok { .. }) {
                                            let _ = storage
                                                .record_security_event(&SecurityEvent {
                                                    id: Uuid::new_v4().to_string(),
                                                    event_type: "connection_test".into(),
                                                    instance_id: None,
                                                    outcome: res.label(),
                                                    metadata_redacted: format!("mode={}", kind.as_str()),
                                                    created_at: Utc::now(),
                                                })
                                                .await;
                                        }
                                        emit(AppEvent::ConnectionTested(res));
                                    }
                                    Err(e) => {
                                        emit(AppEvent::ConnectionTested(
                                            ConnectionTestResult::InvalidUrl(e.to_string()),
                                        ));
                                    }
                                }
                            }
                            AppCommand::SaveInstance {
                                name,
                                base_url,
                                kind,
                                api_key,
                                custom_ca_pem_path,
                            } => {
                                if let Err(e) = validate_endpoint_url(&base_url, kind) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let instance_id = Uuid::new_v4().to_string();
                                let keyring_entry = format!("instance:{instance_id}");

                                if let Err(e) = keyring.save_secret(&keyring_entry, &api_key) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }

                                let inst = WahaInstance {
                                    id: instance_id,
                                    name: if name.trim().is_empty() {
                                        base_url.clone()
                                    } else {
                                        name.trim().to_string()
                                    },
                                    base_url,
                                    kind,
                                    keyring_entry,
                                    custom_ca_pem_path: custom_ca_pem_path
                                        .filter(|s| !s.trim().is_empty()),
                                    active: true,
                                    created_at: Utc::now(),
                                };

                                match storage.upsert_instance(&inst).await {
                                    Ok(()) => {
                                        emit(AppEvent::InstanceSaved(inst));
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::ConnectWebSocket { instance_id, auth_mode } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                match start_ws_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                    auth_mode,
                                    ws_in_tx.clone(),
                                )
                                .await
                                {
                                    Ok(active) => {
                                        active_ws.insert(instance_id, active);
                                    }
                                    Err(e) => emit(AppEvent::Error(e)),
                                }
                            }
                            AppCommand::DisconnectWebSocket { instance_id } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id,
                                    state: WsConnectionState::Disconnected,
                                });
                            }
                            AppCommand::RefreshSessions {
                                instance_id,
                                include_stopped,
                            } => {
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                match client.list_sessions(include_stopped).await {
                                    Ok(sessions) => {
                                        for s in &sessions {
                                            let acc = Account {
                                                id: format!("{instance_id}:{}", s.name),
                                                instance_id: instance_id.clone(),
                                                session_name: s.name.clone(),
                                                me_id: s.me_id.clone(),
                                                display_name: s.me_push_name.clone(),
                                                status: s.status.clone(),
                                                engine_name: s.engine_name.clone(),
                                                read_only: false,
                                                updated_at: Utc::now(),
                                            };
                                            if let Err(e) = storage.upsert_account(&acc).await {
                                                emit(AppEvent::Error(e.to_string()));
                                            }
                                        }
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::SessionsRefreshed {
                                            instance_id,
                                            sessions,
                                            accounts,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::FetchQr {
                                instance_id,
                                session_name,
                            } => {
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                match client.get_qr(&session_name).await {
                                    Ok(qr_raw) => emit(AppEvent::QrLoaded {
                                        session_name,
                                        qr_raw,
                                    }),
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::SelectAccount { account_id } => {
                                active_account_id = Some(account_id.clone());
                                active_chat_id = None;

                                if let Ok(cached_chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id: account_id.clone(),
                                        chats: cached_chats,
                                        from_cache: true,
                                    });
                                }

                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if !active_ws.contains_key(&acc.instance_id) {
                                        if let Ok(active) = start_ws_for_instance(
                                            &storage,
                                            &keyring,
                                            embedded_api_key.as_deref(),
                                            &acc.instance_id,
                                            WsAuthMode::Header,
                                            ws_in_tx.clone(),
                                        )
                                        .await
                                        {
                                            active_ws.insert(acc.instance_id.clone(), active);
                                        }
                                    }

                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        // Capability nyata (probe embedded /
                                        // fallback resmi remote / terbatas
                                        // bila gagal), bukan tebakan UI.
                                        let is_remote =
                                            acc.instance_id != EMBEDDED_INSTANCE_ID;
                                        let caps =
                                            client.fetch_capabilities(is_remote).await;
                                        emit(AppEvent::CapabilitiesLoaded {
                                            account_id: acc.id.clone(),
                                            capabilities: caps.clone(),
                                        });
                                        if caps.presence {
                                            // Umumkan online agar kontak
                                            // membalas presence; gagal diam
                                            // (subtitle tetap faktual).
                                            let _ = client
                                                .set_own_presence(&acc.session_name, "online")
                                                .await;
                                        }
                                        let mut live_status = acc.status.clone();
                                        if let Ok(sessions) = client.list_sessions(true).await {
                                            if let Some(live) = sessions.iter().find(|s| s.name == acc.session_name) {
                                                live_status = live.status.clone();
                                                if live.status != acc.status {
                                                    let mut updated_acc = acc.clone();
                                                    updated_acc.status = live.status.clone();
                                                    if live.me_id.is_some() {
                                                        updated_acc.me_id = live.me_id.clone();
                                                    }
                                                    if live.me_push_name.is_some() {
                                                        updated_acc.display_name = live.me_push_name.clone();
                                                    }
                                                    let _ = storage.upsert_account(&updated_acc).await;
                                                }
                                            }
                                        }
                                        if live_status == "SCAN_QR_CODE" {
                                            if let Ok(qr_raw) = client.get_qr(&acc.session_name).await {
                                                emit(AppEvent::QrLoaded {
                                                    session_name: acc.session_name.clone(),
                                                    qr_raw,
                                                });
                                            }
                                        } else {
                                            emit(AppEvent::QrCleared);
                                        }

                                        if let Ok(remote_chats) =
                                            client.list_chats(&acc.id, &acc.session_name, 200, 0).await
                                        {
                                            for c in &remote_chats {
                                                let _ = storage.upsert_chat(c).await;
                                            }
                                            if let Ok(updated) = storage.list_chats(&account_id, 200, 0).await {
                                                emit(AppEvent::ChatsLoaded {
                                                    account_id,
                                                    chats: updated,
                                                    from_cache: false,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            AppCommand::SelectChat {
                                account_id,
                                chat_id,
                                send_read_receipt,
                            } => {
                                active_account_id = Some(account_id.clone());
                                active_chat_id = Some(chat_id.clone());
                                // Backfill chat sebelumnya dibatalkan:
                                // tidak menahan SelectChat berikutnya.
                                if let Some(task) = backfill_task.take() {
                                    task.abort();
                                }
                                // Cache lokal dulu (instan), galat jujur
                                // bila gagal — bukan diam/basi.
                                match storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                    Ok(cached) => emit(AppEvent::MessagesLoaded {
                                        account_id: account_id.clone(),
                                        chat_id: chat_id.clone(),
                                        messages: cached,
                                        from_cache: true,
                                    }),
                                    Err(e) => emit(AppEvent::MessagesLoadFailed {
                                        account_id: account_id.clone(),
                                        chat_id: chat_id.clone(),
                                        error: e.to_string(),
                                    }),
                                }
                                // Mark-read HANYA bila syarat UI terpenuhi
                                // (fokus + terbuka + tidak terkunci).
                                if send_read_receipt {
                                    spawn_read_receipt(
                                        storage.clone(),
                                        keyring.clone(),
                                        embedded_api_key.clone(),
                                        account_id.clone(),
                                        chat_id.clone(),
                                        evt_tx.clone(),
                                        ctx.clone(),
                                    );
                                }
                                // Backfill remote di latar (head-of-line
                                // blocking hilang); emit membangunkan UI
                                // via request_repaint di closure emit.
                                spawn_presence(
                                    storage.clone(),
                                    keyring.clone(),
                                    embedded_api_key.clone(),
                                    account_id.clone(),
                                    chat_id.clone(),
                                    evt_tx.clone(),
                                    ctx.clone(),
                                );
                                backfill_task = Some(spawn_backfill(
                                    storage.clone(),
                                    keyring.clone(),
                                    embedded_api_key.clone(),
                                    account_id,
                                    chat_id,
                                    evt_tx.clone(),
                                    ctx.clone(),
                                ));
                            }
                            AppCommand::MarkChatRead {
                                account_id,
                                chat_id,
                            } => {
                                spawn_read_receipt(
                                    storage.clone(),
                                    keyring.clone(),
                                    embedded_api_key.clone(),
                                    account_id,
                                    chat_id,
                                    evt_tx.clone(),
                                    ctx.clone(),
                                );
                            }
                            AppCommand::StartNewChat {
                                account_id,
                                phone_or_jid,
                            } => {
                                let normalized = normalize_chat_id(&phone_or_jid);
                                if normalized.is_empty() {
                                    emit(AppEvent::Error("Nomor WhatsApp tidak valid".into()));
                                    continue;
                                }
                                let chat = Chat {
                                    account_id: account_id.clone(),
                                    chat_id: normalized.clone(),
                                    name: phone_or_jid.trim().to_string(),
                                    unread_count: 0,
                                    last_message_ts: Some(Utc::now().timestamp()),
                                    last_message_preview: None,
                                    picture_ref: None,
                                    is_archived: false,
                                    is_pinned: false,
                                    is_channel: normalized.ends_with("@newsletter"),
                                    ..Default::default()
                                };
                                let _ = storage.upsert_chat(&chat).await;
                                if let Ok(updated) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id: account_id.clone(),
                                        chats: updated,
                                        from_cache: false,
                                    });
                                }
                                active_account_id = Some(account_id.clone());
                                active_chat_id = Some(normalized.clone());
                                let msgs = storage
                                    .list_messages(&account_id, &normalized, 50, 0)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::MessagesLoaded {
                                    account_id,
                                    chat_id: normalized,
                                    messages: msgs,
                                    from_cache: true,
                                });
                            }
                            AppCommand::ReactMessage {
                                account_id,
                                chat_id,
                                message_id,
                                sender_jid,
                                emoji,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal kirim reaksi: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal kirim reaksi: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client
                                            .send_reaction(
                                                &acc.session_name,
                                                &chat_id,
                                                &message_id,
                                                sender_jid.as_deref(),
                                                &emoji,
                                                acc.instance_id != EMBEDDED_INSTANCE_ID,
                                            )
                                            .await
                                        {
                                            Ok(()) => {
                                                backfill_chat(
                                                    &storage,
                                                    &keyring,
                                                    embedded_api_key.as_deref(),
                                                    &account_id,
                                                    &chat_id,
                                                    &emit,
                                                    false,
                                                )
                                                .await;
                                            }
                                            Err(e) => emit(AppEvent::Error(format!("Gagal kirim reaksi: {e}"))),
                                        }
                                    }
                                }
                            }
                            AppCommand::SendMessage {
                                account_id,
                                chat_id,
                                text,
                                reply_to,
                            } => {
                                if let Err(e) = rate_limiter.check_and_record(&account_id) {
                                    emit(AppEvent::SendResult {
                                        chat_id,
                                        outcome: Err(e.to_string()),
                                    });
                                    continue;
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::SendResult {
                                        chat_id,
                                        outcome: Err("Akun tidak ditemukan".into()),
                                    });
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Err(e),
                                        });
                                        continue;
                                    }
                                };

                                let (rid, rsender, rbody) = match &reply_to {
                                    Some((id, snd, b)) => (Some(id.as_str()), Some(snd.as_str()), Some(b.as_str())),
                                    None => (None, None, None),
                                };
                                match client.send_text_with_reply(&acc.session_name, &chat_id, &text, rid, rsender, rbody).await {
                                    Ok(SendOutcome::Sent { message_id }) => {
                                        let msg = Message {
                                            account_id: acc.id.clone(),
                                            message_id: message_id
                                                .clone()
                                                .unwrap_or_else(|| format!("local-{}", Uuid::new_v4())),
                                            chat_id: chat_id.clone(),
                                            direction: MessageDirection::Outbound,
                                            msg_type: "text".into(),
                                            body: text,
                                            media_ref: None,
                                            ack: 1,
                                            timestamp: Utc::now().timestamp(),
                                            is_edited: false,
                                            is_revoked: false,
                                            sender_jid: None,
                                            sender_name: None,
                                            sender_phone: None,
                                            quoted_id: None,
                                            quoted_sender: None,
                                            quoted_body: None,
                                            reaction: None,
                                            ..Default::default()
                                        };
                                        let _ = storage.upsert_message(&msg).await;
                                        if let Ok(fresh) =
                                            storage.list_messages(&acc.id, &chat_id, 50, 0).await
                                        {
                                            emit(AppEvent::MessagesLoaded {
                                                account_id: acc.id.clone(),
                                                chat_id: chat_id.clone(),
                                                messages: fresh,
                                                from_cache: false,
                                            });
                                        }
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::Sent { message_id }),
                                        });
                                    }
                                    Ok(SendOutcome::AmbiguousTimeout) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::AmbiguousTimeout),
                                        });
                                    }
                                    Ok(SendOutcome::ReadOnly403) => {
                                        let mut ro_acc = acc.clone();
                                        ro_acc.read_only = true;
                                        let _ = storage.upsert_account(&ro_acc).await;
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::ReadOnly403),
                                        });
                                    }
                                    Err(e) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Err(e.to_string()),
                                        });
                                    }
                                }
                            }
                            AppCommand::SendMediaFile {
                                account_id,
                                chat_id,
                                path,
                                kind_override,
                                caption,
                            } => {
                                if let Err(e) = rate_limiter.check_and_record(&account_id) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let bytes = match std::fs::read(&path) {
                                    Ok(b) if b.len() <= MAX_MEDIA_BODY_BYTES => b,
                                    Ok(_) => {
                                        emit(AppEvent::Error("Ukuran file melebihi batas 25 MB (FR-011).".into()));
                                        continue;
                                    }
                                    Err(e) => {
                                        emit(AppEvent::Error(format!("Gagal membaca file: {e}")));
                                        continue;
                                    }
                                };
                                let filename = path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("file")
                                    .to_string();
                                let ext = path
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                let (kind, mime) =
                                    classify_media(&ext, kind_override.as_deref());

                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal kirim media: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal kirim media: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client
                                            .send_media(
                                                &acc.session_name,
                                                &chat_id,
                                                kind,
                                                &filename,
                                                mime,
                                                &bytes,
                                                &caption,
                                            )
                                            .await
                                        {
                                            Ok((msg_id, media_ref)) => {
                                                let body = if !caption.trim().is_empty()
                                                    && matches!(
                                                        kind,
                                                        "image" | "video" | "gif" | "document"
                                                    )
                                                {
                                                    caption.clone()
                                                } else {
                                                    match kind {
                                                        "image" => "[Foto]".to_string(),
                                                        "video" => "[Video]".to_string(),
                                                        "gif" => "[GIF]".to_string(),
                                                        "sticker" => "[Stiker]".to_string(),
                                                        "voice" | "audio" => {
                                                            "[Voice Note]".to_string()
                                                        }
                                                        _ => format!("[Dokumen] {filename}"),
                                                    }
                                                };
                                                let msg = Message {
                                                    account_id: acc.id.clone(),
                                                    message_id: msg_id.unwrap_or_else(|| {
                                                        format!("local-{}", Uuid::new_v4())
                                                    }),
                                                    chat_id: chat_id.clone(),
                                                    direction: MessageDirection::Outbound,
                                                    msg_type: if kind == "voice" { "audio" } else { kind }.into(),
                                                    body,
                                                    media_ref,
                                                    ack: 1,
                                                    timestamp: Utc::now().timestamp(),
                                                    is_edited: false,
                                                    is_revoked: false,
                                                    sender_jid: None,
                                                    sender_name: None,
                                                    sender_phone: None,
                                                    quoted_id: None,
                                                    quoted_sender: None,
                                                    quoted_body: None,
                                                    reaction: None,
                                                    ..Default::default()
                                                };
                                                let _ = storage.upsert_message(&msg).await;
                                                if let Ok(fresh) =
                                                    storage.list_messages(&acc.id, &chat_id, 50, 0).await
                                                {
                                                    emit(AppEvent::MessagesLoaded {
                                                        account_id: acc.id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        messages: fresh,
                                                        from_cache: false,
                                                    });
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(if caption
                                                .trim()
                                                .is_empty()
                                            {
                                                format!("Gagal kirim media: {e}")
                                            } else {
                                                format!(
                                                    "Gagal kirim media: {e}. Caption Anda: {caption}"
                                                )
                                            })),
                                        }
                                    }
                                }
                            }
                            AppCommand::SendStickerByHash {
                                account_id,
                                chat_id,
                                sha256,
                            } => {
                                if let Err(e) = rate_limiter.check_and_record(&account_id) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal kirim stiker: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal kirim stiker: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client.download_sticker(&sha256).await {
                                            Ok(bytes) => {
                                                match client
                                                    .send_media(
                                                        &acc.session_name,
                                                        &chat_id,
                                                        "sticker",
                                                        "sticker.webp",
                                                        "image/webp",
                                                        &bytes,
                                                        "",
                                                    )
                                                    .await
                                                {
                                                    Ok((msg_id, media_ref)) => {
                                                        let msg = Message {
                                                            account_id: acc.id.clone(),
                                                            message_id: msg_id.unwrap_or_else(|| {
                                                                format!("local-{}", Uuid::new_v4())
                                                            }),
                                                            chat_id: chat_id.clone(),
                                                            direction: MessageDirection::Outbound,
                                                            msg_type: "sticker".into(),
                                                            body: "[Stiker]".into(),
                                                            media_ref,
                                                            ack: 1,
                                                            timestamp: Utc::now().timestamp(),
                                                            is_edited: false,
                                                            is_revoked: false,
                                                            sender_jid: None,
                                                            sender_name: None,
                                                            sender_phone: None,
                                                            quoted_id: None,
                                                            quoted_sender: None,
                                                            quoted_body: None,
                                                            reaction: None,
                                                            ..Default::default()
                                                        };
                                                        let _ = storage.upsert_message(&msg).await;
                                                        if let Ok(fresh) =
                                                            storage.list_messages(&acc.id, &chat_id, 50, 0).await
                                                        {
                                                            emit(AppEvent::MessagesLoaded {
                                                                account_id: acc.id.clone(),
                                                                chat_id: chat_id.clone(),
                                                                messages: fresh,
                                                                from_cache: false,
                                                            });
                                                        }
                                                    }
                                                    Err(e) => emit(AppEvent::Error(format!("Gagal kirim stiker: {e}"))),
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(format!("Gagal muat stiker: {e}"))),
                                        }
                                    }
                                }
                            }
                            AppCommand::SendVoiceBytes {
                                account_id,
                                chat_id,
                                filename,
                                bytes,
                            } => {
                                if let Err(e) = rate_limiter.check_and_record(&account_id) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal kirim voice note: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal kirim voice note: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client
                                            .send_media(
                                                &acc.session_name,
                                                &chat_id,
                                                "voice",
                                                &filename,
                                                "audio/wav",
                                                &bytes,
                                                "",
                                            )
                                            .await
                                        {
                                            Ok((msg_id, media_ref)) => {
                                                let msg = Message {
                                                    account_id: acc.id.clone(),
                                                    message_id: msg_id.unwrap_or_else(|| {
                                                        format!("local-{}", Uuid::new_v4())
                                                    }),
                                                    chat_id: chat_id.clone(),
                                                    direction: MessageDirection::Outbound,
                                                    msg_type: "audio".into(),
                                                    body: "[Voice Note]".into(),
                                                    media_ref,
                                                    ack: 1,
                                                    timestamp: Utc::now().timestamp(),
                                                    is_edited: false,
                                                    is_revoked: false,
                                                    sender_jid: None,
                                                    sender_name: None,
                                                    sender_phone: None,
                                                    quoted_id: None,
                                                    quoted_sender: None,
                                                    quoted_body: None,
                                                    reaction: None,
                                                    ..Default::default()
                                                };
                                                let _ = storage.upsert_message(&msg).await;
                                                if let Ok(fresh) =
                                                    storage.list_messages(&acc.id, &chat_id, 50, 0).await
                                                {
                                                    emit(AppEvent::MessagesLoaded {
                                                        account_id: acc.id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        messages: fresh,
                                                        from_cache: false,
                                                    });
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(format!("Gagal kirim voice note: {e}"))),
                                        }
                                    }
                                }
                            }
                            AppCommand::StarMessage {
                                account_id,
                                chat_id,
                                message_id,
                                starred,
                            } => {
                                // Lokal dulu (optimistis, UI sudah menandai),
                                // lalu sinkron app-state ke engine.
                                let _ = storage
                                    .set_message_starred(&account_id, &message_id, starred)
                                    .await;
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Bintang tersimpan lokal; akun tidak ditemukan untuk sinkronisasi."
                                            .into(),
                                    ));
                                    continue;
                                };
                                match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(client) => {
                                        if let Err(e) = client
                                            .sync_chat_state(
                                                &acc.session_name,
                                                &chat_id,
                                                &ChatAppStateMutation::StarMessage {
                                                    message_id,
                                                    starred,
                                                },
                                            )
                                            .await
                                        {
                                            emit(AppEvent::StatusNotice(format!(
                                                "Bintang tersimpan lokal; sinkronisasi gagal: {e}"
                                            )));
                                        }
                                    }
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Bintang tersimpan lokal; client tidak tersedia ({e})."
                                    ))),
                                }
                            }
                            AppCommand::FetchMedia {
                                account_id,
                                message_id,
                                open_after,
                                thumb_only,
                            } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    let client_opt = if let Some(c) = client_cache.get(&acc.instance_id) {
                                        Some(c.clone())
                                    } else if let Ok(c) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        client_cache.insert(acc.instance_id.clone(), c.clone());
                                        Some(c)
                                    } else {
                                        None
                                    };
                                    if let Some(client) = client_opt {
                                        let evt_tx_bg = evt_tx.clone();
                                        let ctx_bg = ctx.clone();
                                        let sess = acc.session_name.clone();
                                        let is_embedded = acc.instance_id == EMBEDDED_INSTANCE_ID;
                                        let media_root = managed_media_dir.clone();
                                        tokio::spawn(async move {
                                            match client.download_media(&sess, &message_id, thumb_only).await {
                                                Ok(dl) => {
                                                    let safe_path = resolve_safe_media_path(
                                                        &media_root,
                                                        is_embedded,
                                                        &message_id,
                                                        &dl,
                                                    );
                                                    if open_after {
                                                        match safe_path {
                                                            Ok(lp) => {
                                                                let _ = evt_tx_bg.send(AppEvent::MediaFileReady {
                                                                    message_id,
                                                                    local_path: lp.to_string_lossy().to_string(),
                                                                });
                                                                ctx_bg.request_repaint();
                                                            }
                                                            Err(err) => {
                                                                let _ = evt_tx_bg.send(AppEvent::Error(format!(
                                                                    "Media ditolak oleh kebijakan keamanan: {err}"
                                                                )));
                                                                ctx_bg.request_repaint();
                                                            }
                                                        }
                                                    } else if let Some(img) = decode_color_image(&dl.bytes) {
                                                        let _ = evt_tx_bg.send(AppEvent::MediaImageLoaded {
                                                            message_id,
                                                            image: img,
                                                            local_path: safe_path
                                                                .ok()
                                                                .map(|p| p.to_string_lossy().to_string()),
                                                        });
                                                        ctx_bg.request_repaint();
                                                    }
                                                }
                                                Err(e) => {
                                                    if open_after {
                                                        let _ = evt_tx_bg.send(AppEvent::Error(format!("Gagal mengunduh media: {e}")));
                                                        ctx_bg.request_repaint();
                                                    }
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                            AppCommand::FetchAvatar {
                                account_id,
                                chat_id,
                            } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    let client_opt = if let Some(c) = client_cache.get(&acc.instance_id) {
                                        Some(c.clone())
                                    } else if let Ok(c) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        client_cache.insert(acc.instance_id.clone(), c.clone());
                                        Some(c)
                                    } else {
                                        None
                                    };
                                    if let Some(client) = client_opt {
                                        let evt_tx_bg = evt_tx.clone();
                                        let ctx_bg = ctx.clone();
                                        let sess = acc.session_name.clone();
                                        tokio::spawn(async move {
                                            if let Ok(bytes) = client.download_avatar(&sess, &chat_id).await {
                                                if let Some(img) = decode_circular_avatar(&bytes, 48) {
                                                    let _ = evt_tx_bg.send(AppEvent::AvatarLoaded {
                                                        chat_id,
                                                        image: img,
                                                    });
                                                    ctx_bg.request_repaint();
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                            AppCommand::LoadStatuses { account_id } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        let evt_tx_bg = evt_tx.clone();
                                        let ctx_bg = ctx.clone();
                                        let sess = acc.session_name.clone();
                                        tokio::spawn(async move {
                                            if let Ok(list) = client.list_statuses(&sess).await {
                                                let _ = evt_tx_bg.send(AppEvent::StatusesLoaded(list));
                                                ctx_bg.request_repaint();
                                            }
                                        });
                                    }
                                }
                            }
                            AppCommand::LoadStickers { account_id } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        if let Ok(list) = client.list_stickers(&acc.session_name).await {
                                            let mut decoded = Vec::new();
                                            for item in list.into_iter().take(40) {
                                                if let Ok(bytes) = client.download_sticker(&item.sha256).await {
                                                    if let Some(img) = decode_color_image(&bytes) {
                                                        decoded.push((item.sha256, img));
                                                    }
                                                }
                                            }
                                            emit(AppEvent::StickersLoaded(decoded));
                                        }
                                    }
                                }
                            }
                            AppCommand::SearchLocal { account_id, query } => {
                                match storage.search_messages(&account_id, &query, 50).await {
                                    Ok(results) => emit(AppEvent::SearchResults(results)),
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::WipeAccount { account_id } => {
                                match storage.delete_account_and_data(&account_id).await {
                                    Ok(()) => {
                                        emit(AppEvent::AccountWiped {
                                            account_id,
                                            guidance: "Cache pesan dan metadata akun lokal telah dihapus.".into(),
                                        });
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::WipeInstance { instance_id } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                if instance_id == EMBEDDED_INSTANCE_ID {
                                    embedded_engine.take();
                                    embedded_api_key = None;
                                    let _ = std::fs::remove_dir_all(data_dir.join("engine"));
                                    let _ = std::fs::remove_dir_all(data_dir.join("media"));
                                } else if let Ok(instances) = storage.list_instances().await {
                                    if let Some(inst) = instances.into_iter().find(|i| i.id == instance_id) {
                                        let _ = keyring.delete_secret(&inst.keyring_entry);
                                    }
                                }
                                match storage.delete_instance(&instance_id).await {
                                    Ok(()) => {
                                        emit(AppEvent::QrCleared);
                                        emit(AppEvent::InstanceWiped {
                                            instance_id,
                                            guidance: "Instance, seluruh cache lokal, media, sesi lokal, dan secret di OS Keyring telah dihapus (FR-017).".into(),
                                        });
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::UpdateRetentionDays(days) => {
                                let clamped = days.clamp(1, 365);
                                let _ = storage
                                    .set_setting("retention_days", &clamped.to_string())
                                    .await;
                                let pruned = storage.prune_older_than(clamped).await.unwrap_or(0);
                                emit(AppEvent::StatusNotice(format!(
                                    "Retensi diperbarui menjadi {clamped} hari ({pruned} entri lama dipangkas)."
                                )));
                            }
                            AppCommand::UpdateMediaDir(dir_str) => {
                                let trimmed = dir_str.trim().to_string();
                                let _ = storage.set_setting("media_dir", &trimmed).await;
                                if !trimmed.is_empty() {
                                    managed_media_dir = PathBuf::from(&trimmed);
                                }
                                emit(AppEvent::StatusNotice(format!(
                                    "Folder media disimpan ({trimmed}). Mulai ulang WahaDesk agar engine memakai folder baru."
                                )));
                            }
                            AppCommand::LoadSecurityEvents => {
                                let evs = storage.list_security_events(50).await.unwrap_or_default();
                                emit(AppEvent::SecurityEventsLoaded(evs));
                            }
                            AppCommand::FetchGroupInfo {
                                account_id,
                                group_jid,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::GroupInfoFailed { chat_id: group_jid });
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(_) => {
                                        emit(AppEvent::GroupInfoFailed { chat_id: group_jid });
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client.get_group_info(&acc.session_name, &group_jid).await {
                                            Ok(meta) => {
                                                let _ = storage
                                                    .update_chat_group_metadata(
                                                        &account_id,
                                                        &group_jid,
                                                        Some(&meta.description),
                                                        meta.community_jid.as_deref(),
                                                        meta.participant_count as i64,
                                                    )
                                                    .await;
                                                emit(AppEvent::GroupInfoLoaded(meta));
                                            }
                                            Err(e) => {
                                                emit(AppEvent::GroupInfoFailed {
                                                    chat_id: group_jid.clone(),
                                                });
                                                emit(AppEvent::StatusNotice(format!(
                                                    "Info grup tidak tersedia dari engine: {e}"
                                                )));
                                            }
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadCommunities { account_id } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        match client.list_communities(&acc.session_name).await {
                                            Ok(list) => emit(AppEvent::CommunitiesLoaded(list)),
                                            Err(e) => emit(AppEvent::StatusNotice(format!(
                                                "Komunitas tidak tersedia: {e}"
                                            ))),
                                        }
                                    }
                                }
                            }
                            AppCommand::SetChatArchived {
                                account_id,
                                chat_id,
                                archived,
                            } => {
                                let _ = storage
                                    .set_chat_archived(&account_id, &chat_id, archived)
                                    .await;
                                // Banner mengikuti hasil sync nyata:
                                // remote = endpoint arsip resmi WAHA,
                                // embedded = appstate. Gagal = lokal saja.
                                let outcome = sync_chat_state_honest(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &account_id,
                                    &chat_id,
                                    ChatAppStateMutation::Archive { archived },
                                )
                                .await;
                                let verb = if archived {
                                    "diarsipkan"
                                } else {
                                    "dibatalkan dari arsip"
                                };
                                emit(AppEvent::StatusNotice(match outcome {
                                    Ok(true) => format!(
                                        "Obrolan {verb} dan tersinkron ke WhatsApp."
                                    ),
                                    Ok(false) => format!(
                                        "Obrolan {verb} hanya di WahaDesk (engine tidak menyinkronkan arsip)."
                                    ),
                                    Err(e) => format!(
                                        "Obrolan {verb} hanya di WahaDesk (sinkron gagal: {e})."
                                    ),
                                }));
                                if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id,
                                        chats,
                                        from_cache: false,
                                    });
                                }
                            }
                            AppCommand::SetChatFavorite {
                                account_id,
                                chat_id,
                                favorite,
                            } => {
                                let _ = storage
                                    .set_chat_favorite(&account_id, &chat_id, favorite)
                                    .await;
                                if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id,
                                        chats,
                                        from_cache: false,
                                    });
                                }
                            }
                            AppCommand::SetChatMuted {
                                account_id,
                                chat_id,
                                muted_until,
                            } => {
                                let _ = storage
                                    .set_chat_muted(&account_id, &chat_id, muted_until)
                                    .await;
                                // WAHA resmi tidak punya mute chat:
                                // remote = lokal saja, banner jujur.
                                let outcome = sync_chat_state_honest(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &account_id,
                                    &chat_id,
                                    ChatAppStateMutation::Mute { muted_until },
                                )
                                .await;
                                let verb = if muted_until.is_some() {
                                    "Notifikasi obrolan disenyapkan"
                                } else {
                                    "Notifikasi obrolan dibunyikan kembali"
                                };
                                emit(AppEvent::StatusNotice(match outcome {
                                    Ok(true) => format!("{verb} dan tersinkron ke WhatsApp."),
                                    Ok(false) => format!(
                                        "{verb} hanya di WahaDesk (WAHA Remote tidak mendukung senyap chat)."
                                    ),
                                    Err(e) => format!(
                                        "{verb} hanya di WahaDesk (sinkron gagal: {e})."
                                    ),
                                }));
                                if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id,
                                        chats,
                                        from_cache: false,
                                    });
                                }
                            }
                            AppCommand::SetChatPinned {
                                account_id,
                                chat_id,
                                pinned,
                            } => {
                                let _ = storage.set_chat_pinned(&account_id, &chat_id, pinned).await;
                                let outcome = sync_chat_state_honest(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &account_id,
                                    &chat_id,
                                    ChatAppStateMutation::Pin { pinned },
                                )
                                .await;
                                let verb = if pinned {
                                    "Obrolan disematkan"
                                } else {
                                    "Sematan obrolan dilepas"
                                };
                                emit(AppEvent::StatusNotice(match outcome {
                                    Ok(true) => format!("{verb} dan tersinkron ke WhatsApp."),
                                    Ok(false) => format!(
                                        "{verb} hanya di WahaDesk (WAHA Remote tidak mendukung sematan chat)."
                                    ),
                                    Err(e) => format!(
                                        "{verb} hanya di WahaDesk (sinkron gagal: {e})."
                                    ),
                                }));
                                if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id,
                                        chats,
                                        from_cache: false,
                                    });
                                }
                            }
                            AppCommand::SetChatLocked {
                                account_id,
                                chat_id,
                                locked,
                            } => {
                                let _ = storage.set_chat_locked(&account_id, &chat_id, locked).await;
                                if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id,
                                        chats,
                                        from_cache: false,
                                    });
                                }
                            }
                            AppCommand::SetTyping {
                                account_id,
                                chat_id,
                                typing,
                            } => {
                                // Best-effort: gagal (embedded kustom
                                // tanpa endpoint) tidak dipalsukan dan
                                // tidak mengganggu composer.
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        if let Err(e) = client
                                            .set_typing(&acc.session_name, &chat_id, typing)
                                            .await
                                        {
                                            tracing::debug!(error = %e, "set_typing gagal");
                                        }
                                    }
                                }
                            }
                            AppCommand::HideMessagesLocal {
                                account_id,
                                chat_id,
                                message_ids,
                            } => {
                                let count = message_ids.len();
                                match storage
                                    .hide_messages_local(&account_id, &message_ids)
                                    .await
                                {
                                    Ok(()) => {
                                        if let Ok(fresh) = storage
                                            .list_messages(&account_id, &chat_id, 50, 0)
                                            .await
                                        {
                                            emit(AppEvent::MessagesLoaded {
                                                account_id,
                                                chat_id,
                                                messages: fresh,
                                                from_cache: false,
                                            });
                                        }
                                        emit(AppEvent::StatusNotice(format!(
                                            "{count} pesan disembunyikan di komputer ini; pesan tetap ada di WhatsApp."
                                        )));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal menyembunyikan pesan lokal: {e}"
                                    ))),
                                }
                            }
                            AppCommand::DeleteMessagesForEveryone {
                                account_id,
                                chat_id,
                                message_ids,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await
                                else {
                                    emit(AppEvent::Error(
                                        "Gagal hapus untuk semua: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal hapus untuk semua: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                let mut done = 0usize;
                                let mut last_err: Option<String> = None;
                                for mid in &message_ids {
                                    match client
                                        .delete_message_for_everyone(
                                            &acc.session_name,
                                            &chat_id,
                                            mid,
                                        )
                                        .await
                                    {
                                        Ok(()) => {
                                            let _ = storage
                                                .delete_message_local(&account_id, mid)
                                                .await;
                                            done += 1;
                                        }
                                        Err(e) => last_err = Some(e.to_string()),
                                    }
                                }
                                if let Ok(fresh) =
                                    storage.list_messages(&account_id, &chat_id, 50, 0).await
                                {
                                    emit(AppEvent::MessagesLoaded {
                                        account_id,
                                        chat_id,
                                        messages: fresh,
                                        from_cache: false,
                                    });
                                }
                                if done > 0 {
                                    emit(AppEvent::StatusNotice(format!(
                                        "{done} pesan dihapus untuk semua orang."
                                    )));
                                }
                                if let Some(e) = last_err {
                                    emit(AppEvent::Error(format!(
                                        "Sebagian pesan gagal dihapus untuk semua: {e}"
                                    )));
                                }
                            }
                            AppCommand::ClearChatMessages {
                                account_id,
                                chat_id,
                            } => {
                                match storage.clear_chat_messages(&account_id, &chat_id).await {
                                    Ok(n) => {
                                        emit(AppEvent::MessagesLoaded {
                                            account_id: account_id.clone(),
                                            chat_id,
                                            messages: Vec::new(),
                                            from_cache: false,
                                        });
                                        if let Ok(chats) =
                                            storage.list_chats(&account_id, 200, 0).await
                                        {
                                            emit(AppEvent::ChatsLoaded {
                                                account_id,
                                                chats,
                                                from_cache: false,
                                            });
                                        }
                                        emit(AppEvent::StatusNotice(format!(
                                            "{n} pesan dibersihkan secara lokal di komputer ini."
                                        )));
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::LeaveGroup {
                                account_id,
                                group_jid,
                            } => {
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        match client.leave_group(&acc.session_name, &group_jid).await {
                                            Ok(()) => {
                                                emit(AppEvent::StatusNotice(
                                                    "Anda telah keluar dari grup.".into(),
                                                ));
                                                if let Ok(chats) =
                                                    storage.list_chats(&account_id, 200, 0).await
                                                {
                                                    emit(AppEvent::ChatsLoaded {
                                                        account_id,
                                                        chats,
                                                        from_cache: false,
                                                    });
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(format!(
                                                "Gagal keluar dari grup: {e}"
                                            ))),
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadLabels { account_id } => {
                                let _ = storage.seed_default_labels(&account_id).await;
                                let labels = storage.list_labels(&account_id).await.unwrap_or_default();
                                let chat_labels = storage
                                    .list_chat_labels_map(&account_id)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::LabelsLoaded {
                                    labels,
                                    chat_labels,
                                });
                            }
                            AppCommand::CreateLabel {
                                account_id,
                                name,
                                color_hex,
                            } => {
                                match storage.create_label(&account_id, &name, &color_hex).await {
                                    Ok(_) => {
                                        let labels =
                                            storage.list_labels(&account_id).await.unwrap_or_default();
                                        let chat_labels = storage
                                            .list_chat_labels_map(&account_id)
                                            .await
                                            .unwrap_or_default();
                                        emit(AppEvent::LabelsLoaded {
                                            labels,
                                            chat_labels,
                                        });
                                        emit(AppEvent::StatusNotice(format!(
                                            "Daftar '{name}' berhasil dibuat."
                                        )));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal membuat daftar: {e}"
                                    ))),
                                }
                            }
                            AppCommand::DeleteLabel {
                                account_id,
                                label_id,
                            } => {
                                let _ = storage.delete_label(&account_id, &label_id).await;
                                let labels = storage.list_labels(&account_id).await.unwrap_or_default();
                                let chat_labels = storage
                                    .list_chat_labels_map(&account_id)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::LabelsLoaded {
                                    labels,
                                    chat_labels,
                                });
                            }
                            AppCommand::ToggleChatLabel {
                                account_id,
                                chat_id,
                                label_id,
                            } => {
                                let _ = storage
                                    .toggle_chat_label(&account_id, &chat_id, &label_id)
                                    .await;
                                let labels = storage.list_labels(&account_id).await.unwrap_or_default();
                                let chat_labels = storage
                                    .list_chat_labels_map(&account_id)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::LabelsLoaded {
                                    labels,
                                    chat_labels,
                                });
                            }
                            AppCommand::PostStatus {
                                account_id,
                                payload,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal publikasikan status: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal publikasikan status: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client.post_status(&acc.session_name, &payload).await {
                                            Ok(_) => {
                                                emit(AppEvent::StatusNotice(
                                                    "Status berhasil dipublikasikan.".into(),
                                                ));
                                                if let Ok(list) =
                                                    client.list_statuses(&acc.session_name).await
                                                {
                                                    emit(AppEvent::StatusesLoaded(list));
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(format!(
                                                "Gagal mempublikasikan status: {e}"
                                            ))),
                                        }
                                    }
                                }
                            }
                            AppCommand::PostStatusMediaFile {
                                account_id,
                                path,
                                caption,
                            } => {
                                let bytes = match tokio::fs::read(&path).await {
                                    Ok(b) if b.len() <= MAX_MEDIA_BODY_BYTES => b,
                                    Ok(_) => {
                                        emit(AppEvent::Error(
                                            "Ukuran file status melebihi batas maksimum.".into(),
                                        ));
                                        continue;
                                    }
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal membaca berkas status: {e}"
                                        )));
                                        continue;
                                    }
                                };
                                let filename = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("status.bin")
                                    .to_string();
                                let ext = path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                let (media_kind, mimetype) = match ext.as_str() {
                                    "mp4" | "mov" | "webm" => ("video", "video/mp4"),
                                    "png" => ("image", "image/png"),
                                    "webp" => ("image", "image/webp"),
                                    _ => ("image", "image/jpeg"),
                                };
                                use base64::Engine as _;
                                let payload = StatusPostPayload::Media {
                                    media_kind: media_kind.to_string(),
                                    filename,
                                    mimetype: mimetype.to_string(),
                                    data_base64: base64::engine::general_purpose::STANDARD
                                        .encode(&bytes),
                                    caption,
                                };
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error(
                                        "Gagal publikasikan status media: akun tidak ditemukan.".into(),
                                    ));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!(
                                            "Gagal publikasikan status media: client tidak tersedia ({e})."
                                        )));
                                        continue;
                                    }
                                };
                                {
                                    {
                                        match client.post_status(&acc.session_name, &payload).await {
                                            Ok(_) => {
                                                emit(AppEvent::StatusNotice(
                                                    "Status media berhasil dipublikasikan.".into(),
                                                ));
                                                if let Ok(list) =
                                                    client.list_statuses(&acc.session_name).await
                                                {
                                                    emit(AppEvent::StatusesLoaded(list));
                                                }
                                            }
                                            Err(e) => emit(AppEvent::Error(format!(
                                                "Gagal mempublikasikan status media: {e}"
                                            ))),
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadMediaHub {
                                account_id,
                                chat_id,
                                tab,
                                query,
                                sort,
                                cursor_ts,
                            } => {
                                let append = cursor_ts.is_some();
                                match storage
                                    .list_media_hub_items(
                                        &account_id,
                                        chat_id.as_deref(),
                                        tab,
                                        query.as_deref(),
                                        sort,
                                        cursor_ts,
                                        60,
                                    )
                                    .await
                                {
                                    Ok(items) => emit(AppEvent::MediaHubLoaded {
                                        scope_chat_id: chat_id,
                                        tab,
                                        items,
                                        append,
                                    }),
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal memuat Media Hub: {e}"
                                    ))),
                                }
                            }
                            AppCommand::SaveSetting { key, value } => {
                                let _ = storage.set_setting(&key, &value).await;
                            }
                            AppCommand::LoadSetting { key } => {
                                let value = storage.get_setting(&key).await.ok().flatten();
                                emit(AppEvent::SettingLoaded { key, value });
                            }
                            AppCommand::SaveAssistantProvider {
                                config,
                                api_key_opt,
                            } => {
                                if let Some(key) = api_key_opt.filter(|s| !s.trim().is_empty()) {
                                    if let Err(e) = wahadesk_assistant::store_provider_api_key(
                                        &config.secret_ref,
                                        key.trim(),
                                    ) {
                                        emit(AppEvent::Error(format!(
                                            "Gagal menyimpan API key ke OS Keyring: {e}"
                                        )));
                                        continue;
                                    }
                                }
                                let rec = wahadesk_storage::AiProviderRecord {
                                    id: config.id.clone(),
                                    name: config.name.clone(),
                                    kind: config.kind.as_str().to_string(),
                                    base_url: config.base_url.clone(),
                                    model: config.model.clone(),
                                    secret_ref: config.secret_ref.clone(),
                                    supports_tools: true,
                                    consented_at: Some(Utc::now().timestamp()),
                                    created_at: Utc::now().timestamp(),
                                };
                                match storage.upsert_ai_provider(&rec).await {
                                    Ok(()) => emit(AppEvent::StatusNotice(
                                        "Penyedia Asisten AI tersimpan aman (API key di OS Keyring)."
                                            .into(),
                                    )),
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::TestAssistantProvider {
                                config,
                                api_key_opt,
                            } => {
                                let secret = match api_key_opt.filter(|s| !s.trim().is_empty()) {
                                    Some(raw) => wahadesk_assistant::ProviderSecret::new(raw),
                                    None => wahadesk_assistant::load_provider_api_key(
                                        &config.secret_ref,
                                    )
                                    .unwrap_or_default(),
                                };
                                match wahadesk_assistant::build_provider(config, secret) {
                                    Ok(prov) => {
                                        let evt_bg = evt_tx.clone();
                                        let ctx_bg = ctx.clone();
                                        tokio::spawn(async move {
                                            let msg = match wahadesk_assistant::test_provider_connection(
                                                prov.as_ref(),
                                            )
                                            .await
                                            {
                                                Ok(rep) => format!("{} ({})", rep.message, rep.endpoint_url),
                                                Err(e) => format!("Tes koneksi gagal: {e}"),
                                            };
                                            let _ = evt_bg.send(AppEvent::AssistantProviderTested(msg));
                                            ctx_bg.request_repaint();
                                        });
                                    }
                                    Err(e) => emit(AppEvent::AssistantProviderTested(format!(
                                        "Konfigurasi tidak valid: {e}"
                                    ))),
                                }
                            }
                            AppCommand::SetAssistantToolPolicy {
                                account_id,
                                tool_name,
                                mode,
                            } => {
                                let _ = storage
                                    .upsert_tool_policy(&account_id, &tool_name, &mode)
                                    .await;
                            }
                            AppCommand::LoadAssistantAudit { account_id } => {
                                let rows = storage
                                    .list_ai_audit(&account_id, 100)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::AssistantAuditLoaded(rows));
                            }
                            AppCommand::ClearAssistantAudit { account_id } => {
                                let _ = storage.clear_ai_audit(&account_id).await;
                                emit(AppEvent::AssistantAuditLoaded(Vec::new()));
                            }
                            AppCommand::ClearAssistantHistory { account_id } => {
                                let _ = storage.clear_assistant_history(&account_id).await;
                                emit(AppEvent::StatusNotice(
                                    "Riwayat percakapan asisten dihapus.".into(),
                                ));
                            }
                            AppCommand::LoadCalls { account_id } => {
                                let rows = storage
                                    .list_calls(&account_id, 100)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::CallsLoaded(rows));
                            }
                            AppCommand::SaveCallRecord { record } => {
                                let acc_id = record.account_id.clone();
                                if let Err(e) = storage.upsert_call_record(&record).await {
                                    emit(AppEvent::Error(format!(
                                        "Gagal menyimpan riwayat panggilan: {e}"
                                    )));
                                } else {
                                    let rows = storage
                                        .list_calls(&acc_id, 100)
                                        .await
                                        .unwrap_or_default();
                                    emit(AppEvent::CallsLoaded(rows));
                                }
                            }
                        }
                    }
                    else => break,
                }
            }
        });
    });

    WorkerHandle { cmd_tx, evt_rx }
}

fn decode_color_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (dyn_img.width(), dyn_img.height());
    // Enforce FR-011 16-megapixel decompression bomb cap
    if (w as u64) * (h as u64) > 16_000_000 {
        return None;
    }
    let resized = if w > 384 || h > 384 {
        dyn_img.thumbnail(384, 384)
    } else {
        dyn_img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn normalize_chat_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('@') {
        return trimmed.to_string();
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        String::new()
    } else {
        format!("{digits}@s.whatsapp.net")
    }
}

async fn start_ws_for_instance(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    instance_id: &str,
    auth_mode: WsAuthMode,
    ws_in_tx: tokio_mpsc::Sender<(String, WsClientEvent)>,
) -> Result<ActiveWs, String> {
    let instances = storage.list_instances().await.map_err(|e| e.to_string())?;
    let inst = instances
        .into_iter()
        .find(|i| i.id == instance_id)
        .ok_or_else(|| "Instance WAHA tidak ditemukan".to_string())?;

    let api_key = if instance_id == EMBEDDED_INSTANCE_ID {
        embedded_api_key
            .map(|s| s.to_string())
            .ok_or_else(|| "Engine lokal tertanam belum aktif".to_string())?
    } else {
        keyring
            .load_secret(&inst.keyring_entry)
            .map_err(|e| e.to_string())?
    };

    let (mut rx, listener_handle) = spawn_ws_listener(WsConfig {
        base_url: inst.base_url,
        mode: inst.kind,
        session_filter: "*".into(),
        api_key,
        auth_mode,
    });

    let inst_id_owned = instance_id.to_string();
    let forwarder_handle = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ws_in_tx.send((inst_id_owned.clone(), ev)).await.is_err() {
                break;
            }
        }
    });

    Ok(ActiveWs {
        listener_handle,
        forwarder_handle,
        was_reconnecting: false,
    })
}

async fn handle_waha_ws_event<F>(
    storage: &Storage,
    instance_id: &str,
    env: WsEnvelopeDto,
    active_chat: Option<(&str, &str)>,
    emit: &F,
) where
    F: Fn(AppEvent),
{
    let session = env.session.as_deref().unwrap_or("default");
    let account_id = format!("{instance_id}:{session}");
    let event_id = env.dedupe_event_id();
    let now_ts = Utc::now().timestamp();

    match env.event.as_str() {
        "message" | "message.any" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let msg = dto.into_domain(&account_id, "unknown");
                let is_active_chat = active_chat
                    .map(|(acc, chat)| acc == account_id && chat == msg.chat_id)
                    .unwrap_or(false);
                let contact_name = if msg.direction == MessageDirection::Inbound
                    && !msg.chat_id.ends_with("@g.us")
                    && !msg.chat_id.ends_with("@newsletter")
                {
                    msg.sender_name.as_deref()
                } else {
                    None
                };

                match storage
                    .process_incoming_message_tx(
                        &account_id,
                        &event_id,
                        now_ts,
                        &msg,
                        contact_name,
                        is_active_chat,
                    )
                    .await
                {
                    Ok(true) => {
                        emit(AppEvent::IncomingMessage {
                            account_id,
                            chat_id: msg.chat_id.clone(),
                            message: msg,
                        });
                    }
                    Ok(false) => {}
                    Err(e) => {
                        tracing::error!(error = %e, "Transaksi event pesan gagal; event tidak ditandai seen");
                    }
                }
            }
        }
        "message.edited" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let mut msg = dto.into_domain(&account_id, "unknown");
                msg.is_edited = true;
                if matches!(
                    storage
                        .process_message_mutation_tx(&account_id, &event_id, now_ts, &msg)
                        .await,
                    Ok(true)
                ) {
                    emit(AppEvent::IncomingMessage {
                        account_id,
                        chat_id: msg.chat_id.clone(),
                        message: msg,
                    });
                }
            }
        }
        "message.revoked" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let mut msg = dto.into_domain(&account_id, "unknown");
                msg.is_revoked = true;
                if matches!(
                    storage
                        .process_message_mutation_tx(&account_id, &event_id, now_ts, &msg)
                        .await,
                    Ok(true)
                ) {
                    emit(AppEvent::IncomingMessage {
                        account_id,
                        chat_id: msg.chat_id.clone(),
                        message: msg,
                    });
                }
            }
        }
        "message.ack" => {
            if let Some((chat_id, message_id, ack)) = parse_ack_payload(&env.payload) {
                let _ = storage
                    .update_message_ack(&account_id, &message_id, ack)
                    .await;
                emit(AppEvent::MessageAck {
                    account_id,
                    chat_id,
                    message_id,
                    ack,
                });
            }
        }
        "presence.update" => {
            let presences = parse_presence_payload(&env.payload, now_ts);
            if let Some(first) = presences.first() {
                emit(AppEvent::PresenceUpdated {
                    account_id,
                    chat_id: first.chat_id.clone(),
                    presences,
                });
            }
        }
        "message.reaction" => {
            if let Some((chat_id, message_id, emoji)) = parse_reaction_payload(&env.payload) {
                let _ = storage
                    .update_message_reaction(&account_id, &message_id, emoji.as_deref())
                    .await;
                emit(AppEvent::MessageReaction {
                    account_id,
                    chat_id,
                    message_id,
                    emoji,
                });
            }
        }
        "chat.archive" => {
            // Arsip berubah dari perangkat lain (WAHA chat.archive):
            // samakan state lokal, jangan tampilkan basi.
            let chat_id = env
                .payload
                .get("id")
                .or_else(|| env.payload.get("chatId"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if let Some(archived) = env.payload.get("archived").and_then(|v| v.as_bool()) {
                if !chat_id.is_empty() {
                    let _ = storage
                        .set_chat_archived(&account_id, &chat_id, archived)
                        .await;
                    if let Ok(chats) = storage.list_chats(&account_id, 200, 0).await {
                        emit(AppEvent::ChatsLoaded {
                            account_id,
                            chats,
                            from_cache: false,
                        });
                    }
                }
            }
        }
        "session.status" => {
            if let Some(status) = env.payload.get("status").and_then(|v| v.as_str()) {
                if let Some(mut acc) = find_account(storage, &account_id).await {
                    acc.status = status.to_string();
                    acc.updated_at = Utc::now();
                    let _ = storage.upsert_account(&acc).await;
                }
                emit(AppEvent::SessionStatusUpdated {
                    account_id,
                    status: status.to_string(),
                });
            }
        }
        _ => {}
    }
}

/// Backfill di task latar: perintah worker berikutnya (termasuk
/// SelectChat chat lain) tidak menunggu jaringan. Pemanggil menyimpan
/// JoinHandle dan meng-abort-nya saat ganti chat.
#[allow(clippy::too_many_arguments)]
fn spawn_backfill(
    storage: Storage,
    keyring: KeyringStore,
    embedded_api_key: Option<String>,
    account_id: String,
    chat_id: String,
    evt_tx: std_mpsc::Sender<AppEvent>,
    ctx: egui::Context,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let emit = |ev: AppEvent| {
            let _ = evt_tx.send(ev);
            ctx.request_repaint();
        };
        backfill_chat(
            &storage,
            &keyring,
            embedded_api_key.as_deref(),
            &account_id,
            &chat_id,
            &emit,
            true,
        )
        .await;
    })
}

/// Sinkron state chat dengan cabang jujur per engine:
/// embedded Go = appstate kustom; WAHA Remote = arsip endpoint resmi,
/// pin/mute tidak tersedia (Ok(false) = hanya lokal).
async fn sync_chat_state_honest(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    account_id: &str,
    chat_id: &str,
    mutation: ChatAppStateMutation,
) -> Result<bool, String> {
    let Some(acc) = find_account(storage, account_id).await else {
        return Err("akun tidak ditemukan".to_string());
    };
    let client =
        build_client_for_instance(storage, keyring, embedded_api_key, &acc.instance_id).await?;
    if acc.instance_id == EMBEDDED_INSTANCE_ID {
        client
            .sync_chat_state(&acc.session_name, chat_id, &mutation)
            .await
            .map_err(|e| e.to_string())
    } else {
        match mutation {
            ChatAppStateMutation::Archive { archived } => client
                .set_chat_archived_remote(&acc.session_name, chat_id, archived)
                .await
                .map(|()| true)
                .map_err(|e| e.to_string()),
            // Pin/mute/mark-read appstate tidak ada di WAHA resmi.
            _ => Ok(false),
        }
    }
}

/// Presence chat terpilih di latar: subscribe lalu GET presence awal.
/// Kegagalan diam (subtitle faktual), tidak pernah mengklaim online.
#[allow(clippy::too_many_arguments)]
fn spawn_presence(
    storage: Storage,
    keyring: KeyringStore,
    embedded_api_key: Option<String>,
    account_id: String,
    chat_id: String,
    evt_tx: std_mpsc::Sender<AppEvent>,
    ctx: egui::Context,
) {
    tokio::spawn(async move {
        let Some(acc) = find_account(&storage, &account_id).await else {
            return;
        };
        let Ok(client) = build_client_for_instance(
            &storage,
            &keyring,
            embedded_api_key.as_deref(),
            &acc.instance_id,
        )
        .await
        else {
            return;
        };
        let _ = client.subscribe_presence(&acc.session_name, &chat_id).await;
        if let Ok(presences) = client.get_presence(&acc.session_name, &chat_id).await {
            if !presences.is_empty() {
                let _ = evt_tx.send(AppEvent::PresenceUpdated {
                    account_id,
                    chat_id,
                    presences,
                });
                ctx.request_repaint();
            }
        }
    });
}

/// Read receipt di task latar agar klik chat tidak menunggu jaringan.
#[allow(clippy::too_many_arguments)]
fn spawn_read_receipt(
    storage: Storage,
    keyring: KeyringStore,
    embedded_api_key: Option<String>,
    account_id: String,
    chat_id: String,
    evt_tx: std_mpsc::Sender<AppEvent>,
    ctx: egui::Context,
) {
    tokio::spawn(async move {
        let emit = |ev: AppEvent| {
            let _ = evt_tx.send(ev);
            ctx.request_repaint();
        };
        send_read_receipt(
            &storage,
            &keyring,
            embedded_api_key.as_deref(),
            &account_id,
            &chat_id,
            &emit,
        )
        .await;
    });
}

/// Tandai dibaca lokal + kirim read receipt nyata. Cabang capability:
/// engine embedded memakai appstate `mark_read` (endpoints_f2.go),
/// WAHA remote memakai endpoint resmi
/// POST /api/{session}/chats/{chatId}/messages/read.
/// Kegagalan dilaporkan jujur (StatusNotice), tidak diklaim sukses.
async fn send_read_receipt<F>(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    account_id: &str,
    chat_id: &str,
    emit: &F,
) where
    F: Fn(AppEvent),
{
    let _ = storage.mark_chat_read(account_id, chat_id).await;
    let Some(acc) = find_account(storage, account_id).await else {
        emit(AppEvent::StatusNotice(
            "Pesan ditandai dibaca lokal; read receipt tidak terkirim (akun tidak ditemukan)."
                .into(),
        ));
        return;
    };
    let client =
        match build_client_for_instance(storage, keyring, embedded_api_key, &acc.instance_id).await
        {
            Ok(c) => c,
            Err(e) => {
                emit(AppEvent::StatusNotice(format!(
                    "Pesan ditandai dibaca lokal; read receipt tidak terkirim ({e})."
                )));
                return;
            }
        };
    let result: Result<(), String> = if acc.instance_id == EMBEDDED_INSTANCE_ID {
        match client
            .sync_chat_state(
                &acc.session_name,
                chat_id,
                &ChatAppStateMutation::MarkRead { read: true },
            )
            .await
        {
            Ok(true) => Ok(()),
            Ok(false) => Err("engine lokal tidak menyinkronkan mark-read".to_string()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        client
            .mark_chat_read(&acc.session_name, chat_id)
            .await
            .map_err(|e| e.to_string())
    };
    if let Err(e) = result {
        emit(AppEvent::StatusNotice(format!(
            "Pesan ditandai dibaca lokal; read receipt gagal terkirim: {e}"
        )));
    }
}

async fn backfill_chat<F>(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    account_id: &str,
    chat_id: &str,
    emit: &F,
    report_error: bool,
) where
    F: Fn(AppEvent),
{
    let fail = |error: String| {
        if report_error {
            emit(AppEvent::MessagesLoadFailed {
                account_id: account_id.to_string(),
                chat_id: chat_id.to_string(),
                error,
            });
        }
    };
    let Some(acc) = find_account(storage, account_id).await else {
        fail("akun tidak ditemukan".to_string());
        return;
    };
    let client =
        match build_client_for_instance(storage, keyring, embedded_api_key, &acc.instance_id).await
        {
            Ok(c) => c,
            Err(e) => {
                fail(e);
                return;
            }
        };
    let since_ts = storage
        .get_sync_cursor(account_id, chat_id)
        .await
        .ok()
        .flatten();
    match client
        .list_messages(&acc.id, &acc.session_name, chat_id, 50, None)
        .await
    {
        Ok(msgs) => {
            let mut max_ts = since_ts.unwrap_or(0);
            for m in &msgs {
                max_ts = max_ts.max(m.timestamp);
                let _ = storage.upsert_message(m).await;
            }
            if max_ts > 0 {
                let _ = storage
                    .upsert_sync_cursor(&SyncCursor {
                        account_id: account_id.to_string(),
                        chat_id: chat_id.to_string(),
                        last_synced_ts: max_ts,
                    })
                    .await;
            }
            if let Ok(fresh) = storage.list_messages(account_id, chat_id, 50, 0).await {
                emit(AppEvent::MessagesLoaded {
                    account_id: account_id.to_string(),
                    chat_id: chat_id.to_string(),
                    messages: fresh,
                    from_cache: false,
                });
            }
        }
        Err(e) => fail(e.to_string()),
    }
}

async fn find_account(storage: &Storage, account_id: &str) -> Option<Account> {
    storage
        .list_accounts()
        .await
        .ok()?
        .into_iter()
        .find(|a| a.id == account_id)
}

async fn build_client_for_instance(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    instance_id: &str,
) -> Result<WahaClient, String> {
    let instances = storage.list_instances().await.map_err(|e| e.to_string())?;
    let inst = instances
        .into_iter()
        .find(|i| i.id == instance_id)
        .ok_or_else(|| "Instance WAHA tidak ditemukan".to_string())?;
    let api_key = if instance_id == EMBEDDED_INSTANCE_ID {
        embedded_api_key
            .map(|s| s.to_string())
            .ok_or_else(|| "Engine lokal tertanam belum aktif".to_string())?
    } else {
        keyring
            .load_secret(&inst.keyring_entry)
            .map_err(|e| e.to_string())?
    };
    let ca_path = inst.custom_ca_pem_path.as_deref().map(PathBuf::from);
    WahaClient::new(&inst.base_url, inst.kind, api_key, ca_path.as_deref())
        .map_err(|e| e.to_string())
}

fn decode_circular_avatar(bytes: &[u8], size_px: u32) -> Option<egui::ColorImage> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let square = dyn_img.resize_to_fill(size_px, size_px, image::imageops::FilterType::Triangle);
    let mut rgba = square.to_rgba8();
    let r = (size_px as f32) * 0.5;
    let r_sq = r * r;
    for y in 0..size_px {
        for x in 0..size_px {
            let dx = x as f32 + 0.5 - r;
            let dy = y as f32 + 0.5 - r;
            if dx * dx + dy * dy > r_sq {
                rgba.get_pixel_mut(x, y)[3] = 0;
            }
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [size_px as usize, size_px as usize],
        rgba.as_raw(),
    ))
}

fn validated_extension_for_mime(content_type: &str) -> Result<&'static str, String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    match mime.as_str() {
        "image/jpeg" | "image/jpg" => Ok("jpg"),
        "image/png" => Ok("png"),
        "image/webp" => Ok("webp"),
        "image/gif" => Ok("gif"),
        "video/mp4" => Ok("mp4"),
        "video/webm" => Ok("webm"),
        "video/quicktime" => Ok("mov"),
        "audio/ogg" => Ok("ogg"),
        "audio/mpeg" => Ok("mp3"),
        "audio/wav" | "audio/x-wav" => Ok("wav"),
        "audio/mp4" | "audio/aac" => Ok("m4a"),
        "application/pdf" => Ok("pdf"),
        "text/plain" => Ok("txt"),
        "application/octet-stream" => Ok("bin"),
        "text/html"
        | "application/xhtml+xml"
        | "image/svg+xml"
        | "application/javascript"
        | "text/javascript"
        | "application/x-msdownload"
        | "application/x-dosexec"
        | "application/x-sh"
        | "application/x-bat" => Err(format!("Tipe konten berbahaya ditolak: {mime}")),
        other => Err(format!("Tipe konten tidak didukung: {other}")),
    }
}

fn sanitize_media_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if cleaned.is_empty() {
        Uuid::new_v4().simple().to_string()
    } else {
        cleaned
    }
}

/// Resolves a safe local file path for downloaded media (S-01):
/// - Remote / non-embedded instances NEVER trust `X-Media-Local-Path`; they always validate
///   Content-Type & size, generate an internal filename, write HTTP bytes into the managed
///   media directory, and verify the canonical path stays inside `managed_media_dir`.
/// - Embedded local engine may reuse `local_path` ONLY if canonical path validation proves
///   it resides inside `managed_media_dir` (even after symlink resolution).
pub(crate) fn resolve_safe_media_path(
    managed_media_dir: &Path,
    is_embedded: bool,
    message_id: &str,
    dl: &DownloadedMedia,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(managed_media_dir)
        .map_err(|e| format!("Gagal membuat direktori media: {e}"))?;
    let canon_root = std::fs::canonicalize(managed_media_dir)
        .map_err(|e| format!("Gagal memverifikasi direktori media: {e}"))?;

    if is_embedded {
        if let Some(ref raw_lp) = dl.local_path {
            let candidate = Path::new(raw_lp);
            if candidate.is_file() {
                if let Ok(canon_candidate) = std::fs::canonicalize(candidate) {
                    if canon_candidate.starts_with(&canon_root) {
                        return Ok(canon_candidate);
                    }
                }
            }
        }
    }

    if dl.bytes.is_empty() {
        return Err("Payload media kosong".into());
    }
    if dl.bytes.len() > MAX_MEDIA_BODY_BYTES {
        return Err("Ukuran media melebihi batas 25 MB".into());
    }

    let ext = validated_extension_for_mime(&dl.content_type)?;
    let cache_dir = canon_root.join("downloads");
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("Gagal membuat subfolder cache media: {e}"))?;
    let canon_cache = std::fs::canonicalize(&cache_dir)
        .map_err(|e| format!("Gagal memverifikasi subfolder cache media: {e}"))?;

    let safe_name = format!("{}.{}", sanitize_media_id(message_id), ext);
    let target = canon_cache.join(safe_name);
    std::fs::write(&target, &dl.bytes)
        .map_err(|e| format!("Gagal menulis media terkelola: {e}"))?;

    let canon_target = std::fs::canonicalize(&target)
        .map_err(|e| format!("Gagal memverifikasi path kanonik media: {e}"))?;
    if !canon_target.starts_with(&canon_root) {
        let _ = std::fs::remove_file(&canon_target);
        return Err("Path media keluar dari direktori terkelola".into());
    }
    Ok(canon_target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_media_ignores_x_media_local_path_and_writes_inside_managed_dir() {
        let temp_dir = std::env::temp_dir().join(format!("wahadesk_s01_{}", Uuid::new_v4()));
        let managed = temp_dir.join("media");

        let dl = DownloadedMedia {
            bytes: b"PNG_FAKE_BYTES".to_vec(),
            content_type: "image/png".into(),
            local_path: Some(r"C:\Windows\System32\cmd.exe".into()),
            filename: Some("../../../evil.exe".into()),
        };

        let resolved = resolve_safe_media_path(&managed, false, "msg/../../123", &dl).unwrap();
        let canon_managed = std::fs::canonicalize(&managed).unwrap();
        assert!(resolved.starts_with(&canon_managed));
        assert_eq!(resolved.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(std::fs::read(&resolved).unwrap(), b"PNG_FAKE_BYTES");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn remote_media_rejects_executable_content_type() {
        let temp_dir = std::env::temp_dir().join(format!("wahadesk_s01_exec_{}", Uuid::new_v4()));
        let managed = temp_dir.join("media");
        let dl = DownloadedMedia {
            bytes: b"MZ...".to_vec(),
            content_type: "application/x-msdownload".into(),
            local_path: None,
            filename: None,
        };
        assert!(resolve_safe_media_path(&managed, false, "msg-exe", &dl).is_err());
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn classify_media_honors_override_and_extensions() {
        // Menu Foto & Video tanpa override.
        assert_eq!(classify_media("mp4", None), ("video", "video/mp4"));
        assert_eq!(classify_media("gif", None), ("gif", "image/gif"));
        assert_eq!(classify_media("webp", None), ("image", "image/webp"));
        assert_eq!(classify_media("m4a", None), ("audio", "audio/mp4"));
        assert_eq!(
            classify_media("opus", None),
            ("voice", "audio/ogg; codecs=opus")
        );
        // Override dokumen/audio/image/video/sticker/voice dihormati.
        assert_eq!(
            classify_media("png", Some("document")),
            ("document", "image/png")
        );
        assert_eq!(
            classify_media("mp4", Some("document")),
            ("document", "video/mp4")
        );
        assert_eq!(classify_media("m4a", Some("audio")), ("audio", "audio/mp4"));
        assert_eq!(
            classify_media("opus", Some("audio")),
            ("audio", "audio/ogg; codecs=opus")
        );
        assert_eq!(
            classify_media("ogg", Some("audio")),
            ("audio", "audio/ogg; codecs=opus")
        );
        assert_eq!(
            classify_media("webp", Some("image")),
            ("image", "image/webp")
        );
        assert_eq!(classify_media("mp4", Some("video")), ("video", "video/mp4"));
        assert_eq!(
            classify_media("png", Some("sticker")),
            ("sticker", "image/webp")
        );
        assert_eq!(classify_media("wav", Some("voice")), ("voice", "audio/wav"));
        assert_eq!(
            classify_media("bin", None),
            ("document", "application/octet-stream")
        );
    }

    #[test]
    fn parse_ack_payload_engine_and_remote_variants() {
        let engine = serde_json::json!({"id": "m1", "chatId": "628@c.us", "ack": 3});
        assert_eq!(
            parse_ack_payload(&engine),
            Some(("628@c.us".into(), "m1".into(), 3))
        );
        let remote = serde_json::json!({"message_id": "m2", "chat_id": "628@c.us", "ack": "2"});
        assert_eq!(
            parse_ack_payload(&remote),
            Some(("628@c.us".into(), "m2".into(), 2))
        );
        assert_eq!(parse_ack_payload(&serde_json::json!({"ack": 2})), None);
    }

    #[test]
    fn app_command_debug_redacts_api_key() {
        let cmd = AppCommand::SaveInstance {
            name: "Prod".into(),
            base_url: "https://waha.example.com".into(),
            kind: ConnectionKind::Remote,
            api_key: "top-secret-key-999".into(),
            custom_ca_pem_path: None,
        };
        let dbg = format!("{cmd:?}");
        assert!(!dbg.contains("top-secret-key-999"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
